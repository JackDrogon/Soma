use super::ServerBorrow;
use crate::client::ClientView;
use crate::config::options::OptionOwner;
use crate::emulator::screen::{Screen, ScreenMode};
use crate::emulator::screen_output::ScreenAppearance;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{ClientError, Result};
use crate::kernel::geometry::{Point, Rect, Size};
use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
use crate::mux::window::ScrollbarPosition;
use crate::mux::window::visible::{window_position_is_visible, window_visible_ranges};
use crate::platform::apply_termios;
use crate::platform::log::{LogBytes, log_get_level};
use crate::runtime::{DeadlineKind, DueDeadline, IoResources};
use crate::tty::driver::terminal_size;
use crate::tty::keys::KeyTrie;
use crate::tty::request_time;
use crate::tty::term::{TermCaps, TermDiscoveryInput, entries_for_terminal, tty_term_create};
use crate::tty::{TTY_QUERY_TIMEOUT, TtyFlags, TtyOutputCommand};
use crate::ui::pane::PaneUi;
use crate::ui::status::view::StatusView;
use bstr::BString;
use rustix::termios::{
    InputModes, LocalModes, OptionalActions, OutputModes, QueueSelector, SpecialCodeIndex, tcflush,
};
use std::os::fd::{AsFd, BorrowedFd};

/// Discovers capabilities from identified client data, keeping feature facts even when discovery fails.
pub(crate) fn create_term(
    server: ServerBorrow<'_>,
    key: ClientKey,
    name: &[u8],
    capabilities: &[BString],
) -> Result<Box<TermCaps>> {
    let clients = server.clients();
    let mux = server.mux();
    let (configured_features, overrides) = {
        let options = mux
            .globals()
            .global_options()
            .borrow();
        (options.array_items(b"terminal-features"), options.array_items(b"terminal-overrides"))
    };
    clients.with_clients_mut(|records| {
        let client = records
            .client_mut(key)
            .expect("identified client is live");
        let client_name = BString::from(client.name());
        let colorterm = client
            .environ()
            .find(b"COLORTERM")
            .and_then(|entry| entry.value());
        let discovery = tty_term_create(
            clients.tty(),
            client.terminal_mut(),
            TermDiscoveryInput {
                client_name: &client_name,
                name,
                capabilities,
                colorterm: colorterm
                    .as_ref()
                    .map(|value| value.as_slice()),
                configured_features,
                overrides,
            },
        );
        if discovery.enable_utf8 {
            client.mark_utf8();
        }
        discovery.term
    })
}

/// Opens a client terminal after control/server-terminal admission, preserving raw-byte error text.
pub fn open(server: ServerBorrow<'_>, key: ClientKey) -> Result<()> {
    let (flags, tty_name) = server
        .clients()
        .with_clients(|clients| {
            let client = clients
                .client(key)
                .expect("terminal client is live");
            (client.flags(), BString::from(client.tty_name()))
        });
    if flags.intersects(ClientFlags::CONTROL) {
        return Ok(());
    }
    let mut is_server_terminal = tty_name.as_slice() == crate::platform::PATH_TTY.to_bytes();
    if !is_server_terminal {
        let (stdin, stdout, stderr) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
        for descriptor in [stdin.as_fd(), stdout.as_fd(), stderr.as_fd()] {
            if !std::io::IsTerminal::is_terminal(&descriptor) {
                continue;
            }
            if let Ok(name) = rustix::termios::ttyname(descriptor, Vec::new())
                && tty_name.as_slice() == name.as_bytes()
            {
                is_server_terminal = true;
                break;
            }
        }
    }
    if is_server_terminal {
        return Err(ClientError::ConnectionTerminalInUse {
            name: tty_name,
        }
        .into());
    }
    if !flags.contains(ClientFlags::TERMINAL) {
        return Err(ClientError::ConnectionTerminalRequired.into());
    }
    open_terminal(server, key)
}

/// Installs the identified snapshot and keys, releasing an old owner before requesting native startup.
/// Discovery failure releases both registrations before requesting close, without rolling back features.
pub(crate) fn open_terminal(server: ServerBorrow<'_>, key: ClientKey) -> Result<()> {
    let clients = server.clients();
    let mux = server.mux();
    let formats = server.formats();
    let (name, capabilities) = clients.with_clients(|clients| {
        let client = clients
            .client(key)
            .expect("terminal client is live");
        (
            BString::from(
                client
                    .term_name()
                    .expect("identified client has no terminal name"),
            ),
            client
                .term_caps()
                .to_vec(),
        )
    });
    let term = match create_term(server, key, &name, &capabilities) {
        Ok(term) => term,
        Err(error) => {
            let previous = clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .expect("terminal client is live");
                client
                    .tty_mut()
                    .take_term()
            });
            if let Some(previous) = previous {
                previous.release(clients.tty());
            }
            close(server, key);
            return Err(error);
        }
    };
    let globals = mux.globals();
    let user_keys = globals
        .global_options()
        .borrow()
        .array_items(b"user-keys");
    let keys = KeyTrie::for_terminal(formats.characters(), user_keys, &term);
    let previous = clients.with_clients_mut(|clients| {
        let client = clients
            .client_mut(key)
            .expect("terminal client is live");
        client
            .tty_mut()
            .install_term(term)
    });
    if let Some(previous) = previous {
        previous.release(clients.tty());
    }
    clients.with_clients_mut(|clients| {
        let client = clients
            .client_mut(key)
            .expect("terminal client is live");
        let tty = client.tty_mut();
        tty.insert_flags(TtyFlags::OPENED);
        tty.remove_flags(TtyFlags::NO_CURSOR | TtyFlags::FREEZE | TtyFlags::BLOCK | TtyFlags::KEY_TIMER);
        tty.request_start();
        tty.replace_key_trie(keys);
    });
    Ok(())
}

/// Dispatches a TTY-owned deadline, releasing registry borrows before key decoding or output.
/// Query expiry clears only its own wait flags; key expiry is driven by the server input use case.
/// Includes the timer callbacks from `tty.c`.
pub fn handle_deadline(server: ServerBorrow<'_>, key: ClientKey, due: DueDeadline) {
    let clients = server.clients();
    match due.kind {
        DeadlineKind::TtyStart => start_timer_expired(server, key),
        DeadlineKind::TtyClipboard => {
            ClientView::new(clients, key).update(|client| {
                client
                    .tty_mut()
                    .remove_flags(TtyFlags::OSC52_QUERY);
            });
        }
        DeadlineKind::TtyBlock => {
            clients
                .output()
                .send(key, TtyOutputCommand::BlockExpired);
        }
        _ => unreachable!("non-TTY deadline dispatched to TTY owner"),
    }
}

/// Completes startup queries, applying fallback features only if no device attributes arrived.
/// Clears colour waits after feature output. Port of `tty_start_timer_callback()`.
pub(crate) fn start_timer_expired(server: ServerBorrow<'_>, key: ClientKey) {
    let client = ClientView::new(server.clients(), key);
    // Step 1: sample device replies before applying fallback feature output.
    let needs_features = client.read(|client| {
        crate::log_debug!("{}: start timer fired", LogBytes::new(client.name()));
        !client
            .tty()
            .flags()
            .intersects(TtyFlags::HAVE_DA | TtyFlags::HAVE_DA2 | TtyFlags::HAVE_XDA)
    });
    if needs_features {
        update_features(server, key);
    }
    // Step 2: finish device requests and clear colour waits after feature output.
    client.update(|client| {
        let tty = client.tty_mut();
        tty.insert_flags(TtyFlags::ALL_REQUESTS);
        tty.remove_flags(TtyFlags::WAIT_BACKGROUND | TtyFlags::WAIT_FOREGROUND);
    });
}

/// Applies raw terminal settings, queues startup output, then arms the query timeout.
/// Port of `tty_start_tty()`. No saved settings means no startup; descriptor/termios errors
/// are tolerated, and output dispatch occurs outside the descriptor and registry borrows.
pub(crate) fn start(server: ServerBorrow<'_>, key: ClientKey, resources: &IoResources) {
    let clients = server.clients();
    let mux = server.mux();
    let formats = server.formats();
    let client = ClientView::new(clients, key);
    // Step 1: require saved settings, then apply raw mode under only the descriptor borrow.
    let saved_termios = client.read(|client| {
        client
            .tty()
            .saved_termios()
            .cloned()
    });
    let Some(mut termios) = saved_termios else {
        client.update(|client| {
            crate::tty::TtyDriver::take_start_requests(client.tty_mut());
        });
        return;
    };
    termios
        .input_modes
        .remove(
            InputModes::IXON
                | InputModes::IXOFF
                | InputModes::ICRNL
                | InputModes::INLCR
                | InputModes::IGNCR
                | InputModes::IMAXBEL
                | InputModes::ISTRIP,
        );
    termios
        .input_modes
        .insert(InputModes::IGNBRK);
    termios
        .output_modes
        .remove(OutputModes::OPOST | OutputModes::ONLCR | OutputModes::OCRNL | OutputModes::ONLRET);
    termios
        .local_modes
        .remove(
            LocalModes::IEXTEN
                | LocalModes::ICANON
                | LocalModes::ECHO
                | LocalModes::ECHOE
                | LocalModes::ECHONL
                | LocalModes::ECHOCTL
                | LocalModes::ECHOPRT
                | LocalModes::ECHOKE
                | LocalModes::ISIG,
        );
    termios.special_codes[SpecialCodeIndex::VMIN] = 1;
    termios.special_codes[SpecialCodeIndex::VTIME] = 0;
    let _ = with_fd(server, key, resources, |fd| {
        if apply_termios(fd, OptionalActions::Now, &termios).is_ok() {
            let _ = tcflush(fd, QueueSelector::OFlush);
        }
    });
    // Step 2: send startup output and any completion requests before arming expiry.
    let clear_on_attach = formats
        .options(OptionOwner::Global)
        .number(b"clear-on-attach")
        != 0;
    clients
        .output()
        .send(key, TtyOutputCommand::Start(clear_on_attach));
    if client.read(|client| {
        client
            .tty()
            .pending_requests()
    }) {
        send_requests(server, key);
    }
    client.update(|client| {
        client
            .tty_mut()
            .arm_deadline(mux.deadlines(), DeadlineKind::TtyStart, TTY_QUERY_TIMEOUT);
    });
}

/// Borrows the registered resource's descriptor only for `use_fd`, without a client borrow.
/// Returns `None` when the client has no fd/resource or its resource no longer has a descriptor.
fn with_fd<R>(
    server: ServerBorrow<'_>,
    key: ClientKey,
    resources: &IoResources,
    use_fd: impl FnOnce(BorrowedFd<'_>) -> R,
) -> Option<R> {
    let (has_fd, resource) = ClientView::new(server.clients(), key).read(|client| {
        (
            client
                .fd()
                .is_some(),
            client
                .tty()
                .native()
                .resource(),
        )
    });
    if !has_fd {
        return None;
    }
    let descriptor = resources
        .descriptor(resource?)
        .ok()?;
    Some(use_fd(descriptor))
}

/// Reads terminal geometry and dispatches its cell/pixel snapshot after releasing the fd borrow.
/// Port of `tty_resize()`. Missing/failed size reads use 80x24 with unknown cell pixels;
/// successful zero dimensions use the same per-axis fallback and may request pixel sizes.
pub(crate) fn resize(server: ServerBorrow<'_>, key: ClientKey, resources: &IoResources) {
    let clients = server.clients();
    // Step 1: resolve geometry while the descriptor is borrowed.
    let reported = with_fd(server, key, resources, terminal_size).flatten();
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
    // Step 2: dispatch only after releasing the descriptor and client borrows.
    clients
        .output()
        .send(
            key,
            TtyOutputCommand::Resize {
                size,
                cell_pixels,
                queryable: reported.is_some(),
            },
        );
}

/// Applies reported features, reapplies overrides when changed, then requests redraw/invalidation.
/// Port of `tty_update_features()`. Resolves overrides and output options outside the client mutation.
pub(crate) fn update_features(server: ServerBorrow<'_>, key: ClientKey) {
    let clients = server.clients();
    let mux = server.mux();
    let formats = server.formats();
    let client = ClientView::new(clients, key);
    // Step 1: resolve overrides from the current terminal name outside mutation.
    let name = client.read(|client| {
        let term = client
            .tty()
            .term();
        term.name()
            .to_vec()
    });
    let globals = mux.globals();
    let override_entries = globals
        .global_options()
        .borrow()
        .array_items(b"terminal-overrides");
    let overrides = entries_for_terminal(override_entries, &name);
    // Step 2: apply features and any resulting overrides within one client borrow.
    client.update(|client| {
        let features = client.effective_features();
        let (changed, enable_utf8) = client
            .tty_mut()
            .term_mut()
            .apply_features(features);
        if enable_utf8 {
            client.mark_utf8();
        }
        if changed {
            let tty = client.tty_mut();
            tty.term_mut()
                .apply_overrides(
                    clients
                        .tty()
                        .tparm_variables(),
                    &overrides,
                );
        }
    });
    // Step 3: resolve output policy and dispatch after the client mutation ends.
    let options = formats.options(OptionOwner::Global);
    let extended_keys = options.number(b"extended-keys") != 0;
    let focus_events = options.number(b"focus-events") != 0;
    clients
        .output()
        .send(
            key,
            TtyOutputCommand::Features {
                extended_keys,
                focus_events,
            },
        );
}

/// Requests suspension with the current clear-on-attach policy and client encoding flags.
/// Port of `tty_stop_tty()`; restoration is deferred until the driver retires active transport.
pub(crate) fn stop(server: ServerBorrow<'_>, key: ClientKey) {
    let clients = server.clients();
    let mux = server.mux();
    let formats = server.formats();
    let clear_on_attach = formats
        .options(OptionOwner::Global)
        .number(b"clear-on-attach")
        != 0;
    ClientView::new(clients, key).update(|client| {
        let flags = client.flags();
        client
            .tty_mut()
            .stop(
                mux.deadlines(),
                clients
                    .tty()
                    .tparm_variables(),
                clear_on_attach,
                flags,
            );
    });
}

/// Requests terminal closure and peer notification after transport retirement and restoration.
/// Port of `tty_close()`; this does not synchronously release the terminal resources.
pub(crate) fn close(server: ServerBorrow<'_>, key: ClientKey) {
    request_close(server, key, true);
}

/// Retires deadlines before requesting closure without a peer notification.
/// Port of `tty_free()`; the driver completes restoration and resource release later.
pub(crate) fn free(server: ServerBorrow<'_>, key: ClientKey) {
    let mux = server.mux();
    // Step 1: remove the current epoch's deadlines before recording closure.
    ClientView::new(server.clients(), key).read(|client| {
        client
            .tty()
            .retire_deadlines(mux.deadlines())
    });
    // Step 2: request close without the normal peer notification.
    request_close(server, key, false);
}

/// Captures restore policy and encoding flags before recording the driver's close intent.
/// A prior suspend restore plan is retained; `notify_peer` controls the eventual exit message.
fn request_close(server: ServerBorrow<'_>, key: ClientKey, notify_peer: bool) {
    let clients = server.clients();
    let mux = server.mux();
    let formats = server.formats();
    let clear_on_attach = formats
        .options(OptionOwner::Global)
        .number(b"clear-on-attach")
        != 0;
    ClientView::new(clients, key).update(|client| {
        let flags = client.flags();
        client
            .tty_mut()
            .request_close(
                mux.deadlines(),
                clients
                    .tty()
                    .tparm_variables(),
                clear_on_attach,
                flags,
                notify_peer,
            );
    });
}

/// Samples the query clock once and sends missing device queries before colour queries.
/// Port of `tty_send_requests()`; pending startup retains intent without output or timestamp updates.
pub(crate) fn send_requests(server: ServerBorrow<'_>, key: ClientKey) {
    let clients = server.clients();
    clients
        .output()
        .send(key, TtyOutputCommand::SendRequests(request_time()));
}

/// Repeats colour queries when forced or past the rate limit, then rearms startup expiry.
/// Port of `tty_repeat_requests()`; a rejected repeat leaves the deadline unchanged.
pub(crate) fn repeat_requests(server: ServerBorrow<'_>, key: ClientKey, force: bool) {
    let clients = server.clients();
    let mux = server.mux();
    // Step 1: output decides whether the repeat is accepted.
    let repeated = clients
        .output()
        .send(key, TtyOutputCommand::RepeatRequests(request_time(), force));
    // Step 2: only an accepted repeat renews startup expiry.
    if repeated != 0 {
        ClientView::new(clients, key).update(|client| {
            client
                .tty_mut()
                .arm_deadline(mux.deadlines(), DeadlineKind::TtyStart, TTY_QUERY_TIMEOUT);
        });
    }
}

/// Sends one outstanding OSC 52 query and arms expiry only when the query was accepted.
/// Port of `tty_clipboard_query()`; unstarted or already-waiting terminals are unchanged.
pub fn clipboard_query(server: ServerBorrow<'_>, key: ClientKey) {
    let clients = server.clients();
    let mux = server.mux();
    // Step 1: output rejects unstarted terminals and duplicate queries.
    let queried = clients
        .output()
        .send(key, TtyOutputCommand::ClipboardQuery);
    // Step 2: only a newly accepted query owns an expiry deadline.
    if queried != 0 {
        ClientView::new(clients, key).update(|client| {
            client
                .tty_mut()
                .arm_deadline(mux.deadlines(), DeadlineKind::TtyClipboard, TTY_QUERY_TIMEOUT);
        });
    }
}

/// Synchronizes terminal modes from a snapshot without retaining storage borrows across output.
/// Port of `server_client_reset_state()`.
pub(crate) fn reset_state(server: ServerBorrow<'_>, key: ClientKey) {
    if let Some(reset) = ResetState::capture(server, key) {
        reset.apply(server, key);
    }
}

/// Copied screen cursor/modes and styling; no screen/grid ownership is retained.
#[derive(Clone, Copy)]
struct ResetScreen {
    mode: ScreenMode,
    cursor_x: u32,
    cursor_y: u32,
    tty: ScreenAppearance,
}

impl From<&Screen> for ResetScreen {
    fn from(screen: &Screen) -> Self {
        let cursor = screen.cursor();
        Self {
            mode: screen.mode(),
            cursor_x: cursor.x,
            cursor_y: cursor.y,
            tty: ScreenAppearance::from(screen),
        }
    }
}

/// Active pane geometry and prompt/scrollbar rules, valid for this client turn.
struct ResetPane {
    key: PaneKey,
    area: Rect<i32>,
    has_prompt: bool,
    prompt_column: u32,
    scrollbar_width: u32,
}

impl ResetPane {
    /// Computes the pane/prompt cursor in viewport cells, hiding clipped or obscured cursors.
    fn cursor(
        &self,
        server: ServerBorrow<'_>,
        reset: &ResetState,
        status_at_top: bool,
        status_lines: u32,
        mode: &mut ScreenMode,
    ) -> Point {
        let Rect {
            origin,
            size,
        } = reset.viewport;
        let pane_origin = self
            .area
            .origin;
        let pane_size = self
            .area
            .size;
        let screen = &reset.screen;
        let column = if self.has_prompt {
            self.prompt_column
        } else {
            screen.cursor_x
        };
        let px = pane_origin.x + column as i32;
        let py = match (self.has_prompt, status_at_top) {
            (true, true) => pane_origin.y,
            (true, false) => pane_origin.y + pane_size.height as i32 - 1,
            (false, _) => pane_origin.y + screen.cursor_y as i32,
        };
        let show_cursor = self.has_prompt || mode.contains(ScreenMode::CURSOR);
        mode.remove(ScreenMode::CURSOR);
        if px < origin.x as i32
            || px > origin.x as i32 + size.width as i32
            || py < origin.y as i32
            || py > origin.y as i32 + size.height as i32
        {
            return Point::default();
        }
        let mut cursor = Point {
            x: (px - origin.x as i32) as u32,
            y: (py - origin.y as i32) as u32,
        };
        let ranges = window_visible_ranges(
            Some((server.mux(), self.key)),
            server
                .ui()
                .with_window_ui(reset.window, |ui| ui.menu_area())
                .flatten(),
            cursor.x as i32,
            cursor.y as i32,
            1,
        );
        let mut visible = window_position_is_visible(&ranges, cursor.x);
        if !self.has_prompt && self.scrollbar_width != 0 {
            let under_scrollbar = if reset.scrollbar_left {
                column < self.scrollbar_width
            } else {
                column >= pane_size.width - self.scrollbar_width
            };
            visible &= !under_scrollbar;
        }
        if visible && show_cursor {
            mode.insert(ScreenMode::CURSOR);
        }
        if visible || !self.has_prompt {
            cursor.y += status_lines;
        }
        cursor
    }
}

/// Snapshot with menu/status/pane precedence; BLOCK is restored only after output sync ends.
struct ResetState {
    window: WindowKey,
    session: SessionKey,
    pane: Option<ResetPane>,
    screen: ResetScreen,
    cursor: Point,
    viewport: Rect,
    saved_block: TtyFlags,
    tty_mode: ScreenMode,
    has_prompt: bool,
    has_menu: bool,
    scrollbar_left: bool,
    scrollbars_auto_hide: bool,
    name: Option<BString>,
}

impl ResetState {
    /// Admits an attached client, then captures status, menu and pane without output callbacks.
    fn capture(server: ServerBorrow<'_>, key: ClientKey) -> Option<Self> {
        // Step 1: control/suspended clients keep BLOCK and all terminal state untouched.
        let (window, active, scrollbar_left, scrollbars_auto_hide) = server
            .clients()
            .with_registry_and_clients(|models, clients| {
                let client = clients
                    .client(key)
                    .expect("reset client is registered");
                if client
                    .flags()
                    .intersects(ClientFlags::CONTROL | ClientFlags::SUSPENDED)
                {
                    return None;
                }
                let window = clients
                    .client_current_window(models, key)
                    .expect("reset client has a current window");
                Some((
                    window
                        .key()
                        .expect("reset window has a key"),
                    window.active_key(),
                    window
                        .scrollbar()
                        .1
                        == ScrollbarPosition::Left,
                    window.scrollbar_auto_hides(),
                ))
            })?;
        let has_menu = server
            .ui()
            .with_window_ui(window, |ui| {
                ui.menu()
                    .is_some()
            })
            .expect("reset window ui is registered");
        // Step 2: clear BLOCK and capture status before applying menu/pane precedence.
        let mut state =
            Self::capture_client(server, key, window, has_menu, scrollbar_left, scrollbars_auto_hide);
        if has_menu {
            server
                .ui()
                .with_window_ui_mut(window, |ui| {
                    let menu = ui
                        .menu_mut()
                        .as_deref_mut()
                        .expect("reset menu is present");
                    state.cursor = menu.cursor();
                    state.screen = ResetScreen::from(&*menu.screen());
                })
                .expect("reset window ui is registered");
        }
        if let Some(key) = active {
            state.capture_pane(server, key);
        }
        Some(state)
    }

    /// Captures terminal and status facts together while temporarily clearing BLOCK.
    fn capture_client(
        server: ServerBorrow<'_>,
        key: ClientKey,
        window: WindowKey,
        has_menu: bool,
        scrollbar_left: bool,
        scrollbars_auto_hide: bool,
    ) -> Self {
        server
            .ui()
            .with_client_and_view_mut(key, |client, view| {
                let tty = client.tty_mut();
                let saved_block = tty.flags() & TtyFlags::BLOCK;
                tty.remove_flags(TtyFlags::BLOCK);
                let viewport = tty
                    .viewport()
                    .area;
                let tty_mode = tty.mode();
                Self {
                    window,
                    session: client
                        .session_key()
                        .expect("reset client has a session"),
                    pane: None,
                    screen: ResetScreen::from(
                        view.status_line()
                            .active_screen(),
                    ),
                    cursor: Point::default(),
                    viewport,
                    saved_block,
                    tty_mode,
                    has_prompt: view
                        .prompt()
                        .is_some(),
                    has_menu,
                    scrollbar_left,
                    scrollbars_auto_hide,
                    name: (log_get_level() != 0).then(|| BString::from(client.name())),
                }
            })
            .expect("reset client is registered")
    }

    /// Captures visible screen, prompt and scrollbar facts after menu capture.
    fn capture_pane(&mut self, server: ServerBorrow<'_>, key: PaneKey) {
        let mux = server.mux();
        let (has_prompt, prompt_column) = server
            .ui()
            .with_pane_ui(key, |ui| (ui.has_prompt(), ui.prompt_column()))
            .unwrap_or((false, 0));
        mux.with_registry(|models| {
            let pane = models
                .pane(key)
                .expect("active reset pane is registered");
            let window = models
                .window(self.window)
                .expect("reset window is registered");
            server
                .ui()
                .with_pane_uis(|uis| {
                    let screens = mux
                        .screens()
                        .borrow();
                    let screens = screens
                        .get(key)
                        .expect("reset pane screens are registered");
                    if !self.has_menu && !self.has_prompt {
                        self.screen = match uis
                            .get(key)
                            .and_then(PaneUi::visible_mode)
                        {
                            Some(mode) => mode.with_screen(|screen| ResetScreen::from(screen)),
                            None => ResetScreen::from(screens.base()),
                        };
                    }
                    let modes = pane.scrollbar_modes(models, window);
                    let auto_visible = pane
                        .scrollbar_facts()
                        .visible;
                    let alternate = screens.is_alternate();
                    let scrollbar_width = if pane.scrollbar_overlay(window, modes, alternate)
                        && pane.scrollbar_visible(window, modes, auto_visible, alternate)
                    {
                        (pane
                            .scrollbar_style()
                            .scrollbar_width() as u32)
                            .min(
                                pane.size()
                                    .width,
                            )
                    } else {
                        0
                    };
                    self.pane = Some(ResetPane {
                        key,
                        area: Rect {
                            origin: pane.position(),
                            size: pane.size(),
                        },
                        has_prompt,
                        prompt_column,
                        scrollbar_width,
                    });
                });
        });
    }

    /// Resolves status/menu/pane cursor precedence after the snapshot's borrows have ended.
    fn cursor_modes(
        &self,
        server: ServerBorrow<'_>,
        key: ClientKey,
        mode: &mut ScreenMode,
    ) -> (Point, ScreenMode, bool) {
        if self.has_prompt {
            return (StatusView::new(server.ui()).prompt_cursor(key), ScreenMode::empty(), true);
        }
        let mut cursor = self.cursor;
        let Some(pane) = &self.pane else {
            return (cursor, ScreenMode::empty(), false);
        };
        let status = StatusView::new(server.ui());
        let top = status.at_line(key) == Some(0);
        let lines = if top { status.line_size(key) } else { 0 };
        if !self.has_menu {
            cursor = pane.cursor(server, self, top, lines, mode);
            let pane_mode = if pane.has_prompt {
                ScreenMode::empty()
            } else {
                self.screen
                    .mode
            };
            return (cursor, pane_mode, pane.has_prompt);
        }
        let Rect {
            origin,
            size,
        } = self.viewport;
        if cursor.x < origin.x
            || cursor.x >= origin.x + size.width
            || cursor.y < origin.y
            || cursor.y >= origin.y + size.height
        {
            mode.remove(ScreenMode::CURSOR);
        } else {
            cursor.x -= origin.x;
            cursor.y = cursor.y - origin.y + lines;
        }
        (cursor, ScreenMode::empty(), true)
    }

    /// Checks the current visible pane screens, not their saved base-screen modes.
    fn mouse_all(&self, server: ServerBorrow<'_>) -> bool {
        let mux = server.mux();
        mux.with_registry(|registry| {
            let window = registry
                .window(self.window)
                .expect("mouse reset window is registered");
            server
                .ui()
                .with_pane_uis(|uis| {
                    let screens = mux
                        .screens()
                        .borrow();
                    window
                        .pane_keys()
                        .any(|key| {
                            let read = |screen: &Screen| {
                                screen
                                    .mode()
                                    .contains(ScreenMode::MOUSE_ALL)
                            };
                            match uis
                                .get(key)
                                .and_then(PaneUi::visible_mode)
                            {
                                Some(mode) => mode.with_screen(read),
                                None => screens
                                    .get(key)
                                    .is_some_and(|screens| read(screens.base())),
                            }
                        })
                })
        })
    }

    /// Applies ordered terminal output, restoring BLOCK only after the final SyncEnd.
    fn apply(self, server: ServerBorrow<'_>, client_key: ClientKey) {
        let clients = server.clients();
        let formats = server.formats();
        let mut mode = self
            .screen
            .mode;
        if let Some(name) = &self.name {
            crate::log_debug!("server_client_reset_state: client {} mode {mode}", LogBytes::new(name));
        }
        // Step 1: resolve cursor, synchronization and mouse rules outside capture borrows.
        let (cursor, pane_mode, prompt_active) = self.cursor_modes(server, client_key, &mut mode);
        let mut tty_screen = Some(
            self.screen
                .tty,
        );
        if pane_mode.contains(ScreenMode::SYNC) {
            mode.remove(ScreenMode::CURSOR_MODES);
            mode |= self.tty_mode & ScreenMode::CURSOR_MODES;
            tty_screen = None;
        }
        let options = formats.options(OptionOwner::Session(self.session));
        if options.number(b"mouse") != 0 {
            if !self.has_menu {
                mode.remove(ScreenMode::ALL_MOUSE_MODES);
                if self.mouse_all(server) {
                    mode.insert(ScreenMode::MOUSE_ALL);
                }
            }
            if options.number(b"focus-follows-mouse") != 0 || self.scrollbars_auto_hide {
                mode.insert(ScreenMode::MOUSE_ALL);
            } else if !mode.contains(ScreenMode::MOUSE_ALL) {
                mode.insert(ScreenMode::MOUSE_BUTTON);
            }
        }
        if prompt_active {
            mode.remove(ScreenMode::BRACKET_PASTE);
        }
        // Step 2: preserve C's output order and restore BLOCK last.
        clients
            .output()
            .send(client_key, TtyOutputCommand::RegionOff);
        clients
            .output()
            .send(client_key, TtyOutputCommand::MarginOff);
        if !pane_mode.contains(ScreenMode::SYNC) {
            let (x, y) = (cursor.x, cursor.y);
            crate::log_debug!("server_client_reset_state: cursor to {x},{y}");
            clients
                .output()
                .send(client_key, TtyOutputCommand::Cursor(x, y));
        }
        clients
            .output()
            .send(client_key, TtyOutputCommand::Mode(mode, tty_screen));
        clients
            .output()
            .send(client_key, TtyOutputCommand::Reset);
        clients
            .output()
            .send(client_key, TtyOutputCommand::SyncEnd);
        ClientView::new(clients, client_key).update(|client| {
            client
                .tty_mut()
                .insert_flags(self.saved_block)
        });
    }
}

#[cfg(test)]
mod tests {
    mod reset_state {
        use super::super::{
            ClientView, Point, ResetScreen, ResetState, Screen, ScreenMode, TtyFlags, TtyOutputCommand,
            reset_state,
        };
        use crate::tty::term::TermCaps;
        use crate::tty::test_support::Fixture;

        #[test]
        fn cursor_and_modes_are_copied_before_terminal_dispatch() {
            let mut screen = Screen::default();
            screen.set_cursor(Point {
                x: 7,
                y: 3,
            });
            screen.set_mode(ScreenMode::CURSOR | ScreenMode::MOUSE_ALL);
            let snapshot = ResetScreen::from(&screen);
            screen.set_cursor(Point::default());
            screen.remove_mode(ScreenMode::CURSOR);
            assert_eq!((snapshot.cursor_x, snapshot.cursor_y), (7, 3));
            assert_eq!(snapshot.mode, ScreenMode::CURSOR | ScreenMode::MOUSE_ALL);
        }

        #[test]
        fn base_sync_does_not_defer_copy_mode_cursor() {
            use crate::emulator::test_support::input::PaneFixture;
            use crate::language::Args;
            use crate::ui::mode::copy::WINDOW_COPY_MODE;
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let pane = fixture.pane();
            let client = core
                .client_borrow()
                .with_clients(|clients| clients.client_keys()[0]);
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    let window = registry
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active_key(Some(pane));
                });
            fixture.parse(b"copy cursor");
            let mut args = Args::default();
            assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                Some(pane),
                &WINDOW_COPY_MODE,
                None,
                None,
                Some(&mut args)
            ));
            core.mux_borrow()
                .with_registry_and_screens_mut(|_, screens| {
                    screens
                        .get_mut(pane)
                        .unwrap()
                        .base_mut()
                        .insert_mode(ScreenMode::SYNC)
                });
            core.client_borrow()
                .output()
                .send(client, TtyOutputCommand::Cursor(0, 4));
            let before = fixture
                .tty_bytes(0)
                .len();
            let reset = ResetState::capture(core.server_borrow(), client).unwrap();
            assert!(
                reset
                    .pane
                    .is_some()
            );
            assert!(
                !reset
                    .screen
                    .mode
                    .contains(ScreenMode::SYNC)
            );
            let expected = format!(
                "C{};{};",
                reset
                    .screen
                    .cursor_y
                    + 1,
                reset
                    .screen
                    .cursor_x
                    + 1
            );
            reset.apply(core.server_borrow(), client);
            let output = fixture.tty_bytes(0);
            assert!(
                output[before..]
                    .windows(expected.len())
                    .any(|bytes| bytes == expected.as_bytes()),
                "copy cursor not sent during base sync: {:?}",
                &output[before..]
            );
        }

        #[test]
        fn suspended_client_keeps_its_terminal() {
            let fixture = Fixture::new();
            let core = fixture.core();
            let key = fixture.client_key();
            fixture.with_registered_tty(|tty| tty.install_term(Box::new(TermCaps::new(b"test", None))));
            core.client_borrow()
                .output()
                .send(key, TtyOutputCommand::Mode(ScreenMode::CURSOR | ScreenMode::MOUSE_ALL, None));
            ClientView::new(core.client_borrow(), key).update(|client| {
                client.suspend();
                client
                    .tty_mut()
                    .insert_flags(TtyFlags::BLOCK);
            });
            let before = fixture.with_registered_tty(|tty| (tty.flags(), tty.mode(), tty.output_len()));
            reset_state(core.server_borrow(), key);
            let after = fixture.with_registered_tty(|tty| (tty.flags(), tty.mode(), tty.output_len()));
            assert_eq!(after, before, "suspended terminal was changed");
            assert_eq!(after.2, before.2, "suspended client received terminal output");
        }
    }

    use super::*;
    use crate::config::options::OptionDef;
    use crate::runtime::{QuiesceIntent, QuiesceOutcome};
    use crate::tty::test_support::{self, Fixture};
    use crate::tty::{Tty, TtyDriver};

    mod client_features {
        use super::*;
        use crate::client::test_support::register_test_client;
        use crate::tty::features::tty_get_features;

        /// Given an explicit exclusion, when later feature replies add it, then it remains disabled.
        #[test]
        fn exclusions_survive_later_feature_replies() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = register_test_client(&core, b"features\xff");
            let client = ClientView::new(core.client_borrow(), key);
            client.update(|client| {
                client
                    .terminal_mut()
                    .add_terminal_features(b"256,clipboard@", b",");
            });
            // When
            client.update(|client| {
                client
                    .terminal_mut()
                    .add_terminal_features(b"clipboard,focus", b",");
            });
            // Then
            let names = client.read(|client| tty_get_features(client.effective_features()));
            assert_eq!(names.as_bytes(), b"256,focus", "excluded clipboard was restored");
        }

        /// Given a feature reply with an unknown name, when parsed, then only preceding names are applied.
        #[test]
        fn unknown_feature_ends_the_reply() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = register_test_client(&core, b"features");
            let client = ClientView::new(core.client_borrow(), key);
            // When
            client.update(|client| {
                client
                    .terminal_mut()
                    .add_terminal_features(b"256,unknown,focus", b",");
            });
            // Then
            let names = client.read(|client| tty_get_features(client.effective_features()));
            assert_eq!(names.as_bytes(), b"256", "features after the unknown name were applied");
        }
    }

    /// C tty.c:278-282 and tty-term.c:696,713 release failed discovery before closing the old terminal.
    #[test]
    fn failed_open_releases_new_and_old_registrations_before_close_completes() {
        use crate::app::core::test_support::test_core;
        use crate::app::driver::RoleDriver;
        use crate::client::test_support::register_test_client;
        use crate::client::{ClientView, dispatch_client_message};
        use crate::ipc::{PeerMessage, PeerMessageHeader};
        use crate::kernel::error::Message;
        use crate::process::MessageType;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = test_core();
        let core = owner.shared_state();
        crate::command::test_support::initialize_options(&core);
        let key = register_test_client(&core, b"failed-open");
        let mut driver = RoleDriver::start(owner).unwrap();
        let term = create_term(
            core.server_borrow(),
            key,
            b"old",
            &[BString::from(b"clear=clear"), BString::from(b"cup=cursor")],
        )
        .unwrap();
        let id = term
            .term_id()
            .unwrap();
        let clients = core.client_borrow();
        let client = ClientView::new(clients, key);
        client.update(|client| {
            let tty = client.tty_mut();
            tty.install_term(term);
            tty.insert_flags(TtyFlags::OPENED);
            tty.feed_input(b"retained-input");
        });
        let name = b"failed\0";
        let message_type = MessageType::MSG_IDENTIFY_TERM;
        let mut message = PeerMessage::from_parts(
            PeerMessageHeader {
                message_type: u32::from(message_type),
                encoded_len: (crate::ipc::codec::WIRE_HEADER_LEN + name.len()) as u32,
                peer_id: 0,
                process_id: 0,
            },
            name.to_vec(),
            None,
        );
        dispatch_client_message(
            &client,
            message_type,
            &mut message,
            driver
                .io_context()
                .process_io(),
        )
        .unwrap();
        assert_eq!(
            clients
                .tty()
                .terms_newest_first(),
            [id]
        );

        let error = open_terminal(core.server_borrow(), key).unwrap_err();

        assert_eq!(error.message(), b"terminal does not support clear");
        assert!(
            clients
                .tty()
                .terms_newest_first()
                .is_empty()
        );
        client.read(|client| {
            let tty = client.tty();
            assert!(!tty.has_term());
            assert_eq!(
                tty.native()
                    .stop_intent(),
                Some(QuiesceIntent::Close)
            );
            assert!(
                tty.flags()
                    .contains(TtyFlags::OPENED)
            );
            assert_eq!(tty.input(), b"retained-input");
        });
    }

    /// Given a closed descriptor, when a resize arrives, then the registered terminal uses C's fallback size.
    #[test]
    fn resize_without_a_descriptor_uses_the_default_size() {
        // Given
        let fixture = Fixture::new();
        ClientView::new(
            fixture
                .core()
                .client_borrow(),
            fixture.client_key(),
        )
        .update(crate::client::Client::forget_fd);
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
        resize(
            fixture
                .core()
                .server_borrow(),
            fixture.client_key(),
            &IoResources::default(),
        );
        // Then
        fixture.with_registered_tty(|tty| {
            assert_eq!(
                tty.size(),
                Size {
                    width: 80,
                    height: 24
                },
                "closed terminal dimensions"
            );
            assert_eq!(
                tty.cell_pixels(),
                Size {
                    width: 0,
                    height: 0
                },
                "closed terminal cell pixels"
            );
            assert_eq!(tty.output_len(), 0, "closed terminal sent a size query");
        });
    }

    mod queries {
        use super::*;
        use crate::runtime::DeadlineOwner;

        const COLOUR_QUERIES: &[u8] = b"\x1B]10;?\x1B\\\x1B]11;?\x1B\\";

        /// A started VT100-like terminal with clipboard query support.
        fn terminal() -> Fixture {
            let fixture = Fixture::new();
            let capabilities = [b"clear=clear".as_slice(), b"cup=cursor", b"XT=1", b"Ms=clipboard:%p1%s:%p2%s"]
                .map(BString::from);
            let term = create_term(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
                b"test",
                &capabilities,
            )
            .expect("VT100 terminal capabilities");
            update(&fixture, |tty| {
                tty.install_term(term);
                tty.remove_flags(tty.flags());
                tty.insert_flags(TtyFlags::STARTED);
            });
            fixture
        }

        /// Reads the registered terminal used by the borrowed-root view.
        fn read<R>(fixture: &Fixture, read: impl FnOnce(&Tty) -> R) -> R {
            ClientView::new(
                fixture
                    .core()
                    .client_borrow(),
                fixture.client_key(),
            )
            .read(|client| read(client.tty()))
        }

        /// Commits test input without retaining a client borrow across dispatch.
        fn update(fixture: &Fixture, update: impl FnOnce(&mut Tty)) {
            ClientView::new(
                fixture
                    .core()
                    .client_borrow(),
                fixture.client_key(),
            )
            .update(|client| update(client.tty_mut()));
        }

        /// Reads the registered terminal's deadline owner, which exists once the fixture registered its resource.
        fn owner(fixture: &Fixture) -> DeadlineOwner {
            read(fixture, |tty| {
                tty.native()
                    .deadline_owner()
                    .expect("test TTY has no resource epoch")
            })
        }

        fn output_bytes(fixture: &Fixture) -> Vec<u8> {
            test_support::tty_bytes(fixture.core(), fixture.client_key())
        }

        fn prepare_start(fixture: &Fixture, save_termios: bool) {
            let core = fixture.core();
            let globals = core
                .mux_borrow()
                .globals();
            let mut options = globals
                .global_options()
                .borrow_mut();
            let definition = OptionDef::find(b"clear-on-attach").expect("clear-on-attach option");
            options.set_default(definition, None);
            drop(options);
            update(fixture, |tty| {
                tty.remove_flags(tty.flags());
                tty.insert_flags(TtyFlags::OPENED);
                tty.request_start();
                if save_termios {
                    let (_master, slave) = crate::platform::pty::open_pty(None, None)
                        .expect("startup PTY")
                        .into_parts();
                    tty.initialize_from_fd(slave.as_fd())
                        .expect("saved startup settings");
                }
            });
        }

        #[test]
        fn completion_before_start_sends_one_query_batch_after_start() {
            let runtime = crate::runtime::build_current_thread().expect("startup runtime");
            let _entered = runtime.enter();
            let fixture = terminal();
            prepare_start(&fixture, true);
            send_requests(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
            );
            send_requests(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
            );
            assert_eq!(read(&fixture, Tty::output_len), 0);
            assert_eq!(read(&fixture, Tty::last_requests), 0);

            start(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
                &IoResources::default(),
            );
            let queries = [b"\x1b[c\x1b[>c\x1b[>q\x1b[?2026$p".as_slice(), COLOUR_QUERIES].concat();
            let bytes = output_bytes(&fixture);
            assert!(bytes.ends_with(&queries), "startup output: {bytes:?}");
            assert_eq!(
                bytes
                    .windows(queries.len())
                    .filter(|batch| *batch == queries)
                    .count(),
                1
            );
            assert!(read(&fixture, |tty| tty.last_requests() > 0));
        }

        #[test]
        fn completion_after_start_keeps_device_and_colour_query_order() {
            let fixture = terminal();
            send_requests(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
            );
            assert_eq!(
                output_bytes(&fixture),
                [b"\x1b[c\x1b[>c\x1b[>q\x1b[?2026$p".as_slice(), COLOUR_QUERIES].concat()
            );
        }

        #[test]
        fn suspend_resume_does_not_replay_startup_requests() {
            let runtime = crate::runtime::build_current_thread().expect("resume runtime");
            let _entered = runtime.enter();
            let fixture = terminal();
            prepare_start(&fixture, true);
            send_requests(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
            );
            start(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
                &IoResources::default(),
            );
            output_bytes(&fixture);

            stop(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
            );
            update(&fixture, |tty| {
                TtyDriver::finish_stop(tty, &QuiesceOutcome::Suspended);
                tty.request_start();
            });
            start(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
                &IoResources::default(),
            );
            let bytes = output_bytes(&fixture);
            assert!(
                !bytes
                    .windows(3)
                    .any(|query| query == b"\x1b[c"),
                "resume repeated DA: {bytes:?}"
            );
            assert!(
                !bytes
                    .windows(COLOUR_QUERIES.len())
                    .any(|query| query == COLOUR_QUERIES)
            );
        }

        #[test]
        fn failed_start_discards_requests_before_a_later_start() {
            let runtime = crate::runtime::build_current_thread().expect("startup runtime");
            let _entered = runtime.enter();
            let fixture = terminal();
            prepare_start(&fixture, false);
            send_requests(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
            );
            start(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
                &IoResources::default(),
            );
            assert_eq!(read(&fixture, Tty::output_len), 0);
            prepare_start(&fixture, true);
            start(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
                &IoResources::default(),
            );
            let bytes = output_bytes(&fixture);
            assert!(
                !bytes
                    .windows(3)
                    .any(|query| query == b"\x1b[c")
            );
        }

        #[test]
        fn close_and_free_discard_requests_before_a_later_start() {
            let runtime = crate::runtime::build_current_thread().expect("close runtime");
            let _entered = runtime.enter();
            for release in [false, true] {
                let fixture = terminal();
                prepare_start(&fixture, true);
                send_requests(
                    fixture
                        .core()
                        .server_borrow(),
                    fixture.client_key(),
                );
                if release {
                    free(
                        fixture
                            .core()
                            .server_borrow(),
                        fixture.client_key(),
                    );
                } else {
                    close(
                        fixture
                            .core()
                            .server_borrow(),
                        fixture.client_key(),
                    );
                }
                send_requests(
                    fixture
                        .core()
                        .server_borrow(),
                    fixture.client_key(),
                );
                update(&fixture, |tty| TtyDriver::finish_stop(tty, &QuiesceOutcome::Suspended));
                prepare_start(&fixture, true);
                start(
                    fixture
                        .core()
                        .server_borrow(),
                    fixture.client_key(),
                    &IoResources::default(),
                );
                let bytes = output_bytes(&fixture);
                assert!(
                    !bytes
                        .windows(3)
                        .any(|query| query == b"\x1b[c"),
                    "close/free replay: {bytes:?}"
                );
            }
        }

        /// Given some device replies already received, when sending requests, then missing queries precede colours.
        #[test]
        fn only_missing_device_queries_are_sent_in_order() {
            // Given
            let fixture = terminal();
            update(&fixture, |tty| tty.insert_flags(TtyFlags::HAVE_DA2 | TtyFlags::HAVE_SYNC));
            // When
            send_requests(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
            );
            // Then
            let bytes = output_bytes(&fixture);
            assert_eq!(bytes, [b"\x1b[c\x1b[>q".as_slice(), COLOUR_QUERIES].concat(), "request bytes");
            assert!(
                read(&fixture, |tty| tty
                    .flags()
                    .contains(TtyFlags::WAIT_BACKGROUND | TtyFlags::WAIT_FOREGROUND)),
                "colour waits"
            );
            assert!(read(&fixture, |tty| tty.last_requests() > 0), "request timestamp");
        }

        /// Given no startup request, when queries are requested, then neither bytes nor flags change.
        #[test]
        fn unstarted_terminal_sends_nothing() {
            // Given
            let fixture = terminal();
            update(&fixture, |tty| tty.remove_flags(tty.flags()));
            // When
            send_requests(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
            );
            repeat_requests(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
                true,
            );
            clipboard_query(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
            );
            // Then
            assert_eq!(read(&fixture, Tty::output_len), 0, "unstarted output");
            assert_eq!(read(&fixture, Tty::last_requests), 0, "unstarted timestamp");
            assert!(!read(&fixture, Tty::pending_requests));
            assert!(
                read(&fixture, |tty| tty
                    .flags()
                    .is_empty()),
                "unstarted flags"
            );
        }

        /// Given a recent colour query, when repeated unforced and forced, then only the forced repeat emits bytes.
        #[test]
        fn force_bypasses_the_repeat_limit() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = terminal();
            let clients = fixture
                .core()
                .client_borrow();
            clients
                .output()
                .send(fixture.client_key(), TtyOutputCommand::SendRequests(request_time()));
            output_bytes(&fixture);
            // When
            repeat_requests(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
                false,
            );
            // Then
            assert_eq!(read(&fixture, Tty::output_len), 0, "unforced repeat");
            // When
            repeat_requests(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
                true,
            );
            // Then
            let bytes = output_bytes(&fixture);
            assert_eq!(bytes, COLOUR_QUERIES, "forced repeat");
            let mux = fixture
                .core()
                .mux_borrow();
            assert!(
                mux.deadlines()
                    .is_armed(owner(&fixture), DeadlineKind::TtyStart),
                "start deadline"
            );
        }

        /// Given a started clipboard-capable terminal, when queried twice, then only one query and deadline exist.
        #[test]
        fn outstanding_clipboard_query_is_not_duplicated() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = terminal();
            // When
            clipboard_query(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
            );
            clipboard_query(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
            );
            // Then
            let bytes = output_bytes(&fixture);
            assert_eq!(bytes, b"clipboard::?", "clipboard query");
            assert!(
                read(&fixture, |tty| tty
                    .flags()
                    .contains(TtyFlags::OSC52_QUERY)),
                "clipboard pending"
            );
            let mux = fixture
                .core()
                .mux_borrow();
            assert!(
                mux.deadlines()
                    .is_armed(owner(&fixture), DeadlineKind::TtyClipboard),
                "clipboard deadline"
            );
        }
    }
}
