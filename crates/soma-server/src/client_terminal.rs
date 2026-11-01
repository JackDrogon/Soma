use std::io;
use std::io::IsTerminal;
use std::os::fd::{AsFd, BorrowedFd};

use bstr::BString;
use rustix::termios;
use rustix::termios::{
    InputModes, LocalModes, OptionalActions, OutputModes, QueueSelector, SpecialCodeIndex, tcflush,
};
use soma_client::client_view::ClientView;
use soma_config::options::option_owner::OptionOwner;
use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_state::DueDeadline;
use soma_emulator::screen::screen::{Screen, ScreenMode};
use soma_emulator::screen_output::ScreenAppearance;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::error::{ClientError, Result};
use soma_kernel::geometry::{Point, Rect, Size};
use soma_kernel::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
use soma_mux::window::appearance::ScrollbarPosition;
use soma_mux::window::visible::{window_position_is_visible, window_visible_ranges};
use soma_platform::defaults;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::log::logger::log_get_level;
use soma_platform::termios::apply_termios;
use soma_runtime::io_resources::io_resources::IoResources;
use soma_tty::client_tty::tty::TtyFlags;
use soma_tty::client_tty::tty_client::{TTY_QUERY_TIMEOUT, request_time};
use soma_tty::client_tty::tty_command_context::TtyOutputCommand;
use soma_tty::client_tty::tty_driver;
use soma_tty::driver::terminal_modes::terminal_size;
use soma_tty::keys::key_trie::KeyTrie;
use soma_tty::term::{TermCaps, TermDiscoveryInput, entries_for_terminal, tty_term_create};
use soma_ui::pane::pane_ui::PaneUi;
use soma_ui::status::view::StatusView;

use super::server_borrow::ServerBorrow;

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
    let mut is_server_terminal = tty_name.as_slice() == defaults::PATH_TTY.as_bytes();
    if !is_server_terminal {
        let (stdin, stdout, stderr) = (io::stdin(), io::stdout(), io::stderr());
        for descriptor in [stdin.as_fd(), stdout.as_fd(), stderr.as_fd()] {
            if !IsTerminal::is_terminal(&descriptor) {
                continue;
            }
            if let Ok(name) = termios::ttyname(descriptor, Vec::new())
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
        soma_platform::log_debug!("{}: start timer fired", LogBytes::new(client.name()));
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
            tty_driver::TtyDriver::take_start_requests(client.tty_mut());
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
pub fn resize(server: ServerBorrow<'_>, key: ClientKey, resources: &IoResources) {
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
            soma_platform::log_debug!("server_client_reset_state: client {} mode {mode}", LogBytes::new(name));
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
            soma_platform::log_debug!("server_client_reset_state: cursor to {x},{y}");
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

/// Test access to capturing, inspecting, and applying the private terminal-reset snapshot.
#[cfg(test)]
pub mod test_hooks {
    use super::{ClientKey, ResetState, ScreenMode, ServerBorrow};

    /// A captured terminal reset for tests above the server: the private snapshot, read through named facts and
    /// applied as `reset_state` applies it.
    pub struct ResetProbe(ResetState);

    impl ResetProbe {
        /// `ResetState::capture`: `None` for a client whose terminal state is left untouched.
        pub fn capture(server: ServerBorrow<'_>, key: ClientKey) -> Option<Self> {
            ResetState::capture(server, key).map(Self)
        }

        /// Whether a pane's cursor and area were captured.
        pub fn has_pane(&self) -> bool {
            self.0
                .pane
                .is_some()
        }

        /// The captured screen's modes.
        pub fn screen_mode(&self) -> ScreenMode {
            self.0
                .screen
                .mode
        }

        /// The captured screen's cursor, `(x, y)`.
        pub fn screen_cursor(&self) -> (u32, u32) {
            let screen = &self
                .0
                .screen;
            (screen.cursor_x, screen.cursor_y)
        }

        /// Applies the captured reset to `key`'s terminal.
        pub fn apply(self, server: ServerBorrow<'_>, key: ClientKey) {
            self.0
                .apply(server, key);
        }
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::error::{ClientError, Code};

    use crate::test_fixtures as S;

    mod opening {
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::error::Message;

        use crate::test_fixtures as S;

        /// Given a control client without a terminal, when opened, then no terminal is required.
        #[test]
        fn control_clients_skip_terminal_open() {
            use crate::client_terminal;
            // Given
            let fixture = S::ServerFixture::new();
            let key = fixture
                .ui()
                .client_with(b"control", ClientFlags::CONTROL, None);

            // When / Then
            client_terminal::open(fixture.borrow(), key).unwrap();
        }

        /// Given the server's controlling-terminal path, when opened, then the exact rejection bytes survive.
        #[test]
        fn server_terminal_refused() {
            use crate::client_terminal;
            // Given
            let fixture = S::ServerFixture::new();
            let key = fixture
                .ui()
                .client(b"/dev/tty");

            // When / Then
            let error = client_terminal::open(fixture.borrow(), key).unwrap_err();
            assert_eq!(error.message(), b"can't use /dev/tty");
        }
    }

    #[test]
    fn terminal_required() {
        use soma_kernel::error::Message;
        let fixture = S::ServerFixture::new();
        let key = fixture
            .ui()
            .client(b"nonterminal");

        let error = open(fixture.borrow(), key).expect_err("non-terminal client opened");

        assert!(matches!(error.code(), Code::Client(ClientError::ConnectionTerminalRequired)));
        assert_eq!(error.message(), b"not a terminal");
    }

    /// Given the server's controlling terminal, when opened, then rejection precedes terminal flags.
    #[test]
    fn server_terminal_refused() {
        use soma_kernel::error::Message;
        let fixture = S::ServerFixture::new();
        let key = fixture
            .ui()
            .client(b"/dev/tty");

        let error = open(fixture.borrow(), key).unwrap_err();

        assert!(matches!(error.code(), Code::Client(ClientError::ConnectionTerminalInUse { .. })));
        assert_eq!(error.message(), b"can't use /dev/tty");
    }

    mod retirement {
        use bstr::BString;
        use soma_config::options::option_def::OptionDef;
        use soma_kernel::error::Message;
        use soma_tty::features::tty_get_features;

        use crate::client_terminal::create_term;
        use crate::test_fixtures as S;

        #[test]
        fn missing_required_capabilities_leave_no_registered_id() {
            let fixture = S::ServerFixture::new();
            let client = fixture
                .ui()
                .client(b"incomplete");
            let tty = fixture
                .borrow()
                .clients()
                .tty();
            for (capability, message) in [
                (b"cup=cursor".as_slice(), b"terminal does not support clear".as_slice()),
                (b"clear=clear", b"terminal does not support cup"),
            ] {
                let result = create_term(fixture.borrow(), client, b"incomplete", &[BString::from(capability)]);
                let Err(error) = result else {
                    panic!("incomplete terminal unexpectedly succeeded");
                };
                assert_eq!(error.message(), message);
                assert!(
                    tty.terms_newest_first()
                        .is_empty()
                );
            }
        }

        /// C tty-term.c:576,618-658,696,713 keeps failed-discovery features but removes only its list entry.
        #[test]
        fn failed_discovery_keeps_features_and_surviving_term_order() {
            let fixture = S::ServerFixture::new();
            let client = fixture
                .ui()
                .client(b"retirement");
            let clients = fixture
                .borrow()
                .clients();
            let create = |name: &[u8], capabilities: &[BString]| {
                create_term(fixture.borrow(), client, name, capabilities)
            };
            let capabilities = [BString::from(b"clear=clear"), BString::from(b"cup=cursor")];
            let first = create(b"first", &capabilities).unwrap();
            let middle = create(b"middle", &capabilities).unwrap();
            let newest = create(b"newest", &capabilities).unwrap();
            let ids = [
                newest
                    .term_id()
                    .unwrap(),
                middle
                    .term_id()
                    .unwrap(),
                first
                    .term_id()
                    .unwrap(),
            ];
            assert_eq!(
                clients
                    .tty()
                    .terms_newest_first(),
                ids
            );
            {
                let globals = fixture
                    .borrow()
                    .mux()
                    .globals();
                let mut options = globals
                    .global_options()
                    .borrow_mut();
                let definition = OptionDef::find(b"terminal-features").unwrap();
                options
                    .set_default(definition, None)
                    .array_set(b"0", b"failed:RGB:sync", false)
                    .unwrap();
            }

            let Err(error) = create(b"failed", &[BString::from(b"cup=cursor")]) else {
                panic!("incomplete terminal unexpectedly succeeded");
            };
            assert_eq!(error.message(), b"terminal does not support clear");
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(client)
                    .unwrap();
                let features = client
                    .terminal_mut()
                    .term_features();
                assert_eq!(tty_get_features(features), b"RGB,sync");
                assert_eq!(client.effective_features(), features);
                assert!(
                    !client
                        .tty()
                        .has_term(),
                    "failed discovery installed capabilities"
                );
            });
            assert_eq!(
                clients
                    .tty()
                    .terms_newest_first(),
                ids,
                "failed registration leaked or reordered terms"
            );

            middle.release(clients.tty());
            assert_eq!(
                clients
                    .tty()
                    .terms_newest_first(),
                [ids[0], ids[2]]
            );
            first.release(clients.tty());
            assert_eq!(
                clients
                    .tty()
                    .terms_newest_first(),
                [ids[0]]
            );
            newest.release(clients.tty());
            assert!(
                clients
                    .tty()
                    .terms_newest_first()
                    .is_empty()
            );
        }
    }

    mod capability_snapshot {
        //! What a terminal description ends up holding for a fixed corpus of client
        //! capability snapshots, `terminal-overrides` and `terminal-features`.
        //!
        //! Every observable result (each code as `show-messages -T` describes it,
        //! flags, applied features, the ACS table, parameterised expansions, feature
        //! queries, a later feature update and the registry order) is rendered into
        //! one transcript whose hash is pinned. The hash was recorded from the
        //! C-shaped `tty_term` before its representation changed.

        use bstr::BString;
        use soma_config::options::option_def::OptionDef;
        use soma_tty::term::TtyCode;

        use crate::client_terminal::create_term;
        use crate::server_borrow::ServerBorrow;
        use crate::test_fixtures as S;

        const OVERRIDES: [&str; 8] = [
            "snap-*:colors=88:U8=0",
            "snap-over*:Tc:Ms@:Cs=\\E]12;%p1%s\\007:smso=a::b:kf1@:bogus=1",
            "snap-over*:acsc=jxqyzz:colors=abc:am@:Rect::",
            "snap-over*:setrgbf=\\E[38;2;%p1%d;%p2%d;%p3%dm:setrgbb=\\E[48;2;%p1%d;%p2%d;%p3%dm",
            "snap-over*:Cmg=\\E[%i%p1%d;%p2%ds:Clmg=\\E[s:rmcup=bad\\",
            "[unterminated:colors=1",
            "snap-full:Ms=:Sync@",
            "snap-malformed:blink=\\E[5m:ich@",
        ];

        const FEATURES: [&str; 3] = [
            "snap-feat*:sync:usstyle:margins:rectfill:hyperlinks",
            "snap-feat*:title@:bogusfeature:mouse",
            "snap-feat-sixel:sixel:RGB",
        ];

        #[test]
        fn corpus_transcript_matches_the_c_shaped_term() {
            use std::fmt::Write as _;
            use std::{ascii, env, fs};

            use soma_client::client::Client;
            use soma_client::client_messages::ClientIdentify;
            use soma_config::options::value::array_key::ArrayKey;
            use soma_kernel::error::Message;
            use soma_kernel::model_key::ClientKey;
            use soma_runtime::runtime_startup;
            use soma_terminfo::tparm::{self, Param};
            use soma_tty::features::{
                TerminalFeatures, tty_feature_present, tty_get_features, tty_parse_features,
            };
            use soma_tty::keys::tty_keys::{ReplyAction, TtyKeys};
            use soma_tty::term::{self, TermCaps, TermDiscoveryInput};

            /// The FNV-1a hash of the transcript the C-shaped `tty_term` produced.
            const EXPECTED_TRANSCRIPT_HASH: u64 = 15_763_162_889_560_861_672;

            /// Set to a file path to keep the transcript for inspection.
            const TRANSCRIPT_ENV: &str = "SOMA_TTY_TERM_SNAPSHOT_TRANSCRIPT";

            const FEATURE_NAMES: [&str; 24] = [
                "256",
                "bpaste",
                "ccolour",
                "clipboard",
                "hyperlinks",
                "cstyle",
                "extkeys",
                "focus",
                "ignorefkeys",
                "margins",
                "mouse",
                "osc7",
                "overline",
                "progressbar",
                "rectfill",
                "RGB",
                "sixel",
                "strikethrough",
                "sync",
                "title",
                "usstyle",
                "utf8",
                "rgb",
                "nonsense",
            ];

            struct Case {
                name: &'static str,
                colorterm: Option<&'static str>,
                capabilities: Vec<Vec<u8>>,
            }

            fn case(name: &'static str, colorterm: Option<&'static str>, capabilities: &[&[u8]]) -> Case {
                Case {
                    name,
                    colorterm,
                    capabilities: capabilities
                        .iter()
                        .map(|value| value.to_vec())
                        .collect(),
                }
            }

            const XTERM_CAPABILITIES: &[&[u8]] = &[
                b"am=1",
                b"bce=1",
                b"colors=256",
                b"clear=\x1b[H\x1b[2J",
                b"cup=\x1b[%i%p1%d;%p2%dH",
                b"csr=\x1b[%i%p1%d;%p2%dr",
                b"acsc=``aaffggiijjkkllmmnnooppqqrrssttuuvvwwxxyyzz{{||}}~~",
                b"smacs=\x1b(0",
                b"rmacs=\x1b(B",
                b"setaf=\x1b[%?%p1%{8}%<%t3%p1%d%e%p1%{16}%<%t9%p1%{8}%-%d%e38;5;%p1%d%;m",
                b"setab=\x1b[%?%p1%{8}%<%t4%p1%d%e%p1%{16}%<%t10%p1%{8}%-%d%e48;5;%p1%d%;m",
                b"sgr0=\x1b(B\x1b[m",
                b"bold=\x1b[1m",
                b"smcup=\x1b[?1049h\x1b[22;0;0t",
                b"rmcup=\x1b[?1049l\x1b[23;0;0t",
                b"kmous=\x1b[M",
                b"el=\x1b[K",
                b"el1=\x1b[1K",
                b"ech=\x1b[%p1%dX",
                b"indn=\x1b[%p1%dS",
                b"cnorm=\x1b[?12l\x1b[?25h",
                b"civis=\x1b[?25l",
                b"smkx=\x1b[?1h\x1b=",
                b"rmkx=\x1b[?1l\x1b>",
                b"kcuu1=\x1bOA",
                b"kf1=\x1bOP",
                b"kf63=\x1b[1;4R",
                b"XT=1",
            ];

            fn corpus() -> Vec<Case> {
                // Longer than `show-messages -T` shows of a string.
                let long_value = [b"smso=\x01".as_slice(), &[b'x'; 300]].concat();
                let mut malformed = case(
                    "snap-malformed",
                    None,
                    &[
                        b"clear=\x1b[H\x1b[J",
                        b"cup=\x1b[%i%p1%d;%p2%dH",
                        b"colors=8",
                        b"colors=16",
                        b"=novalue",
                        b"U8=abc",
                        b"cols=-1",
                        b"it=99999999999",
                        b"am=0",
                        b"bce=yes",
                        b"unknowncap=1",
                        b"smcup=a$<5>b$<10/>c",
                        b"rmcup=x$<unterminated",
                        b"sgr0=$",
                        b"bold=\t\n\x01\x7f\xe9\\",
                        b"ich=\x1b[%p1%d@",
                        b"Ms=\x1b]52;%p1%s;%p2%s\x07",
                    ],
                );
                malformed
                    .capabilities
                    .push(long_value);
                vec![
                    case("xterm-256color", None, XTERM_CAPABILITIES),
                    case(
                        "screen",
                        None,
                        &[
                            b"am=1",
                            b"AX=1",
                            b"colors=8",
                            b"clear=\x1b[H\x1b[J",
                            b"cup=\x1b[%i%p1%d;%p2%dH",
                            b"acsc=++,,--..00``aaffgghhiijjkkllmmnnooppqqrrssttuuvvwwxxyyzz{{||}}~~",
                            b"smso=\x1b[3m",
                            b"setaf=\x1b[3%p1%dm",
                            b"setab=\x1b[4%p1%dm",
                        ],
                    ),
                    case("dumb", None, &[b"am=1", b"bel=\x07", b"cud1=\n"]),
                    case("snap-nocup", None, &[b"clear=\x0c"]),
                    case(
                        "snap-rgb",
                        Some("truecolor"),
                        &[b"clear=\x1b[H\x1b[2J", b"cup=\x1b[%i%p1%d;%p2%dH", b"colors=256", b"Tc=1"],
                    ),
                    case(
                        "snap-full",
                        Some("256color"),
                        &[
                            b"clear=\x1b[H\x1b[2J",
                            b"cup=\x1b[%i%p1%d;%p2%dH",
                            b"Sync=\x1b[?2026%?%p1%{1}%-%tl%eh%;",
                            b"Ms=\x1b]52;%p1%s;%p2%s\x07",
                            b"Smulx=\x1b[4::%p1%dm",
                            b"Setulc=\x1b[58::2::%p1%{65536}%/%d::%p1%{256}%/%{255}%&%d::%p1%{255}%&%d%;m",
                            b"Setulc1=\x1b[58::5::%p1%dm",
                            b"Cs=\x1b]12;%p1%s\x07",
                            b"Cr=\x1b]112\x07",
                            b"Ss=\x1b[%p1%d q",
                            b"Se=\x1b[2 q",
                            b"Cmg=\x1b[%i%p1%d;%p2%ds",
                            b"Clmg=\x1b[s",
                            b"Enmg=\x1b[?69h",
                            b"Dsmg=\x1b[?69l",
                            b"Rect=\x1b[%p1%d;%p2%d;%p3%d;%p4%d;%p5%d$x",
                            b"setrgbf=\x1b[38;2;%p1%d;%p2%d;%p3%dm",
                            b"setrgbb=\x1b[48;2;%p1%d;%p2%d;%p3%dm",
                            b"Hls=\x1b]8;%?%p1%l%tid=%p1%s%;;%p2%s\x1b\\",
                            b"Spb=\x1b]9;4;%p1%d;%p2%d\x1b\\",
                            b"Swd=\x1b]7;",
                            b"tsl=\x1b]0;",
                            b"fsl=\x07",
                            b"Sxl=1",
                            b"Bidi=\x1b[8l",
                            b"E3=\x1b[3J",
                            b"Smol=\x1b[53m",
                            b"smxx=\x1b[9m",
                            b"U8=0",
                            b"kmous=\x1b[<",
                            b"Enbp=\x1b[?2004h",
                            b"Dsbp=\x1b[?2004l",
                            b"Enfcs=\x1b[?1004h",
                            b"Dsfcs=\x1b[?1004l",
                            b"Eneks=\x1b[>4;2m",
                            b"Dseks=\x1b[>4m",
                            b"ech=\x1b[%p1%dX",
                            b"indn=\x1b[%p1%dS",
                        ],
                    ),
                    malformed,
                    case(
                        "snap-overrides",
                        None,
                        &[
                            b"clear=\x1b[H\x1b[2J",
                            b"cup=\x1b[%i%p1%d;%p2%dH",
                            b"Ms=\x1b]52;%p1%s;%p2%s\x07",
                            b"kf1=\x1bOP",
                            b"am=1",
                            b"rmcup=\x1b[?1049l",
                        ],
                    ),
                    case(
                        "snap-feat-sixel",
                        None,
                        &[b"clear=\x1b[H\x1b[2J", b"cup=\x1b[%i%p1%d;%p2%dH", b"colors=8"],
                    ),
                    case("rxvt-unicode-256color", None, XTERM_CAPABILITIES),
                ]
            }

            type Expansion = (&'static str, TtyCode, Vec<Param<'static>>);

            /// Parameterised string capabilities and the arguments they are expanded with.
            fn expansions() -> Vec<Expansion> {
                vec![
                    ("cup 3 4", TtyCode::TTYC_CUP, vec![Param::Number(3), Param::Number(4)]),
                    ("csr 0 23", TtyCode::TTYC_CSR, vec![Param::Number(0), Param::Number(23)]),
                    ("setaf 1", TtyCode::TTYC_SETAF, vec![Param::Number(1)]),
                    ("setaf 12", TtyCode::TTYC_SETAF, vec![Param::Number(12)]),
                    ("setaf 200", TtyCode::TTYC_SETAF, vec![Param::Number(200)]),
                    ("setab 3", TtyCode::TTYC_SETAB, vec![Param::Number(3)]),
                    (
                        "setrgbf 1 2 3",
                        TtyCode::TTYC_SETRGBF,
                        vec![Param::Number(1), Param::Number(2), Param::Number(3)],
                    ),
                    (
                        "setrgbb 255 0 128",
                        TtyCode::TTYC_SETRGBB,
                        vec![Param::Number(255), Param::Number(0), Param::Number(128)],
                    ),
                    ("Ms c YWJj", TtyCode::TTYC_MS, vec![Param::String(b"c"), Param::String(b"YWJj")]),
                    ("Cs red", TtyCode::TTYC_CS, vec![Param::String(b"red")]),
                    ("Smulx 3", TtyCode::TTYC_SMULX, vec![Param::Number(3)]),
                    ("Setulc 0x123456", TtyCode::TTYC_SETULC, vec![Param::Number(0x123456)]),
                    ("Setulc1 5", TtyCode::TTYC_SETULC1, vec![Param::Number(5)]),
                    ("Sync 1", TtyCode::TTYC_SYNC, vec![Param::Number(1)]),
                    ("Sync 2", TtyCode::TTYC_SYNC, vec![Param::Number(2)]),
                    ("Ss 4", TtyCode::TTYC_SS, vec![Param::Number(4)]),
                    ("Hls id1 url", TtyCode::TTYC_HLS, vec![Param::String(b"id1"), Param::String(b"https://x")]),
                    ("Spb 1 50", TtyCode::TTYC_SPB, vec![Param::Number(1), Param::Number(50)]),
                    ("Cmg 0 79", TtyCode::TTYC_CMG, vec![Param::Number(0), Param::Number(79)]),
                    ("ech 5", TtyCode::TTYC_ECH, vec![Param::Number(5)]),
                    ("indn 2", TtyCode::TTYC_INDN, vec![Param::Number(2)]),
                    ("tsl", TtyCode::TTYC_TSL, vec![]),
                    ("smcup", TtyCode::TTYC_SMCUP, vec![]),
                ]
            }

            fn escaped(bytes: &[u8]) -> String {
                bytes
                    .iter()
                    .flat_map(|byte| ascii::escape_default(*byte))
                    .map(char::from)
                    .collect()
            }

            fn term_name(term: &TermCaps) -> String {
                escaped(term.name())
            }

            fn term_flags(term: &TermCaps) -> u32 {
                term.flags()
                    .bits()
            }

            /// Registered terminal names, in the order `show-messages -T` lists them.
            fn registered_names(server: ServerBorrow<'_>, terms: &[Box<TermCaps>]) -> Vec<String> {
                let mut names = Vec::new();
                let tty = server
                    .clients()
                    .tty();
                for registered in tty.terms_newest_first() {
                    let term = terms
                        .iter()
                        .find(|term| term.term_id() == Some(registered))
                        .expect("registered terminal is owned by the corpus");
                    names.push(term_name(term));
                }
                names
            }

            struct Terminal<'a> {
                core: &'a S::ServerFixture,
                client: ClientKey,
            }

            impl<'a> Terminal<'a> {
                fn new(core: &'a S::ServerFixture) -> Self {
                    let key = core
                        .ui()
                        .client(b"snapshot");
                    Self {
                        core,
                        client: key,
                    }
                }

                fn update_client<R>(&self, update: impl FnOnce(&mut Client) -> R) -> R {
                    self.core
                        .borrow()
                        .clients()
                        .with_clients_mut(|clients| {
                            update(
                                clients
                                    .client_mut(self.client)
                                    .expect("TTY client is not registered"),
                            )
                        })
                }
            }

            fn render_term(out: &mut String, terminal: &mut Terminal<'_>, term: &TermCaps) {
                let (client_features, client_effective_features, client_flags) =
                    terminal.update_client(|client| {
                        (
                            client
                                .terminal_mut()
                                .term_features(),
                            client.effective_features(),
                            client.flags(),
                        )
                    });
                let _ = writeln!(
                    out,
                    "term {} flags=0x{:x} applied=0x{:x} features=0x{:x} effective=0x{:x} client_flags=0x{:x}",
                    term_name(term),
                    term_flags(term),
                    term.applied_features()
                        .bits(),
                    client_features.bits(),
                    client_effective_features.bits(),
                    client_flags.bits(),
                );
                for code in TtyCode::all() {
                    let _ = writeln!(out, "{}", escaped(&term.describe(code)));
                }
                let _ = write!(out, "acs:");
                for character in 0..=u8::MAX {
                    if let Some(drawn) = term.acs_mapping(character) {
                        let _ = write!(out, " {character:02x}={drawn:02x}");
                    }
                }
                let _ = writeln!(out);
                let tty = terminal
                    .core
                    .borrow()
                    .clients()
                    .tty();
                for (label, code, params) in expansions() {
                    if term.has(code) {
                        let bytes = if params.is_empty() {
                            term.string(code)
                                .to_vec()
                        } else {
                            tparm::expand(tty.tparm_variables(), term.string(code), &params).unwrap_or_default()
                        };
                        let _ = writeln!(out, "expand {label}: {}", escaped(&bytes));
                    }
                }
                let _ = write!(out, "has_name:");
                for name in ["clear", "Tc", "kf1", "Ms", "nonexistent", "KF1"] {
                    let _ = write!(out, " {}={}", name, i32::from(term.has_name(name.as_bytes())));
                }
                let _ = writeln!(out);
                let _ = write!(out, "present:");
                for name in FEATURE_NAMES {
                    let _ = write!(
                        out,
                        " {}={}",
                        name,
                        i32::from(tty_feature_present(term, client_flags, name.as_bytes()))
                    );
                }
                let _ = writeln!(out);
                let _ = writeln!(out, "client features: {}", escaped(&tty_get_features(client_features)));
            }

            /// Builds the case's terminal, renders it, then applies a later feature
            /// update the way `tty_update_features` does and renders it again.
            fn run(
                server: ServerBorrow<'_>,
                out: &mut String,
                case: &Case,
                terminal: &mut Terminal<'_>,
            ) -> Option<Box<TermCaps>> {
                let _ = writeln!(out, "== {} ==", case.name);
                let capabilities: Vec<BString> = case
                    .capabilities
                    .iter()
                    .map(|value| BString::from(value.as_slice()))
                    .collect();
                let mut term = match create_term(
                    server,
                    terminal.client,
                    case.name
                        .as_bytes(),
                    &capabilities,
                ) {
                    Ok(term) => term,
                    Err(cause) => {
                        let _ = writeln!(out, "cause: {}", escaped(&cause.message()));
                        return None;
                    }
                };
                render_term(out, terminal, &term);

                let features = terminal.update_client(|client| {
                    // A rejected drawing snapshot still commits configured feature additions and exclusions.
                    let discovery = term::tty_term_create(
                        server
                            .clients()
                            .tty(),
                        client.terminal_mut(),
                        TermDiscoveryInput {
                            client_name: b"feature-update",
                            name: b"feature-update",
                            capabilities: &[],
                            colorterm: None,
                            configured_features: vec![(
                                ArrayKey::Index(0),
                                BString::from(b"*:sync:title@:utf8"),
                            )],
                            overrides: Vec::new(),
                        },
                    );
                    assert!(
                        discovery
                            .term
                            .is_err()
                    );
                    client.effective_features()
                });
                let (changed, enable_utf8) = term.apply_features(features);
                if enable_utf8 {
                    terminal.update_client(|client| client.mark_utf8());
                }
                if changed {
                    let globals = server
                        .mux()
                        .globals();
                    let override_entries = globals
                        .global_options()
                        .borrow()
                        .array_items(b"terminal-overrides");
                    let tty = server
                        .clients()
                        .tty();
                    let overrides = term::entries_for_terminal(override_entries, term.name());
                    term.apply_overrides(tty.tparm_variables(), &overrides);
                }
                let _ = writeln!(out, "-- update changed={} --", i32::from(changed));
                render_term(out, terminal, &term);
                Some(term)
            }

            fn render_default_features(out: &mut String) {
                use crate::test_fixtures::client_tty;
                let names = [
                    "mintty",
                    "tmux",
                    "rxvt-unicode",
                    "iTerm2",
                    "foot",
                    "WezTerm",
                    "ghostty",
                    "Rio",
                    "XTerm",
                    "xterm",
                    "unknown",
                ];
                for name in names {
                    for version in [0, 5] {
                        let tty_fixture = client_tty::Fixture::new();
                        let fixture = tty_fixture.fixture();
                        let terminal = Terminal {
                            core: fixture,
                            client: tty_fixture.client_key(),
                        };
                        let server = fixture.borrow();
                        let keys = TtyKeys::new(
                            server
                                .mux()
                                .deadlines(),
                            server
                                .mux()
                                .widths(),
                            server
                                .formats()
                                .characters(),
                        );
                        let features = terminal.update_client(|client| {
                            // The fixed table has only version-zero entries; exercise their real DA reply route.
                            let reply = if name == "rxvt-unicode" {
                                b"\x1b[>85;0;0c".to_vec()
                            } else {
                                let text = match name {
                                    "XTerm" => format!("XTerm({version})"),
                                    "foot" => format!("foot({version})"),
                                    _ => format!("{name} {version}"),
                                };
                                format!("\x1bP>|{text}\x1b\\").into_bytes()
                            };
                            let tty = client.tty_mut();
                            tty.feed_input(&reply);
                            let prepared = keys
                                .prepare_key(tty, name.as_bytes(), true)
                                .unwrap();
                            let step = keys.take_key(tty, prepared, name.as_bytes());
                            let ReplyAction::Sequence {
                                kind,
                                flags,
                                bytes,
                            } = step.reply
                            else {
                                panic!("complete DA reply was not decoded");
                            };
                            let _ = TtyKeys::apply_sequence_reply(
                                client.terminal_mut(),
                                kind,
                                flags,
                                bytes,
                                name.as_bytes(),
                            );
                            client
                                .terminal_mut()
                                .term_features()
                        });
                        let _ = writeln!(
                            out,
                            "default {} {version}: 0x{:x} {}",
                            name,
                            features.bits(),
                            escaped(&tty_get_features(features)),
                        );
                    }
                }
            }

            fn render_parse_features(out: &mut String) {
                let inputs: [(&str, &str, i32, Option<i32>); 8] = [
                    ("RGB,256", ",", 0, None),
                    ("rgb,SYNC", ",", 0, Some(0)),
                    ("title,bogus,mouse", ",", 0, Some(0)),
                    ("mouse@,title", ",", 0x800, Some(0)),
                    (",,title,", ",", 0, None),
                    ("title", ",", 0, Some(1 << 20)),
                    ("sync:usstyle@:margins", ":", 1 << 21, Some(0)),
                    ("@", ",", 0, Some(0)),
                ];
                for (text, separator, enabled, disabled) in inputs {
                    let mut enabled = TerminalFeatures::from_bits_retain(enabled);
                    let mut disabled_value = TerminalFeatures::from_bits_retain(disabled.unwrap_or(0));
                    let disabled_reference = if disabled.is_some() {
                        Some(&mut disabled_value)
                    } else {
                        None
                    };
                    tty_parse_features(text.as_bytes(), separator.as_bytes(), &mut enabled, disabled_reference);
                    let _ = writeln!(
                        out,
                        "parse {:?} {:?}: enabled=0x{:x} disabled=0x{:x}",
                        text,
                        separator,
                        enabled.bits(),
                        disabled_value.bits()
                    );
                }
            }

            fn fnv1a(bytes: &[u8]) -> u64 {
                bytes
                    .iter()
                    .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                        // FNV-1a mix is modular by definition.
                        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
                    })
            }

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            install_options(fixture.borrow());

            let mut transcript = String::new();
            let cases = corpus();
            let mut terminals: Vec<Terminal<'_>> = Vec::new();
            let mut terms = Vec::new();
            for case in &cases {
                let mut terminal = Terminal::new(&fixture);
                if let Some(value) = case.colorterm {
                    let entry = [b"COLORTERM=".as_slice(), value.as_bytes(), b"\0"].concat();
                    let key = terminal.client;
                    ClientIdentify::new(
                        fixture
                            .borrow()
                            .clients(),
                        key,
                    )
                    .environ(&entry);
                }
                let term = run(fixture.borrow(), &mut transcript, case, &mut terminal);
                if let Some(term) = term {
                    terms.push(term);
                }
                terminals.push(terminal);
            }

            let _ = writeln!(transcript, "registered: {:?}", registered_names(fixture.borrow(), &terms));
            let middle = terms.remove(terms.len() / 2);
            let tty = fixture
                .borrow()
                .clients()
                .tty();
            middle.release(tty);
            let _ = writeln!(transcript, "after one free: {:?}", registered_names(fixture.borrow(), &terms));
            for term in terms.drain(..) {
                term.release(tty);
            }
            let _ = writeln!(transcript, "after all freed: {:?}", registered_names(fixture.borrow(), &terms));
            drop(terminals);

            render_default_features(&mut transcript);
            render_parse_features(&mut transcript);

            if let Some(path) = env::var_os(TRANSCRIPT_ENV) {
                fs::write(path, &transcript).expect("failed to write the transcript");
            }
            assert_eq!(
                fnv1a(transcript.as_bytes()),
                EXPECTED_TRANSCRIPT_HASH,
                "terminal description transcript changed; set {TRANSCRIPT_ENV} to inspect it",
            );
        }

        /// The options the terminal description reads, set for the corpus.
        fn install_options(server: ServerBorrow<'_>) {
            let globals = server
                .mux()
                .globals();
            let mut global_options = globals
                .global_options()
                .borrow_mut();
            for (name, values, first) in
                [("terminal-overrides", &OVERRIDES[..], 1), ("terminal-features", &FEATURES[..], 3)]
            {
                let definition = OptionDef::find(name.as_bytes()).expect("terminal option is in the schema");
                let entry = global_options.set_default(definition, None);
                for (index, value) in values
                    .iter()
                    .enumerate()
                {
                    let key = (first + index).to_string();
                    entry
                        .array_set(key.as_bytes(), value.as_bytes(), false)
                        .unwrap();
                }
            }
        }

        /// DIFF.md: a snapshot entry without `=` is ignored, where C read past the entry's terminator.
        /// (A client environment never holds a cleared `COLORTERM`: identify stores only `name=value`.)
        #[test]
        fn entries_without_equals_are_ignored() {
            let fixture = S::ServerFixture::new();
            install_options(fixture.borrow());

            let client = fixture
                .ui()
                .client(b"snapshot");
            let capabilities = [BString::from(b"colors"), BString::from(b"clear=x"), BString::from(b"cup=y")];
            let term = create_term(fixture.borrow(), client, b"no-equals", &capabilities)
                .expect("terminal description");
            assert!(!term.has(TtyCode::TTYC_COLORS));
            assert!(term.has(TtyCode::TTYC_CLEAR));
            term.release(
                fixture
                    .borrow()
                    .clients()
                    .tty(),
            );
        }
    }

    mod tty_deadlines {
        use soma_deadline::deadline_kind::DeadlineKind;
        use soma_deadline::deadline_state::DueDeadline;
        use soma_runtime::deadlines::DeadlineDispatchOrder;
        use soma_tty::client_tty::tty::TtyFlags;
        use tokio::time::Instant;

        use crate::client_terminal;
        use crate::test_fixtures::client_tty::Fixture;

        mod clipboard_timeout {
            use super::*;

            /// Given an outstanding clipboard and size query, when the clipboard deadline expires, then only it ends.
            #[test]
            fn expiration_keeps_other_queries_pending() {
                use soma_runtime::runtime_startup;
                // Given
                let runtime = runtime_startup::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = Fixture::new();
                fixture.with_registered_tty(|tty| {
                    tty.insert_flags(TtyFlags::OSC52_QUERY | TtyFlags::WINSIZE_QUERY)
                });
                let owner = fixture.owner();
                let mux = fixture
                    .fixture()
                    .borrow()
                    .mux();
                let revision = mux
                    .deadlines()
                    .arm(
                        owner,
                        DeadlineKind::TtyClipboard,
                        DeadlineDispatchOrder::new(99).unwrap(),
                        Instant::now(),
                    );
                let due = DueDeadline {
                    owner,
                    kind: DeadlineKind::TtyClipboard,
                    revision,
                };
                // When
                client_terminal::handle_deadline(
                    fixture
                        .fixture()
                        .borrow(),
                    fixture.client_key(),
                    due,
                );
                // Then
                let flags = fixture.with_registered_tty(|tty| tty.flags());
                assert!(!flags.contains(TtyFlags::OSC52_QUERY), "clipboard wait ended");
                assert!(flags.contains(TtyFlags::WINSIZE_QUERY), "size wait remains");
            }
        }
    }

    mod reset_state {
        #[test]
        fn base_sync_does_not_defer_copy_mode_cursor() {
            use soma_emulator::screen::screen::{Screen, ScreenMode};
            use soma_kernel::geometry::Point;
            use soma_runtime::runtime_startup;
            use soma_tty::client_tty::tty_command_context::TtyOutputCommand;
            use soma_ui::mode::copy::copy_mode_state::CopyModeState;
            use soma_ui::mode::copy::mode::WINDOW_COPY_MODE;
            use soma_ui::mode::descriptor::ModeInitArgs;
            use soma_ui::mode::state::mode_state_screen::ModeStateScreen;

            use crate::client_terminal::ResetState;
            use crate::pane_mode;
            use crate::test_fixtures::PaneFixture;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let pane = fixture.pane();
            server
                .mux()
                .with_registry_mut(|models| {
                    let window = models
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    models
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane));
                });
            let client = server
                .clients()
                .with_clients(|clients| clients.client_keys()[0]);
            fixture.parse(b"copy cursor");
            assert!(pane_mode::enter(
                server,
                pane,
                Some(pane),
                &WINDOW_COPY_MODE,
                |context, _| {
                    let mut screen = Screen::default();
                    screen.init(
                        server
                            .ui()
                            .screen_resources(),
                        20,
                        5,
                        0,
                    );
                    screen.set_cursor(Point {
                        x: 11,
                        y: 0,
                    });
                    let mut state = CopyModeState::default();
                    state.with_screen_slot(|slot| *slot = Some(Box::new(screen)));
                    context.install_state(state, false);
                    true
                },
                ModeInitArgs {
                    item: None,
                    target: None,
                    arguments: None
                },
                false
            ));
            server
                .mux()
                .screens()
                .with_pane_mut(pane, |screens| {
                    screens
                        .base_mut()
                        .insert_mode(ScreenMode::SYNC)
                });
            server
                .clients()
                .output()
                .send(client, TtyOutputCommand::Cursor(0, 4));
            let before = fixture
                .tty_bytes(0)
                .len();
            let reset = ResetState::capture(server, client).unwrap();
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
            reset.apply(server, client);
            let output = fixture.tty_bytes(0);
            assert!(
                output[before..]
                    .windows(expected.len())
                    .any(|bytes| bytes == expected.as_bytes()),
                "copy cursor not sent during base sync: {:?}",
                &output[before..]
            );
        }

        use super::super::{
            ClientView, Point, ResetScreen, Screen, ScreenMode, TtyFlags, TtyOutputCommand, reset_state,
        };
        use crate::test_fixtures as S;
        use crate::test_fixtures::client_tty::Fixture;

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
        fn suspended_client_keeps_its_terminal() {
            let fixture = Fixture::new();
            let server = fixture
                .fixture()
                .borrow();
            let key = fixture.client_key();
            let term = S::empty_term(
                server
                    .clients()
                    .tty(),
                b"test",
            );
            fixture.with_registered_tty(|tty| tty.install_term(term));
            server
                .clients()
                .output()
                .send(key, TtyOutputCommand::Mode(ScreenMode::CURSOR | ScreenMode::MOUSE_ALL, None));
            ClientView::new(server.clients(), key).update(|client| {
                client.suspend();
                client
                    .tty_mut()
                    .insert_flags(TtyFlags::BLOCK);
            });
            let before = fixture.with_registered_tty(|tty| (tty.flags(), tty.mode(), tty.output_len()));
            reset_state(server, key);
            let after = fixture.with_registered_tty(|tty| (tty.flags(), tty.mode(), tty.output_len()));
            assert_eq!(after, before, "suspended terminal was changed");
            assert_eq!(after.2, before.2, "suspended client received terminal output");
        }
    }

    use soma_config::options::option_def::OptionDef;
    use soma_runtime::io_resources::lifecycle::{QuiesceIntent, QuiesceOutcome};
    use soma_tty::client_tty::tty::Tty;
    use soma_tty::client_tty::tty_driver::TtyDriver;

    use super::*;
    use crate::test_fixtures::client_tty::{Fixture, tty_bytes};

    mod client_features {
        use soma_tty::features::tty_get_features;

        use super::*;

        fn apply_features(fixture: &S::ServerFixture, key: ClientKey, features: &[u8]) {
            let server = fixture.borrow();
            let entry = [b"features:".as_slice(), features].concat();
            let globals = server
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"terminal-features").unwrap(), None)
                .array_set(b"0", &entry, false)
                .unwrap();
            let term = create_term(
                server,
                key,
                b"features",
                &[BString::from("clear=clear"), BString::from("cup=cursor")],
            )
            .unwrap();
            term.release(
                server
                    .clients()
                    .tty(),
            );
        }

        /// Given an explicit exclusion, when later feature replies add it, then it remains disabled.
        #[test]
        fn exclusions_survive_later_feature_replies() {
            // Given
            let fixture = S::ServerFixture::new();
            let key = fixture
                .ui()
                .client(b"features\xff");
            let client = ClientView::new(
                fixture
                    .borrow()
                    .clients(),
                key,
            );
            apply_features(&fixture, key, b"256:clipboard@");
            // When
            apply_features(&fixture, key, b"clipboard:focus");
            // Then
            let names = client.read(|client| tty_get_features(client.effective_features()));
            assert_eq!(names.as_slice(), b"256,focus", "excluded clipboard was restored");
        }

        /// Given a feature reply with an unknown name, when parsed, then only preceding names are applied.
        #[test]
        fn unknown_feature_ends_the_reply() {
            // Given
            let fixture = S::ServerFixture::new();
            let key = fixture
                .ui()
                .client(b"features");
            let client = ClientView::new(
                fixture
                    .borrow()
                    .clients(),
                key,
            );
            // When
            apply_features(&fixture, key, b"256:unknown:focus");
            // Then
            let names = client.read(|client| tty_get_features(client.effective_features()));
            assert_eq!(names.as_slice(), b"256", "features after the unknown name were applied");
        }
    }

    /// Given the same terminal name, capabilities and configured `terminal-overrides`/`terminal-features`, the
    /// tty fixture's discovery and the server's `create_term` agree on every capability, the flags, the applied
    /// features and the ACS table, and fail with the same message; the fixture leaves out only the client records
    /// (name, environment, UTF-8 flag) that `create_term` reads around tty discovery.
    #[test]
    fn tty_fixture_term_matches_the_server_created_term() {
        use bstr::BString;
        use soma_kernel::error::Message;
        use soma_mux::mux_borrow::MuxBorrow;
        use soma_tty::client_terminal::ClientTerminal;
        use soma_tty::term::TtyCode;
        use soma_tty::tty_state::TtyState;

        fn configure(mux: MuxBorrow<'_>) {
            let globals = mux.globals();
            let mut options = globals
                .global_options()
                .borrow_mut();
            for (name, values) in [
                ("terminal-overrides", ["cmp-*:colors=88:Tc:Ms@", "cmp-acs:acsc=jxqyzz:smso=a::b:kf1@"]),
                ("terminal-features", ["cmp-*:sync:margins:title@", "cmp-acs:RGB:mouse"]),
            ] {
                let definition = OptionDef::find(name.as_bytes()).expect("terminal option is in the schema");
                let entry = options.set_default(definition, None);
                for (index, value) in values
                    .iter()
                    .enumerate()
                {
                    entry
                        .array_set(
                            index
                                .to_string()
                                .as_bytes(),
                            value.as_bytes(),
                            false,
                        )
                        .unwrap();
                }
            }
        }

        // Given
        let fixture = S::ServerFixture::new();
        configure(
            fixture
                .borrow()
                .mux(),
        );
        let client = fixture
            .ui()
            .client(b"tty-fixture");
        let tty_state = TtyState::new();
        let mut terminal = ClientTerminal::new();
        let cases: [(&[u8], &[&[u8]]); 4] = [
            (b"cmp-plain", &[b"clear=clear", b"cup=cursor"]),
            (b"cmp-acs", &[b"clear=clear", b"cup=cursor", b"acsc=``aaffgg", b"colors=256", b"Ms=%p1%s"]),
            (b"cmp-feat", &[b"clear=\x1b[H\x1b[2J", b"cup=\x1b[%i%p1%d;%p2%dH", b"XT=1", b"setaf=\x1b[3%p1%dm"]),
            (b"cmp-missing", &[b"cup=cursor"]),
        ];
        for (name, capabilities) in cases {
            let capabilities: Vec<BString> = capabilities
                .iter()
                .map(|value| BString::from(*value))
                .collect();

            // When
            let server = create_term(fixture.borrow(), client, name, &capabilities);
            let globals = fixture
                .borrow()
                .mux()
                .globals();
            let options = globals
                .global_options()
                .borrow();
            let tty = tty_term_create(
                &tty_state,
                &mut terminal,
                TermDiscoveryInput {
                    client_name: b"tty-fixture",
                    name,
                    capabilities: &capabilities,
                    colorterm: None,
                    configured_features: options.array_items(b"terminal-features"),
                    overrides: options.array_items(b"terminal-overrides"),
                },
            )
            .term;
            drop(options);

            // Then
            match (server, tty) {
                (Ok(server), Ok(tty)) => {
                    assert_eq!(tty.name(), server.name());
                    assert_eq!(tty.flags(), server.flags(), "flags of {name:?}");
                    assert_eq!(tty.applied_features(), server.applied_features(), "features of {name:?}");
                    for code in TtyCode::all() {
                        assert_eq!(tty.describe(code), server.describe(code), "{code:?} of {name:?}");
                    }
                    for character in 0..=u8::MAX {
                        assert_eq!(tty.acs_mapping(character), server.acs_mapping(character), "ACS {character}");
                    }
                    tty.release(&tty_state);
                    server.release(
                        fixture
                            .borrow()
                            .clients()
                            .tty(),
                    );
                }
                (Err(server), Err(tty)) => assert_eq!(tty.message(), server.message(), "failure of {name:?}"),
                (server, tty) => panic!("{name:?}: server {:?}, fixture {:?}", server.is_ok(), tty.is_ok()),
            }
        }
    }

    /// C tty.c:278-282 and tty-term.c:696,713 release failed discovery before closing the old terminal.
    #[test]
    fn failed_open_releases_new_and_old_registrations_before_close_completes() {
        use soma_client::client_view::ClientView;
        use soma_kernel::error::Message;
        use soma_runtime::runtime_startup;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = S::ServerFixture::new();
        S::install_non_command_defaults(
            fixture
                .borrow()
                .mux()
                .globals(),
        );
        let key = fixture
            .ui()
            .client(b"failed-open");
        let _io = S::ServerIoFixture::new();
        let term = create_term(
            fixture.borrow(),
            key,
            b"old",
            &[BString::from(b"clear=clear"), BString::from(b"cup=cursor")],
        )
        .unwrap();
        let id = term
            .term_id()
            .unwrap();
        let clients = fixture
            .borrow()
            .clients();
        let client = ClientView::new(clients, key);
        client.update(|client| {
            let tty = client.tty_mut();
            tty.install_term(term);
            tty.insert_flags(TtyFlags::OPENED);
            tty.feed_input(b"retained-input");
        });
        soma_client::client_messages::ClientIdentify::new(clients, key).term(b"failed");
        assert_eq!(
            clients
                .tty()
                .terms_newest_first(),
            [id]
        );

        let error = open_terminal(fixture.borrow(), key).unwrap_err();

        assert_eq!(error.message(), b"terminal does not support clear");
        assert!(
            clients
                .tty()
                .terms_newest_first()
                .is_empty()
        );
        client.update(|client| {
            let tty = client.tty_mut();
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
            assert_eq!(
                tty.key_decoder_parts()
                    .3
                    .as_slice(),
                b"retained-input"
            );
        });
    }

    /// Given a closed descriptor, when a resize arrives, then the registered terminal uses C's fallback size.
    #[test]
    fn resize_without_a_descriptor_uses_the_default_size() {
        use soma_client::client;
        // Given
        let fixture = Fixture::new();
        ClientView::new(
            fixture
                .fixture()
                .borrow()
                .clients(),
            fixture.client_key(),
        )
        .update(client::Client::forget_fd);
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
                .fixture()
                .borrow(),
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
        use soma_deadline::deadline_owner::DeadlineOwner;
        use soma_platform::pty;

        use super::*;

        const COLOUR_QUERIES: &[u8] = b"\x1B]10;?\x1B\\\x1B]11;?\x1B\\";

        /// A started VT100-like terminal with clipboard query support.
        fn terminal() -> Fixture {
            let fixture = Fixture::new();
            let capabilities = [b"clear=clear".as_slice(), b"cup=cursor", b"XT=1", b"Ms=clipboard:%p1%s:%p2%s"]
                .map(BString::from);
            let term = create_term(
                fixture
                    .fixture()
                    .borrow(),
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
                    .fixture()
                    .borrow()
                    .clients(),
                fixture.client_key(),
            )
            .read(|client| read(client.tty()))
        }

        /// Commits test input without retaining a client borrow across dispatch.
        fn update(fixture: &Fixture, update: impl FnOnce(&mut Tty)) {
            ClientView::new(
                fixture
                    .fixture()
                    .borrow()
                    .clients(),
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
            tty_bytes(
                fixture
                    .fixture()
                    .borrow()
                    .clients(),
                fixture.client_key(),
            )
        }

        fn prepare_start(fixture: &Fixture, save_termios: bool) {
            let globals = fixture
                .fixture()
                .borrow()
                .mux()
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
                    let (_master, slave) = pty::open_pty(None, None)
                        .expect("startup PTY")
                        .into_parts();
                    tty.initialize_from_fd(slave.as_fd())
                        .expect("saved startup settings");
                }
            });
        }

        #[test]
        fn completion_after_start_keeps_device_and_colour_query_order() {
            let fixture = terminal();
            send_requests(
                fixture
                    .fixture()
                    .borrow(),
                fixture.client_key(),
            );
            assert_eq!(
                output_bytes(&fixture),
                [b"\x1b[c\x1b[>c\x1b[>q\x1b[?2026$p".as_slice(), COLOUR_QUERIES].concat()
            );
        }

        #[test]
        fn suspend_resume_does_not_replay_startup_requests() {
            use soma_runtime::runtime_startup;
            let runtime = runtime_startup::build_current_thread().expect("resume runtime");
            let _entered = runtime.enter();
            let fixture = terminal();
            prepare_start(&fixture, true);
            send_requests(
                fixture
                    .fixture()
                    .borrow(),
                fixture.client_key(),
            );
            start(
                fixture
                    .fixture()
                    .borrow(),
                fixture.client_key(),
                &IoResources::default(),
            );
            output_bytes(&fixture);

            stop(
                fixture
                    .fixture()
                    .borrow(),
                fixture.client_key(),
            );
            update(&fixture, |tty| {
                TtyDriver::finish_stop(tty, &QuiesceOutcome::Suspended);
                tty.request_start();
            });
            start(
                fixture
                    .fixture()
                    .borrow(),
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
            use soma_runtime::runtime_startup;
            let runtime = runtime_startup::build_current_thread().expect("startup runtime");
            let _entered = runtime.enter();
            let fixture = terminal();
            prepare_start(&fixture, false);
            send_requests(
                fixture
                    .fixture()
                    .borrow(),
                fixture.client_key(),
            );
            start(
                fixture
                    .fixture()
                    .borrow(),
                fixture.client_key(),
                &IoResources::default(),
            );
            assert_eq!(read(&fixture, Tty::output_len), 0);
            prepare_start(&fixture, true);
            start(
                fixture
                    .fixture()
                    .borrow(),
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
            use soma_runtime::runtime_startup;
            let runtime = runtime_startup::build_current_thread().expect("close runtime");
            let _entered = runtime.enter();
            for release in [false, true] {
                let fixture = terminal();
                prepare_start(&fixture, true);
                send_requests(
                    fixture
                        .fixture()
                        .borrow(),
                    fixture.client_key(),
                );
                if release {
                    free(
                        fixture
                            .fixture()
                            .borrow(),
                        fixture.client_key(),
                    );
                } else {
                    close(
                        fixture
                            .fixture()
                            .borrow(),
                        fixture.client_key(),
                    );
                }
                send_requests(
                    fixture
                        .fixture()
                        .borrow(),
                    fixture.client_key(),
                );
                update(&fixture, |tty| TtyDriver::finish_stop(tty, &QuiesceOutcome::Suspended));
                prepare_start(&fixture, true);
                start(
                    fixture
                        .fixture()
                        .borrow(),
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

        /// Given a recent colour query, when repeated unforced and forced, then only the forced repeat emits bytes.
        #[test]
        fn force_bypasses_the_repeat_limit() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = terminal();
            let clients = fixture
                .fixture()
                .borrow()
                .clients();
            clients
                .output()
                .send(fixture.client_key(), TtyOutputCommand::SendRequests(request_time()));
            output_bytes(&fixture);
            // When
            repeat_requests(
                fixture
                    .fixture()
                    .borrow(),
                fixture.client_key(),
                false,
            );
            // Then
            assert_eq!(read(&fixture, Tty::output_len), 0, "unforced repeat");
            // When
            repeat_requests(
                fixture
                    .fixture()
                    .borrow(),
                fixture.client_key(),
                true,
            );
            // Then
            let bytes = output_bytes(&fixture);
            assert_eq!(bytes, COLOUR_QUERIES, "forced repeat");
            let mux = fixture
                .fixture()
                .borrow()
                .mux();
            assert!(
                mux.deadlines()
                    .is_armed(owner(&fixture), DeadlineKind::TtyStart),
                "start deadline"
            );
        }

        /// Given a started clipboard-capable terminal, when queried twice, then only one query and deadline exist.
        #[test]
        fn outstanding_clipboard_query_is_not_duplicated() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = terminal();
            // When
            clipboard_query(
                fixture
                    .fixture()
                    .borrow(),
                fixture.client_key(),
            );
            clipboard_query(
                fixture
                    .fixture()
                    .borrow(),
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
                .fixture()
                .borrow()
                .mux();
            assert!(
                mux.deadlines()
                    .is_armed(owner(&fixture), DeadlineKind::TtyClipboard),
                "clipboard deadline"
            );
        }
    }

    mod notifications {
        use std::fs::{File, OpenOptions};
        use std::io::{Read, Seek, SeekFrom};

        use soma_client::client_messages::ClientIdentify;
        use soma_control::control_clients::ControlClients;
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::model_key::{ClientKey, SessionKey};
        use soma_runtime::witness::descriptor::Descriptor;
        use soma_test_harness::child_run;

        use crate::test_fixtures as S;

        /// A client whose notifications stay observable in its ordinary reply queue.
        fn client(
            fixture: &S::ServerFixture,
            flags: ClientFlags,
            session: Option<SessionKey>,
        ) -> (ClientKey, File) {
            let key = fixture
                .ui()
                .client_with(b"client-\xff", flags, session);
            let root = child_run::new_run_root("clipboard-control");
            let output = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(root.join("stdout"))
                .unwrap();
            let identify = ClientIdentify::new(
                fixture
                    .borrow()
                    .clients(),
                key,
            );
            identify.stdin(Some(Descriptor::owned(
                File::open("/dev/null")
                    .unwrap()
                    .into(),
            )));
            identify.stdout(Some(Descriptor::owned(
                output
                    .try_clone()
                    .unwrap()
                    .into(),
            )));
            ControlClients::new(
                fixture
                    .borrow()
                    .control(),
            )
            .context(key)
            .start();
            (key, output)
        }

        /// A terminal reply with get-clipboard=both preserves capture, ordinary query storage and wire order.
        #[test]
        fn clipboard_reply_capture_preserves_buffers_control_order_and_pane_bytes() {
            use std::rc::Rc;

            use soma_runtime::flow::transport_progress::TransportProgress;
            use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
            use soma_runtime::runtime_startup;
            use soma_tty::client_tty::tty::TtyFlags;

            use crate::client_terminal;
            use crate::test_fixtures::PaneFixture;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let inputs = server.clients();
            let terminal = inputs.with_clients(|clients| clients.client_keys()[0]);
            let (_observer, mut output) = client(fixture.fixture(), ClientFlags::CONTROL, None);
            ControlClients::new(server.control()).build_events();
            let globals = server
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_number(b"buffer-limit", 1);
            globals
                .global_options()
                .borrow_mut()
                .set_number(b"get-clipboard", 3);
            globals
                .global_options()
                .borrow_mut()
                .set_number(b"set-clipboard", 2);
            S::refresh_settings(server);
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::fd(
                    File::open("/dev/null")
                        .unwrap()
                        .into(),
                ))
                .unwrap();
            let source = resources
                .source(resource)
                .unwrap();
            inputs.with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(terminal)
                    .unwrap()
                    .tty_mut();
                tty.insert_flags(TtyFlags::STARTED);
                tty.term_mut()
                    .apply(b"Ms=M%p1%s;%p2%s;", false);
                tty.native_mut()
                    .register(source, Rc::new(TransportProgress::default()));
            });
            server
                .buffer_use_case()
                .add(None, b"old".to_vec());

            // Replies queued behind the request must not overtake its captured binary clipboard.
            fixture.parse(b"\x1b[5n\x1b]52;c;?\x07\x1b[5n");
            client_terminal::clipboard_query(server, terminal);
            inputs.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(terminal)
                    .unwrap();
                assert_eq!(
                    client
                        .input_requests()
                        .len(),
                    1
                );
                let tty = client.tty_mut();
                assert!(
                    tty.flags()
                        .contains(TtyFlags::OSC52_QUERY)
                );
                tty.feed_input(b"\x1b]52;c;AP8=\x07");
            });
            assert!(S::terminal_input_next(server, terminal));

            assert_eq!(fixture.replies(), b"\x1b[0n\x1b]52;c;AP8=\x07\x1b[0n");
            let buffers = server
                .formats()
                .buffers()
                .buffers();
            assert_eq!(buffers.len(), 1);
            assert_eq!(buffers[0].name(), b"buffer2");
            assert_eq!(buffers[0].data(), b"\0\xff");
            ControlClients::new(server.control()).dispatch();
            output
                .seek(SeekFrom::Start(0))
                .unwrap();
            let mut bytes = Vec::new();
            output
                .read_to_end(&mut bytes)
                .unwrap();
            let lines = bytes
                .strip_suffix(b"\n")
                .unwrap();
            let replies: Vec<_> = lines
                .split(|byte| *byte == b'\n')
                .map(<[u8]>::to_vec)
                .collect();
            assert_eq!(
                replies,
                [
                    b"%paste-buffer-changed buffer0".to_vec(),
                    b"%paste-buffer-deleted buffer0".to_vec(),
                    b"%paste-buffer-changed buffer1".to_vec(),
                    b"%paste-buffer-deleted buffer1".to_vec(),
                    b"%paste-buffer-changed buffer2".to_vec(),
                ]
            );
            inputs.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(terminal)
                    .unwrap();
                assert!(
                    client
                        .input_requests()
                        .is_empty()
                );
                assert!(
                    !client
                        .tty()
                        .flags()
                        .contains(TtyFlags::OSC52_QUERY)
                );
                assert!(
                    client
                        .tty_mut()
                        .key_decoder_parts()
                        .3
                        .is_empty()
                );
            });
        }
    }
}
