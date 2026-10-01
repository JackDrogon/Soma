#![allow(unsafe_code)]

use super::*;
use crate::app::core::CoreState;
use crate::app::server_client::dispatch_client_tty_output;
use crate::geometry::Size;
use bstr::BString;

/// A terminal operation tied to a borrowed role root and a stable client identity.
pub(crate) struct TtyClient<'a> {
    core: &'a CoreState,
    key: ClientKey,
}

impl<'a> TtyClient<'a> {
    pub(crate) fn new(core: &'a CoreState, key: ClientKey) -> Self {
        Self {
            core,
            key,
        }
    }

    pub(crate) fn handle_deadline(&self, due: DueDeadline) {
        let core = self.core;
        match due.kind {
            DeadlineKind::TtyKey => {
                core.with_registry_mut(|registry| {
                    if let Some(client) = registry.client_mut(self.key) {
                        client
                            .tty
                            .native
                            .key_expired = true;
                    }
                });
                while TtyKeys::new(self.core, self.key).next() {}
                core.with_registry_mut(|registry| {
                    if let Some(client) = registry.client_mut(self.key) {
                        client
                            .tty
                            .native
                            .key_expired = false;
                    }
                });
            }
            DeadlineKind::TtyStart => self.start_timer_expired(),
            DeadlineKind::TtyClipboard => core.with_registry_mut(|registry| {
                if let Some(client) = registry.client_mut(self.key) {
                    client
                        .tty
                        .flags
                        .remove(TtyFlags::OSC52_QUERY);
                }
            }),
            DeadlineKind::TtyBlock => {
                dispatch_client_tty_output(self.core, self.key, TtyOutputCommand::BlockExpired);
            }
            _ => unreachable!("non-TTY deadline dispatched to TTY owner"),
        }
    }

    /// Loads the identified capability snapshot before committing terminal startup.
    pub(crate) fn open(&self) -> Result<(), BString> {
        let core = self.core;
        let handle = TtyClientHandle::new(core, self.key);
        let (name, capabilities) = handle.read(|client| {
            (
                client
                    .term_name
                    .clone()
                    .expect("identified client has no terminal name"),
                client
                    .term_caps
                    .clone(),
            )
        });
        let term = match tty_term_create(core, self.key, &name, &capabilities) {
            Ok(term) => term,
            Err(message) => {
                handle.update(|client| {
                    client
                        .tty
                        .term = None;
                });
                self.close();
                return Err(message
                    .to_bytes()
                    .into());
            }
        };
        let keys = KeyTrie::for_terminal(core, &term);
        handle.update(|client| {
            let tty = &mut client.tty;
            tty.term = Some(term);
            tty.flags
                .insert(TtyFlags::OPENED);
            tty.flags
                .remove(TtyFlags::NO_CURSOR | TtyFlags::FREEZE | TtyFlags::BLOCK | TtyFlags::KEY_TIMER);
            tty.request_start();
            *tty.key_trie = keys;
        });
        Ok(())
    }

    pub(crate) fn start_timer_expired(&self) {
        let core = self.core;
        let handle = TtyClientHandle::new(core, self.key);
        let needs_features = handle.read(|client| {
            crate::log_debug!("{}: start timer fired", LogBytes(client.name()));
            let tty = &client.tty;
            !tty.flags
                .intersects(TtyFlags::HAVE_DA | TtyFlags::HAVE_DA2 | TtyFlags::HAVE_XDA)
        });
        if needs_features {
            self.update_features();
        }
        handle.update(|client| {
            let tty = &mut client.tty;
            tty.flags
                .insert(TtyFlags::ALL_REQUESTS);
            tty.flags
                .remove(TtyFlags::WAIT_BACKGROUND | TtyFlags::WAIT_FOREGROUND);
        });
    }

    pub(crate) fn start(&self) {
        let core = self.core;
        let handle = TtyClientHandle::new(core, self.key);
        let saved_termios = handle.read(|client| {
            let tty = &client.tty;
            tty.tio
                .clone()
        });
        let Some(mut termios) = saved_termios else { return };
        termios
            .input_flags
            .remove(
                InputFlags::IXON
                    | InputFlags::IXOFF
                    | InputFlags::ICRNL
                    | InputFlags::INLCR
                    | InputFlags::IGNCR
                    | InputFlags::IMAXBEL
                    | InputFlags::ISTRIP,
            );
        termios
            .input_flags
            .insert(InputFlags::IGNBRK);
        termios
            .output_flags
            .remove(OutputFlags::OPOST | OutputFlags::ONLCR | OutputFlags::OCRNL | OutputFlags::ONLRET);
        termios
            .local_flags
            .remove(
                LocalFlags::IEXTEN
                    | LocalFlags::ICANON
                    | LocalFlags::ECHO
                    | LocalFlags::ECHOE
                    | LocalFlags::ECHONL
                    | LocalFlags::ECHOCTL
                    | LocalFlags::ECHOPRT
                    | LocalFlags::ECHOKE
                    | LocalFlags::ISIG,
            );
        termios.control_chars[SpecialCharacterIndices::VMIN as usize] = 1;
        termios.control_chars[SpecialCharacterIndices::VTIME as usize] = 0;
        let _ = self.with_fd(|fd| {
            if nix_tcsetattr(fd, SetArg::TCSANOW, &termios).is_ok() {
                let _ = nix_tcflush(fd, FlushArg::TCOFLUSH);
            }
        });
        let clear_on_attach = core
            .options(OptionOwner::Global)
            .number(b"clear-on-attach")
            != 0;
        dispatch_client_tty_output(core, self.key, TtyOutputCommand::Start(clear_on_attach));
        handle.update(|client| {
            client
                .tty
                .arm_deadline(core, DeadlineKind::TtyStart, TTY_QUERY_TIMEOUT);
        });
    }

    pub(super) fn with_fd<R>(&self, use_fd: impl FnOnce(BorrowedFd<'_>) -> R) -> Option<R> {
        let fd = TtyClientHandle::new(self.core, self.key).read(|client| client.fd);
        if fd < 0 {
            return None;
        }
        // SAFETY: fd is nonnegative and owned by the TTY resource identified by native.resource
        // until native close sets client.fd to -1. This synchronous operation cannot close it.
        Some(use_fd(unsafe { BorrowedFd::borrow_raw(fd) }))
    }

    pub(crate) fn resize(&self) {
        let reported = self
            .with_fd(crate::terminal::tty_driver::terminal_size)
            .flatten();
        let (size, cell_pixels) = match reported {
            Some(size) => {
                let (width, xpixel) = match u32::from(size.ws_col) {
                    0 => (80, 0),
                    width => (width, u32::from(size.ws_xpixel) / width),
                };
                let (height, ypixel) = match u32::from(size.ws_row) {
                    0 => (24, 0),
                    height => (height, u32::from(size.ws_ypixel) / height),
                };
                (
                    Size {
                        width,
                        height,
                    },
                    Size {
                        width: xpixel,
                        height: ypixel,
                    },
                )
            }
            None => (
                Size {
                    width: 80,
                    height: 24,
                },
                Size::default(),
            ),
        };
        dispatch_client_tty_output(
            self.core,
            self.key,
            TtyOutputCommand::Resize {
                size,
                cell_pixels,
                queryable: reported.is_some(),
            },
        );
    }

    pub(crate) fn update_features(&self) {
        let core = self.core;
        let handle = TtyClientHandle::new(core, self.key);
        let name = handle.read(|client| {
            let term = client
                .tty
                .term();
            term.name
                .clone()
        });
        let overrides = crate::terminal::tty_term::entries_for_terminal(core, b"terminal-overrides", &name);
        handle.update(|client| {
            let features = client
                .term_features
                .difference(client.term_nofeatures);
            let tty = &mut client.tty;
            let (changed, enable_utf8) = tty_apply_features(tty.term_mut(), features);
            if enable_utf8 {
                client
                    .flags
                    .insert(ClientFlags::UTF8);
            }
            if changed {
                tty.term_mut()
                    .apply_overrides(&overrides);
            }
        });
        let options = core.options(OptionOwner::Global);
        let extended_keys = options.number(b"extended-keys") != 0;
        let focus_events = options.number(b"focus-events") != 0;
        dispatch_client_tty_output(
            core,
            self.key,
            TtyOutputCommand::Features {
                extended_keys,
                focus_events,
            },
        );
    }

    pub(crate) fn stop(&self) {
        let core = self.core;
        let clear_on_attach = core
            .options(OptionOwner::Global)
            .number(b"clear-on-attach")
            != 0;
        TtyClientHandle::new(core, self.key).update(|client| {
            client
                .tty
                .stop(core, clear_on_attach, client.flags);
        });
    }

    pub(crate) fn close(&self) {
        self.request_close(true);
    }

    pub(crate) fn free(&self) {
        TtyClientHandle::new(self.core, self.key).read(|client| {
            client
                .tty
                .retire_deadlines(self.core)
        });
        self.request_close(false);
    }

    fn request_close(&self, notify_peer: bool) {
        let core = self.core;
        let clear_on_attach = core
            .options(OptionOwner::Global)
            .number(b"clear-on-attach")
            != 0;
        TtyClientHandle::new(core, self.key).update(|client| {
            client
                .tty
                .request_close(core, clear_on_attach, client.flags, notify_peer);
        });
    }

    pub(crate) fn send_requests(&self) {
        dispatch_client_tty_output(
            self.core,
            self.key,
            TtyOutputCommand::SendRequests(requests::request_time()),
        );
    }

    pub(crate) fn repeat_requests(&self, force: bool) {
        let repeated = dispatch_client_tty_output(
            self.core,
            self.key,
            TtyOutputCommand::RepeatRequests(requests::request_time(), force),
        );
        if repeated != 0 {
            TtyClientHandle::new(self.core, self.key).update(|client| {
                client
                    .tty
                    .arm_deadline(self.core, DeadlineKind::TtyStart, TTY_QUERY_TIMEOUT);
            });
        }
    }

    pub(crate) fn clipboard_query(&self) {
        let queried = dispatch_client_tty_output(self.core, self.key, TtyOutputCommand::ClipboardQuery);
        if queried != 0 {
            TtyClientHandle::new(self.core, self.key).update(|client| {
                client
                    .tty
                    .arm_deadline(self.core, DeadlineKind::TtyClipboard, TTY_QUERY_TIMEOUT);
            });
        }
    }
}

/// Opens the terminal output log in the current directory; a file that cannot
/// be opened leaves the log off.
pub fn tty_create_log(core: &CoreState) {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(format!("tmux-out-{}.log", std::process::id()))
        .ok();
    core.set_tty_log(file);
}

pub(super) fn tty_restore_plan(
    terminal: &Tty,
    clear_on_attach: bool,
    client_flags: ClientFlags,
) -> Option<RestorePlan> {
    let saved_termios = terminal
        .tio
        .clone()?;
    let Some(term) = terminal
        .term
        .as_deref()
    else {
        return Some(RestorePlan {
            saved_termios,
            csr_format: None,
            controls: Vec::new(),
        });
    };
    let csr_format = match term.capability(TtyCode::TTYC_CSR) {
        TermCapValue::String(csr) => Some(
            csr.to_bytes()
                .to_vec(),
        ),
        _ => None,
    };
    let mut controls = Vec::new();
    if crate::terminal::tty_acs::tty_acs_needed_for(terminal, client_flags) {
        push_control(&mut controls, term.string(TtyCode::TTYC_RMACS));
    }
    push_control(&mut controls, term.string(TtyCode::TTYC_SGR0));
    push_control(&mut controls, term.string(TtyCode::TTYC_RMKX));
    if clear_on_attach {
        push_control(&mut controls, term.string(TtyCode::TTYC_CLEAR));
    }
    if terminal
        .cursor
        .style()
        != CursorStyle::Default
    {
        if term.has(TtyCode::TTYC_SE) {
            push_control(&mut controls, term.string(TtyCode::TTYC_SE));
        } else if term.has(TtyCode::TTYC_SS) {
            controls.push(tty_term_string_i(term, TtyCode::TTYC_SS, 0));
        }
    }
    if terminal
        .cursor
        .colour()
        != Colour::Unset
    {
        push_control(&mut controls, term.string(TtyCode::TTYC_CR));
    }
    push_control(&mut controls, term.string(TtyCode::TTYC_CNORM));
    if term.has(TtyCode::TTYC_KMOUS) {
        controls.push(b"\x1b[?1000l\x1b[?1002l\x1b[?1003l".to_vec());
        controls.push(b"\x1b[?1006l\x1b[?1005l".to_vec());
    }
    if term.has(TtyCode::TTYC_DSBP) {
        push_control(&mut controls, term.string(TtyCode::TTYC_DSBP));
    }
    if term
        .flags
        .contains(TermFlags::VT100_LIKE)
    {
        controls.push(b"\x1b[?7727l".to_vec());
    }
    push_control(&mut controls, term.string(TtyCode::TTYC_DSFCS));
    push_control(&mut controls, term.string(TtyCode::TTYC_DSEKS));
    if term
        .flags
        .contains(TermFlags::DECSLRM)
    {
        push_control(&mut controls, term.string(TtyCode::TTYC_DSMG));
    }
    if clear_on_attach {
        push_control(&mut controls, term.string(TtyCode::TTYC_RMCUP));
    } else {
        push_control(&mut controls, term.string(TtyCode::TTYC_CLEAR));
    }
    if term
        .flags
        .contains(TermFlags::VT100_LIKE)
    {
        controls.push(b"\x1b[?2031l".to_vec());
    }
    Some(RestorePlan {
        saved_termios,
        csr_format,
        controls,
    })
}

fn push_control(controls: &mut Vec<Vec<u8>>, value: &CStr) {
    controls.push(
        value
            .to_bytes()
            .to_vec(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::options::OptionDef;
    use crate::terminal::tty::tests::Fixture;
    use crate::terminal::tty_term::tty_term_apply;

    /// Given a closed descriptor, when a resize arrives, then the registered terminal uses C's fallback size.
    #[test]
    fn resize_without_a_descriptor_uses_the_default_size() {
        // Given
        let fixture = Fixture::new();
        TtyClientHandle::new(fixture.core(), fixture.client_key()).update(|client| client.fd = -1);
        fixture.with_registered_tty(|tty| {
            tty.set_size(
                Size {
                    width: 132,
                    height: 43,
                },
                Size {
                    width: 7,
                    height: 13,
                },
            );
        });
        // When
        TtyClient::new(fixture.core(), fixture.client_key()).resize();
        // Then
        fixture.with_registered_tty(|tty| {
            assert_eq!((tty.width, tty.height), (80, 24), "closed terminal dimensions");
            assert_eq!((tty.xpixel, tty.ypixel), (0, 0), "closed terminal cell pixels");
            assert!(
                tty.output
                    .chunks()
                    .is_empty(),
                "closed terminal sent a size query"
            );
        });
    }

    mod restoration {
        use super::*;

        /// An identified terminal with distinguishable restore capabilities and saved PTY settings.
        fn terminal(clear_on_attach: bool) -> Fixture {
            let mut fixture = Fixture::new();
            let pty = nix::pty::openpty(None, None).expect("restore PTY");
            *fixture
                .tty_mut()
                .tio = Some(nix_tcgetattr(&pty.slave).expect("saved PTY settings"));
            let core = fixture.core();
            let mut options = core
                .global_options()
                .borrow_mut();
            let definition = OptionDef::find(b"clear-on-attach").expect("clear-on-attach option");
            options.set_default(core, definition);
            options.set_number(b"clear-on-attach", i64::from(clear_on_attach));
            drop(options);
            let mut term = TermCaps::unregistered_for_test();
            tty_term_apply(&mut term, b"rmacs=acs:sgr0=attrs:rmkx=keys:clear=clear:cnorm=cursor:rmcup=screen:csr=%p1%d;%p2%d:kmous=mouse:Dsbp=paste:Dsfcs=focus:Dseks=extended:Dsmg=margins", true);
            term.flags = TermFlags::VT100_LIKE | TermFlags::DECSLRM;
            fixture
                .tty_mut()
                .term = Some(term);
            fixture
        }

        /// Given a started terminal, when stopped and then freed, then suspend becomes close without losing restore order.
        #[test]
        fn close_keeps_the_stop_restore_plan_and_order() {
            // Given
            let mut fixture = terminal(true);
            fixture
                .tty_mut()
                .flags = TtyFlags::STARTED | TtyFlags::BLOCK;
            // When
            fixture.with_tty(|core, tty| tty.stop(core, true, ClientFlags::empty()));
            // Then
            assert!(
                !fixture
                    .tty()
                    .flags
                    .intersects(TtyFlags::STARTED | TtyFlags::BLOCK),
                "stop flags"
            );
            assert_eq!(
                fixture
                    .tty()
                    .native
                    .requested_stop,
                Some(QuiesceIntent::Suspend),
                "stop intent"
            );
            let plan = tty_restore_plan(fixture.tty(), true, ClientFlags::empty()).expect("restore plan");
            assert_eq!(
                plan.csr_format
                    .as_deref(),
                Some(b"%p1%d;%p2%d".as_slice()),
                "restore region"
            );
            assert_eq!(
                plan.controls,
                [
                    b"acs".as_slice(),
                    b"attrs",
                    b"keys",
                    b"clear",
                    b"cursor",
                    b"\x1b[?1000l\x1b[?1002l\x1b[?1003l",
                    b"\x1b[?1006l\x1b[?1005l",
                    b"paste",
                    b"\x1b[?7727l",
                    b"focus",
                    b"extended",
                    b"margins",
                    b"screen",
                    b"\x1b[?2031l"
                ],
                "restore controls"
            );
            // When
            fixture.with_tty(|core, tty| {
                tty.retire_deadlines(core);
                tty.request_close(core, true, ClientFlags::empty(), false);
            });
            // Then
            assert_eq!(
                fixture
                    .tty()
                    .native
                    .requested_stop,
                Some(QuiesceIntent::Close),
                "close intent"
            );
            assert!(
                fixture
                    .tty()
                    .native
                    .has_restore_plan(),
                "close lost saved restore plan"
            );
        }

        /// Given clear-on-attach disabled, when planning restoration, then the alternate screen is not left.
        #[test]
        fn non_clearing_attach_finishes_with_clear_instead_of_rmcup() {
            // Given
            let fixture = terminal(false);
            // When
            let plan = tty_restore_plan(fixture.tty(), false, ClientFlags::empty()).expect("restore plan");
            // Then
            assert_eq!(
                &plan.controls[plan
                    .controls
                    .len()
                    - 2..],
                [b"clear".to_vec(), b"\x1b[?2031l".to_vec()],
                "restore tail"
            );
            assert!(
                !plan
                    .controls
                    .iter()
                    .any(|control| control == b"screen"),
                "unexpected rmcup"
            );
        }

        /// Given a terminal already closed, when close is repeated, then no new stop is submitted.
        #[test]
        fn repeated_close_of_a_closed_terminal_is_idle() {
            // Given
            let mut terminal = Tty::new();
            terminal
                .native
                .lifecycle = TtyNativeLifecycle::Closed;
            // When
            let core = crate::app::core::test_core();
            terminal.request_close(&core, false, ClientFlags::empty(), true);
            // Then
            assert_eq!(
                terminal
                    .native
                    .requested_stop,
                None,
                "closed terminal restarted teardown"
            );
        }
    }
}
