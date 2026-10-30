use crate::client::{Client, ClientKeys, ClientView};
use crate::client::{
    DetachMode, ExitReply,
    file::{ClientFiles, FileScope},
};
use crate::config::options::OptionOwner;
use crate::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use crate::emulator::pane_screens::ScreenFlags;
use crate::emulator::screen::ScreenMode;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::model_key::{ClientKey, WindowKey};
use crate::mux::window::{PaneFlags, Windows};
use crate::platform::log::LogBytes;
use crate::server::{ServerActions, finish_client_loss, server_client_lost};
use crate::server::{ServerBorrow, ServerIo};
use crate::text::c_string_bytes;
use crate::tty::TtyDriveOutcome;
use crate::tty::{TtyFlags, TtyOutputCommand};
use crate::ui::mode::Modes;
use crate::ui::redraw::ScreenRedraw;
use soma_tmux_ipc::message;
use std::time::Duration;
use tokio::time::Instant;

/// Consumes the role redraw wakeup corresponding to `server_client_redraw_timer()`.
/// Only matching owner/kind is logged; the client loop performs actual redraws.
pub fn server_client_handle_redraw_due(due: DueDeadline) {
    if due.owner != DeadlineOwner::Role || due.kind != DeadlineKind::Redraw {
        return;
    }
    crate::log_debug!("redraw timer fired");
}

/// Redraw scheduling and output effects for one stable client identity.
struct ClientRedraw<'a> {
    server: ServerBorrow<'a>,
    key: ClientKey,
}

impl<'a> ClientRedraw<'a> {
    /// Binds redraw scheduling to live server inputs and a client identity without
    /// owning the client or holding storage during terminal output.
    fn new(server: ServerBorrow<'a>, key: ClientKey) -> Self {
        Self {
            server,
            key,
        }
    }

    /// Defers blocked redraws, draws dirty panes before the screen, then restores terminal state.
    /// Port of `server_client_check_redraw()`. Requires a current window;
    /// control/suspended clients are skipped. Pending or blocked output retains
    /// redraw flags behind one role timer; successful drawing restores saved
    /// BLOCK/FREEZE/NO_CURSOR flags before committing the output charge.
    /// # Panics
    /// The retained client must have a live current window and valid pane keys during the initial snapshot.
    fn check(&self) {
        let server = self.server;
        let clients = server.clients();
        let mux = server.mux();
        // Step 1: sample redraw eligibility and terminal state before emitting any output.
        let Some((window_key, mode, flags, pending_bytes, blocked, redraw_needed, damaged)) = clients
            .with_registry_and_clients(|models, clients| {
                let client = clients
                    .client(self.key)
                    .expect("redraw client disappeared");
                let flags = client.flags();
                if flags.intersects(ClientFlags::CONTROL | ClientFlags::SUSPENDED) {
                    return None;
                }
                let window = clients
                    .client_current_window(models, self.key)
                    .expect("client window disappeared");
                if flags.intersects(ClientFlags::ALL_REDRAW) {
                    Self::log_redraw(client, flags);
                }
                let redraw_needed = flags.intersects(ClientFlags::ALL_REDRAW | ClientFlags::REDRAW_SCROLLBARS)
                    || !window
                        .damage()
                        .is_empty()
                    || window
                        .pane_keys()
                        .any(|key| {
                            mux.screens()
                                .flags(key)
                                .intersects(ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR)
                        });
                Some((
                    window
                        .key()
                        .expect("client window missing key"),
                    client
                        .tty()
                        .mode(),
                    flags,
                    client
                        .tty()
                        .output_before_sync(),
                    client
                        .tty()
                        .flags()
                        .contains(TtyFlags::BLOCK),
                    redraw_needed,
                    !window
                        .damage()
                        .is_empty(),
                ))
            })
        else {
            return;
        };
        if !redraw_needed {
            clients.with_clients_mut(|clients| {
                clients
                    .client_mut(self.key)
                    .expect("redraw client disappeared")
                    .clear_status_force()
            });
            return;
        }
        // Step 2: preserve deferred damage before another client can clear window flags.
        if pending_bytes != 0 || blocked {
            self.defer(window_key, pending_bytes, damaged);
            return;
        }
        // Step 3: draw with the cursor hidden, then restore mode before committing the charge.
        let saved_flags = self.draw(window_key, flags, damaged);
        self.finish(mode, saved_flags);
    }

    /// Logs the same redraw flag suffixes as `server_client_check_redraw()` without changing state.
    fn log_redraw(client: &Client, flags: ClientFlags) {
        crate::log_debug!(
            "{}: redraw{}{}{}{}",
            LogBytes::new(client.name()),
            if flags.contains(ClientFlags::REDRAW_WINDOW) {
                " window"
            } else {
                ""
            },
            if flags.contains(ClientFlags::REDRAW_STATUS) {
                " status"
            } else {
                ""
            },
            if flags.contains(ClientFlags::REDRAW_BORDERS) {
                " borders"
            } else {
                ""
            },
            if flags.contains(ClientFlags::REDRAW_MENU) {
                " menu"
            } else {
                ""
            }
        );
    }

    /// Arms one role wakeup and copies shared damage into this client's pending flags.
    /// # Panics
    /// The sampled client/window and its panes must remain retained during this callback-free phase.
    fn defer(&self, window_key: WindowKey, pending_bytes: usize, damaged: bool) {
        let clients = self
            .server
            .clients();
        let mux = self
            .server
            .mux();
        let deadlines = mux.deadlines();
        clients.with_clients(|clients| {
            let client = clients
                .client(self.key)
                .expect("redraw client disappeared");
            if pending_bytes != 0 {
                crate::log_debug!("{}: redraw deferred ({pending_bytes} left)", LogBytes::new(client.name()));
            } else {
                crate::log_debug!("{}: redraw deferred (blocked)", LogBytes::new(client.name()));
            }
        });
        let armed = deadlines.is_armed(DeadlineOwner::Role, DeadlineKind::Redraw);
        if !armed {
            crate::log_debug!("redraw timer started");
            let order = deadlines.role_deadline_order(DeadlineKind::Redraw);
            deadlines.arm(
                DeadlineOwner::Role,
                DeadlineKind::Redraw,
                order,
                Instant::now() + Duration::from_millis(1),
            );
        }
        clients.with_registry_and_clients_mut(|models, clients| {
            let window = models
                .window(window_key)
                .expect("client window disappeared");
            if damaged {
                clients
                    .client_mut(self.key)
                    .expect("redraw client disappeared")
                    .request_redraw_of(ClientFlags::REDRAW_WINDOW);
                return;
            }
            let mut flags = ClientFlags::empty();
            for key in window.pane_keys() {
                let screen_flags = mux
                    .screens()
                    .flags(key);
                if screen_flags.contains(ScreenFlags::REDRAW) {
                    flags.insert(ClientFlags::REDRAW_WINDOW);
                    break;
                }
                if screen_flags.contains(ScreenFlags::REDRAWSCROLLBAR) {
                    flags.insert(ClientFlags::REDRAW_SCROLLBARS);
                }
            }
            clients
                .client_mut(self.key)
                .expect("redraw client disappeared")
                .request_redraw_of(flags);
        });
    }

    /// Draws panes, client chrome and damage while output is unfrozen and the cursor hidden.
    /// Returns the original TTY flags for immediate restoration by the caller.
    /// # Panics
    /// The redraw client and its attached session must remain retained across drawing.
    fn draw(&self, window_key: WindowKey, flags: ClientFlags, damaged: bool) -> TtyFlags {
        let server = self.server;
        let clients = server.clients();
        let saved_flags = clients.with_clients_mut(|clients| {
            let client = clients
                .client_mut(self.key)
                .expect("redraw client disappeared");
            crate::log_debug!("{}: redraw needed", LogBytes::new(client.name()));
            let saved = client
                .tty()
                .flags()
                & (TtyFlags::BLOCK | TtyFlags::FREEZE | TtyFlags::NO_CURSOR);
            let tty = client.tty_mut();
            tty.remove_flags(TtyFlags::BLOCK | TtyFlags::FREEZE);
            tty.insert_flags(TtyFlags::NO_CURSOR);
            saved
        });
        if !flags.contains(ClientFlags::REDRAW_WINDOW) {
            self.draw_dirty_panes(window_key);
        }
        let session = clients.with_clients(|clients| {
            let client = clients
                .client(self.key)
                .expect("redraw client disappeared");
            client
                .flags()
                .intersects(ClientFlags::ALL_REDRAW)
                .then(|| {
                    client
                        .session_key()
                        .expect("attached client has no session key")
                })
        });
        if let Some(session) = session {
            if clients
                .options()
                .at(OptionOwner::Session(session))
                .number(b"set-titles")
                != 0
            {
                crate::server::client_appearance::set_title(server, self.key);
                Client::set_path(clients, self.key);
            }
            crate::server::client_appearance::set_progress_bar(server, self.key);
            ScreenRedraw::new(server.ui()).screen(self.key);
        }
        if damaged {
            ScreenRedraw::new(server.ui()).damage(self.key);
        }
        saved_flags
    }

    /// Draws pane bodies before scrollbars, preserving pane snapshot order and per-pane rechecks.
    fn draw_dirty_panes(&self, window_key: WindowKey) {
        let server = self.server;
        let mux = server.mux();
        let clients = server.clients();
        let panes = mux
            .with_registry(|registry| registry.window_pane_keys(window_key))
            .unwrap_or_default();
        for pane_key in panes {
            let state = clients.with_registry_and_clients(|models, clients| {
                let pane = models.pane(pane_key)?;
                let client = clients.client(self.key)?;
                Some((
                    pane.id(),
                    mux.screens()
                        .flags(pane_key),
                    client
                        .flags()
                        .contains(ClientFlags::REDRAW_SCROLLBARS),
                ))
            });
            let Some((id, flags, scrollbars)) = state else { continue };
            if flags.contains(ScreenFlags::REDRAW) {
                crate::log_debug!("server_client_check_redraw: redraw pane %{}", id.get());
                ScreenRedraw::new(server.ui()).pane(self.key, pane_key);
            } else if flags.contains(ScreenFlags::REDRAWSCROLLBAR) || scrollbars {
                crate::log_debug!("server_client_check_redraw: redraw scrollbar %{}", id.get());
                ScreenRedraw::new(server.ui()).pane_scrollbar(self.key, pane_key);
            }
        }
    }

    /// Restores cursor visibility before mode output, then flags before clearing redraw state and logging bytes.
    /// # Panics
    /// The redraw client must remain retained through terminal dispatch.
    fn finish(&self, mode: ScreenMode, saved_flags: TtyFlags) {
        let clients = self
            .server
            .clients();
        clients.with_clients_mut(|clients| {
            let tty = clients
                .client_mut(self.key)
                .expect("redraw client disappeared")
                .tty_mut();
            tty.remove_flags(TtyFlags::NO_CURSOR);
            tty.insert_flags(saved_flags & TtyFlags::NO_CURSOR);
        });
        clients
            .output()
            .send(self.key, TtyOutputCommand::Mode(mode, None));
        clients.with_clients_mut(|clients| {
            let client = clients
                .client_mut(self.key)
                .expect("redraw client disappeared");
            let tty = client.tty_mut();
            tty.remove_flags(TtyFlags::BLOCK | TtyFlags::FREEZE | TtyFlags::NO_CURSOR);
            tty.insert_flags(saved_flags);
            let bytes = client.finish_redraw();
            crate::log_debug!("{}: redraw added {} bytes", LogBytes::new(client.name()), bytes);
        });
    }
}

/// Port of `server_client_loop()`: after the role's deadline turn, applies window
/// resize/style work, drives active client TTY/exit/redraw/reset, then
/// maintains pane resize/buffers and clears dirty flags before theme updates.
/// The I/O context and server inputs must belong to the same role; ordered key snapshots
/// allow callbacks to re-enter without holding model borrows across effects.
pub fn server_client_loop(server: ServerBorrow<'_>, io: &mut ServerIo<'_>) {
    // Step 1: resize windows before mode style callbacks and client drawing.
    for window_key in Windows::new(server.mux()).keys() {
        ServerActions::new(server).check_window_resize(window_key);
    }
    refresh_mode_styles(server);
    // Step 2: finish each client's terminal lifecycle before its exit/redraw/reset work.
    for key in ServerActions::new(server).active_clients() {
        maintain_client(server, io, key);
    }
    // Step 3: shared pane damage can clear only after every client has observed it.
    maintain_windows(server);
    // Step 4: theme reports follow resize, buffer drain and window naming.
    send_theme_updates(server);
}

/// Port of `server_client_loop()`'s style pass, retaining window/pane order and callback rechecks.
fn refresh_mode_styles(server: ServerBorrow<'_>) {
    let mux = server.mux();
    let windows = Windows::new(mux).keys();
    for key in windows {
        let panes = mux.with_registry(|registry| {
            let Some(window) = registry.window(key) else {
                return smallvec::SmallVec::<[_; 8]>::new();
            };
            window
                .pane_keys()
                .collect()
        });
        for key in panes {
            let mode_id = mux.with_registry(|registry| {
                registry.pane(key)?;
                if mux
                    .screens()
                    .flags(key)
                    .contains(ScreenFlags::STYLECHANGED)
                {
                    server
                        .ui()
                        .with_pane_ui(key, |ui| ui.current_mode_id())
                        .flatten()
                } else {
                    None
                }
            });
            if let Some(mode_id) = mode_id {
                Modes::new(server.ui()).with_mode(mode_id, |mode| mode.style_changed());
            }
        }
    }
}

/// Drives one active client's TTY before exit, drawing and reset; removed clients are skipped.
/// # Panics
/// A retained client's state and current window must remain valid during their respective operations.
fn maintain_client(server: ServerBorrow<'_>, io: &mut ServerIo<'_>, key: ClientKey) {
    let clients = server.clients();
    let Some(terminal) = clients.with_clients(|clients| {
        Some(
            clients
                .client(key)?
                .flags()
                .contains(ClientFlags::TERMINAL),
        )
    }) else {
        return;
    };
    let client = ClientView::new(clients, key);
    if terminal && !drive_client_terminal(server, io, &client, key) {
        return;
    }
    check_exit(server, key, false);
    let has_current = clients.with_registry_and_clients(|models, clients| {
        clients
            .client_session(models, key)
            .is_some_and(|session| {
                session
                    .current_key()
                    .and_then(|key| models.winlink(key))
                    .is_some()
            })
    });
    if has_current {
        check_modes(server, key);
        ClientRedraw::new(server, key).check();
        crate::server::client_terminal::reset_state(server, key);
        client.update(|client| {
            if client
                .flags()
                .contains(ClientFlags::TERMINAL)
                && !client
                    .flags()
                    .contains(ClientFlags::CONTROL)
            {
                client
                    .tty_mut()
                    .submit_output();
            }
        });
    }
}

/// Drives a terminal client's TTY for this turn and sends what it asks for: `MSG_LOCK` or `MSG_SUSPEND` once the
/// terminal is suspended, `MSG_EXITED` once it closed. Returns false when the closed client was dead and is now lost.
fn drive_client_terminal(
    server: ServerBorrow<'_>,
    io: &mut ServerIo<'_>,
    client: &ClientView<'_>,
    key: ClientKey,
) -> bool {
    match io.drive_tty(server, key) {
        TtyDriveOutcome::Suspended => {
            let lock = client.update(|client| {
                client.suspend();
                client
                    .tty_mut()
                    .native_mut()
                    .take_lock_command()
            });
            if let Some(command) = lock {
                let _ = client.send(
                    &message::Lock {
                        command: &command,
                    }
                    .encode(),
                );
            } else {
                let _ = client.send(&message::Suspend.encode());
            }
        }
        TtyDriveOutcome::Closed {
            notify_peer,
        } => {
            if notify_peer {
                let _ = client.send(&message::Exited.encode());
            }
            if client.read(|client| {
                client
                    .flags()
                    .contains(ClientFlags::DEAD)
            }) {
                finish_client_loss(server, key);
                return false;
            }
        }
        TtyDriveOutcome::None => {}
    }
    true
}

/// Port of `server_client_loop()`'s shared cleanup pass: resize/drain panes, clear damage, then name windows.
/// # Panics
/// Maintained windows/panes must stay retained until their dirty flags have been cleared.
fn maintain_windows(server: ServerBorrow<'_>) {
    let mux = server.mux();
    for window_key in Windows::new(mux).keys() {
        let Some((pixels, panes)) = mux.with_registry(|registry| {
            let window = registry.window(window_key)?;
            let pixels = window.pixels();
            let panes: smallvec::SmallVec<[_; 8]> = window
                .pane_keys()
                .collect();
            Some((pixels, panes))
        }) else {
            continue;
        };
        for pane_key in panes {
            let has_descriptor = mux
                .with_pane_process(pane_key, |record| {
                    record
                        .io()
                        .descriptor()
                        .is_some()
                })
                .unwrap_or(false);
            if has_descriptor {
                ServerActions::new(server).check_pane_resize(pane_key, pixels);
                ServerActions::new(server).check_pane_buffer(pane_key);
            }
            mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("maintained pane disappeared");
                mux.screens()
                    .remove_flags(pane_key, ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR);
                pane.remove_flags(PaneFlags::ACTIVITY);
            });
        }
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("maintained window disappeared")
                .clear_damage()
        });
        crate::server::window_name::check_name(server, window_key);
    }
}

/// Sends theme updates in public window/pane order, ignoring panes removed before their turn.
fn send_theme_updates(server: ServerBorrow<'_>) {
    let mux = server.mux();
    for window_key in Windows::new(mux).keys() {
        let panes = mux.with_registry(|registry| {
            let Some(window) = registry.window(window_key) else {
                return smallvec::SmallVec::<[_; 8]>::new();
            };
            window
                .pane_keys()
                .collect()
        });
        for pane_key in panes {
            let exists = mux.with_registry(|registry| {
                registry
                    .pane(pane_key)
                    .is_some()
            });
            if exists {
                crate::server::pane_presentation::PanePresentation::new(server).send_theme_update(pane_key);
            }
        }
    }
}

/// Port of `server_client_repeat_timer()`: an active repeat expiry selects the
/// session's default table, clears REPEAT and requests status redraw. Requires
/// the retained client; a no-longer-repeating client is unchanged.
fn server_client_repeat_deadline(server: ServerBorrow<'_>, key: ClientKey) {
    let input = server.clients();
    let clients = input.clients();
    let bindings = input.bindings();
    let repeating = {
        clients.assert_registry_unborrowed();
        let clients = clients
            .registry()
            .borrow();
        let client = clients
            .client(key)
            .expect("deadline client disappeared");
        client
            .flags()
            .contains(ClientFlags::REPEAT)
    };
    if !repeating {
        return;
    }
    let name = ClientView::new(input, key).default_key_table();
    let table = ClientKeys::activate_table(bindings, &name);
    let previous = {
        let mut clients = clients
            .registry()
            .borrow_mut();
        let client = clients
            .client_mut(key)
            .expect("deadline client disappeared");
        let previous = client.set_key_table(table);
        client.set_repeating(false);
        client.request_status_redraw();
        previous
    };
    if let Some(previous) = previous {
        previous.release();
    }
}

/// Port of `server_client_exit_timer()`: forces an overdue flush or tears down
/// a client already sent its exit message. Missing, dead and suspended clients
/// are ignored; teardown uses the normal terminal/control close barriers.
fn server_client_exit_deadline(server: ServerBorrow<'_>, key: ClientKey) {
    let clients = server
        .clients()
        .clients();
    let flags = {
        clients.assert_registry_unborrowed();
        let clients = clients
            .registry()
            .borrow();
        let Some(client) = clients.client(key) else {
            return;
        };
        let flags = client.flags();
        if flags.intersects(ClientFlags::DEAD | ClientFlags::SUSPENDED) {
            return;
        }
        if flags.contains(ClientFlags::EXITED) {
            crate::log_debug!(
                "server_client_exit_timer: {} took too long to exit",
                LogBytes::new(client.name())
            );
        } else if flags.contains(ClientFlags::EXIT) {
            crate::log_debug!(
                "server_client_exit_timer: {} took too long to flush",
                LogBytes::new(client.name())
            );
        }
        flags
    };
    if flags.contains(ClientFlags::EXITED) {
        server_client_lost(server, key);
    } else if flags.contains(ClientFlags::EXIT) {
        check_exit(server, key, true);
    }
}

/// Commits exit after control and file output drain, or discards pending output at the deadline.
/// Ports `server_client_check_exit()` with control coordination outside the client store.
pub(crate) fn check_exit(server: ServerBorrow<'_>, key: ClientKey, force: bool) {
    let clients = server.clients();
    // Step 1: reject missing, dead or already-exited clients before inspecting output.
    let flags = clients.with_clients(|clients| {
        clients
            .client(key)
            .map(Client::flags)
    });
    let Some(flags) = flags else { return };
    if flags.intersects(ClientFlags::DEAD | ClientFlags::EXITED) || !flags.contains(ClientFlags::EXIT) {
        return;
    }
    let client = ClientView::new(clients, key);
    let deadlines = clients
        .mux()
        .deadlines();
    // Step 2: release the control borrow before starting the client's exit timer.
    if flags.contains(ClientFlags::CONTROL) {
        let done = {
            let store = server.controls();
            let mut state = store
                .state_mut(key)
                .expect("control client missing state");
            if force {
                state.discard_all();
                true
            } else {
                state.discard();
                state.all_done()
            }
        };
        if !done {
            client.read(|client| client.start_exit_timer(deadlines));
            return;
        }
    }
    // Step 3: preserve the ordinary file-output drain gate; forced exit bypasses it.
    if !force {
        let files = ClientFiles::new(clients);
        for file in files.keys(FileScope::Client(key)) {
            if files.pending_bytes(file) != 0 {
                client.read(|client| client.start_exit_timer(deadlines));
                return;
            }
        }
    }
    // Step 4: commit and send the saved exit kind before arming the peer-exit deadline.
    client.update(Client::mark_exited);
    deadlines
        .records()
        .borrow_mut()
        .cancel(DeadlineOwner::Client(key), DeadlineKind::ClientExit);
    let outgoing = client.read(|client| {
        client.start_exit_timer(deadlines);
        match client.exit_reply() {
            ExitReply::Exit {
                status,
                message,
            } => message::Exit {
                status: *status,
                message: message
                    .as_ref()
                    .map(|message| message.as_slice()),
            }
            .encode(),
            ExitReply::Shutdown => message::Shutdown.encode(),
            ExitReply::Detach {
                mode,
                session,
            } => message::Detach {
                kill: *mode == DetachMode::KillParent,
                session: c_string_bytes(session),
            }
            .encode(),
        }
    });
    let _ = client.send(&outgoing);
}

/// Dispatches the retained client's repeat/exit deadline to its
/// lifecycle operation. Owner identity must match `key`; other kinds violate
/// the driver's deadline-routing contract.
pub fn server_client_handle_deadline(server: ServerBorrow<'_>, key: ClientKey, due: DueDeadline) {
    assert_eq!(due.owner, DeadlineOwner::Client(key), "client deadline owner changed");
    match due.kind {
        DeadlineKind::ClientKeyRepeat => {
            server_client_repeat_deadline(server, key);
        }
        DeadlineKind::ClientExit => server_client_exit_deadline(server, key),
        _ => panic!("unexpected client deadline kind: {:?}", due.kind),
    }
}

/// Refreshes current pane modes on status redraw after releasing the client/model lookup borrow.
/// Port of `server_client_check_modes()`; control, suspended and absent clients are skipped.
fn check_modes(server: ServerBorrow<'_>, key: ClientKey) {
    // Step 1: snapshot eligible panes without invoking mode callbacks.
    let panes = server
        .clients()
        .with_registry_and_clients(|models, clients| {
            let client = clients.client(key)?;
            let flags = client.flags();
            if flags.intersects(ClientFlags::CONTROL | ClientFlags::SUSPENDED)
                || !flags.contains(ClientFlags::REDRAW_STATUS)
            {
                return None;
            }
            let window = clients.client_current_window(models, key)?;
            models.window_pane_keys(
                window
                    .key()
                    .expect("client window missing key"),
            )
        });
    let Some(panes) = panes else { return };
    // Step 2: each update may re-enter model and presentation storage.
    for pane in panes {
        Modes::new(server.ui()).with_current(pane, |mode| mode.update());
    }
}

#[cfg(test)]
mod tests {
    mod exit_requests {
        use crate::client::{Client, ClientView, DetachMode};
        use crate::kernel::client_flags::ClientFlags;
        use crate::server::ServerActions;
        use crate::server::test_support as S;
        use crate::tty::TtyFlags;
        use bstr::BString;
        use soma_tmux_ipc::MessageType;
        use std::time::Duration;

        /// Reads one completely flushed peer frame without depending on UTF-8 or C-string decoding.
        fn read_exit_frame(peer: &mut std::os::unix::net::UnixStream) -> (u32, Vec<u8>) {
            use std::io::Read;

            let mut header = [0; soma_tmux_ipc::WIRE_HEADER_LEN];
            peer.read_exact(&mut header)
                .unwrap();
            let message_type = u32::from_ne_bytes(
                header[..4]
                    .try_into()
                    .unwrap(),
            );
            let length = u32::from_ne_bytes(
                header[4..8]
                    .try_into()
                    .unwrap(),
            ) as usize;
            assert!(length >= header.len());
            let mut payload = vec![0; length - header.len()];
            peer.read_exact(&mut payload)
                .unwrap();
            (message_type, payload)
        }

        /// The deferred lock command reaches the peer with exactly one NUL after terminal suspension.
        #[test]
        fn lock_frame_terminates_the_deferred_command_once() {
            use crate::platform::pty::open_pty;
            use crate::server::client_loop::server_client_loop;
            use std::os::unix::net::UnixStream;

            crate::runtime::test_support::run_local(|| async {
                let fixture = S::ServerFixture::new();
                crate::config::test_support::install_non_command_defaults(
                    fixture
                        .borrow()
                        .mux()
                        .globals(),
                );
                let session = S::session(fixture.borrow(), b"lock");
                fixture
                    .borrow()
                    .mux()
                    .with_registry_mut(|registry| {
                        let session = registry
                            .session_mut(session)
                            .unwrap();
                        session
                            .options_mut()
                            .set_string(b"lock-command", b"vlock", false);
                    });
                let mut io = S::ServerIoFixture::new();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let key = io.connect(&fixture, socket.into());
                let view = ClientView::new(
                    fixture
                        .borrow()
                        .clients(),
                    key,
                );
                view.update(Client::request_exit);
                let (_master, slave) = open_pty(None, None)
                    .unwrap()
                    .into_parts();
                io.identify_terminal(&fixture, key, slave);
                view.update(|client| {
                    client.apply_flags(ClientFlags::empty(), ClientFlags::EXIT);
                    client.commit_attachment(None, Some(session));
                    client
                        .tty_mut()
                        .insert_flags(TtyFlags::STARTED);
                });
                let peer_id = view
                    .read(Client::peer_id)
                    .unwrap();

                ServerActions::new(fixture.borrow()).lock_client(key);
                server_client_loop(fixture.borrow(), &mut io.io_context());

                assert!(view.read(|client| {
                    client
                        .flags()
                        .contains(ClientFlags::SUSPENDED)
                }));
                tokio::time::timeout(Duration::from_secs(2), io.flush_peer(peer_id))
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(read_exit_frame(&mut peer), (u32::from(MessageType::MSG_LOCK), b"vlock\0".to_vec()));
            })
            .unwrap();
        }

        /// Given an identified terminal, when suspended then closed, then both notifications are empty frames.
        #[test]
        fn terminal_suspend_and_close_send_empty_frames() {
            use crate::platform::pty::open_pty;
            use crate::server::client_loop::server_client_loop;
            use std::os::unix::net::UnixStream;

            crate::runtime::test_support::run_local(|| async {
                // Given
                let fixture = S::ServerFixture::new();
                crate::config::test_support::install_non_command_defaults(
                    fixture
                        .borrow()
                        .mux()
                        .globals(),
                );
                let session = S::session(fixture.borrow(), b"suspend");
                let mut io = S::ServerIoFixture::new();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let key = io.connect(&fixture, socket.into());
                let view = ClientView::new(
                    fixture
                        .borrow()
                        .clients(),
                    key,
                );
                view.update(Client::request_exit);
                let (_master, slave) = open_pty(None, None)
                    .unwrap()
                    .into_parts();
                io.identify_terminal(&fixture, key, slave);
                view.update(|client| {
                    client.apply_flags(ClientFlags::empty(), ClientFlags::EXIT);
                    client.commit_attachment(None, Some(session));
                    client
                        .tty_mut()
                        .insert_flags(TtyFlags::STARTED);
                });
                let peer_id = view
                    .read(Client::peer_id)
                    .unwrap();

                // When
                ServerActions::new(fixture.borrow()).suspend_client(key);
                server_client_loop(fixture.borrow(), &mut io.io_context());
                tokio::time::timeout(Duration::from_secs(2), io.flush_peer(peer_id))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                assert_eq!(read_exit_frame(&mut peer), (u32::from(MessageType::MSG_SUSPEND), Vec::new()));

                // When
                crate::server::client_terminal::close(fixture.borrow(), key);
                server_client_loop(fixture.borrow(), &mut io.io_context());
                tokio::time::timeout(Duration::from_secs(2), io.flush_peer(peer_id))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                assert_eq!(read_exit_frame(&mut peer), (u32::from(MessageType::MSG_EXITED), Vec::new()));
            })
            .unwrap();
        }

        /// Given a plain detach request, when output is drained, then the session name is sent without UTF-8 conversion.
        #[test]
        fn detach_frame_preserves_the_raw_session_name() {
            use std::os::unix::net::UnixStream;

            crate::runtime::test_support::run_local(|| async {
                // Given
                let fixture = S::ServerFixture::new();
                let mut io = S::ServerIoFixture::new();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let key = io.connect(&fixture, socket.into());
                let view = ClientView::new(
                    fixture
                        .borrow()
                        .clients(),
                    key,
                );
                let peer_id = view
                    .read(Client::peer_id)
                    .unwrap();
                view.update(|client| client.request_detach(DetachMode::Detach, BString::from(b"session-\xfe")));

                // When
                crate::server::client_loop::check_exit(fixture.borrow(), key, false);
                tokio::time::timeout(Duration::from_secs(2), io.flush_peer(peer_id))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                assert_eq!(
                    read_exit_frame(&mut peer),
                    (u32::from(MessageType::MSG_DETACH), b"session-\xfe\0".to_vec())
                );
            })
            .unwrap();
        }
    }

    mod client_redraw {
        use super::super::{ClientFlags, ClientKey, ClientRedraw, DeadlineKind, DeadlineOwner, TtyFlags};
        use crate::server::test_support as S;

        mod scheduling {
            use super::*;
            use crate::config::options::OptionStore;
            use crate::kernel::geometry::Size;

            /// An attached client with an empty window, using the existing registered-session fixture.
            fn attached_client(fixture: &S::ServerFixture) -> ClientKey {
                let session_key = S::session(fixture.borrow(), b"redraw");
                let mux = fixture
                    .borrow()
                    .mux();
                let orders = (
                    mux.deadlines()
                        .new_deadline_order(),
                    mux.deadlines()
                        .new_deadline_order(),
                    mux.deadlines()
                        .new_deadline_order(),
                );
                let window = crate::mux::test_support::window::create(
                    Size::default(),
                    Size::default(),
                    orders,
                    Box::new(OptionStore::new(Some(crate::config::options::OptionScope::WINDOW))),
                    Default::default(),
                );
                let window_key = mux.with_registry_mut(|registry| {
                    let window_key = crate::mux::test_support::window_registry_mut::create_window(
                        &mut registry.window_registry_mut(),
                        window,
                    );
                    let link_key = registry
                        .winlinks_mut()
                        .add_winlink(session_key, 0)
                        .expect("test link");
                    crate::mux::test_support::win_link::link_window(
                        registry
                            .winlink_mut(link_key)
                            .unwrap(),
                        window_key,
                    );
                    crate::mux::test_support::window::add_winlink_key(
                        registry
                            .window_mut(window_key)
                            .unwrap(),
                        link_key,
                    );
                    registry
                        .session_mut(session_key)
                        .unwrap()
                        .set_current_key(Some(link_key));
                    window_key
                });
                fixture
                    .borrow()
                    .ui()
                    .windows()
                    .register(window_key);
                fixture
                    .ui()
                    .client_with(b"redraw", ClientFlags::empty(), Some(session_key))
            }

            /// Given no dirty pane or redraw request, when checked, then only STATUS_FORCE is cleared.
            #[test]
            fn idle_redraw_clears_status_force_without_scheduling() {
                // Given
                let fixture = S::ServerFixture::new();
                let key = attached_client(&fixture);
                fixture
                    .borrow()
                    .clients()
                    .with_clients_mut(|clients| {
                        let client = clients
                            .client_mut(key)
                            .unwrap();
                        client.request_redraw_of(ClientFlags::STATUS_FORCE);
                    });

                // When
                ClientRedraw::new(fixture.borrow(), key).check();

                // Then
                assert_eq!(
                    fixture
                        .borrow()
                        .clients()
                        .with_clients(|clients| clients
                            .client(key)
                            .unwrap()
                            .flags()),
                    ClientFlags::empty()
                );
                assert!(
                    !fixture
                        .borrow()
                        .mux()
                        .deadlines()
                        .is_armed(DeadlineOwner::Role, DeadlineKind::Redraw)
                );
            }

            /// Given blocked output and requested redraw, when checked, then flags stay pending behind one timer.
            #[test]
            fn blocked_redraw_preserves_flags_and_arms_one_deadline() {
                // Given
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .unwrap();
                let _entered = runtime.enter();
                let fixture = S::ServerFixture::new();
                let key = attached_client(&fixture);
                let flags = ClientFlags::REDRAW_SCROLLBARS | ClientFlags::STATUS_FORCE;
                fixture
                    .borrow()
                    .clients()
                    .with_clients_mut(|clients| {
                        let client = clients
                            .client_mut(key)
                            .unwrap();
                        client.request_redraw_of(flags);
                        client
                            .tty_mut()
                            .insert_flags(TtyFlags::BLOCK);
                    });

                // When
                ClientRedraw::new(fixture.borrow(), key).check();
                ClientRedraw::new(fixture.borrow(), key).check();

                // Then
                assert_eq!(
                    fixture
                        .borrow()
                        .clients()
                        .with_clients(|clients| clients
                            .client(key)
                            .unwrap()
                            .flags()),
                    flags
                );
                assert!(
                    fixture
                        .borrow()
                        .mux()
                        .deadlines()
                        .is_armed(DeadlineOwner::Role, DeadlineKind::Redraw)
                );
            }
        }
    }

    use super::*;
    use crate::kernel::geometry::{Point, Size};
    use crate::kernel::model_key::PaneKey;
    use crate::kernel::pane_id::PaneId;
    use crate::server::test_support as S;
    use std::os::unix::net::UnixStream;

    mod window_order {
        use crate::mux::window::Windows;
        use crate::server::test_support as S;

        /// Given two registered windows, when taking the loop snapshot, then public ID order is preserved.
        #[test]
        fn snapshots_follow_public_window_order() {
            // Given
            let fixture = S::ServerFixture::new();
            let (first, _, _) = S::split_window(fixture.borrow(), 81, 24);
            let (second, _, _) = S::split_window(fixture.borrow(), 81, 24);

            // When
            let keys = Windows::new(
                fixture
                    .borrow()
                    .mux(),
            )
            .keys();

            // Then
            assert_eq!(keys.as_slice(), [first, second]);
            assert_eq!(
                keys,
                Windows::new(
                    fixture
                        .borrow()
                        .mux()
                )
                .keys()
            );
        }
    }

    mod mouse_pane_removal {
        use super::*;
        use crate::kernel::mouse::mouse_button::LEFT;
        use crate::tty::DragAction;

        /// Given clients dragging different panes, when one pane is removed, then only its routing is cleared.
        #[test]
        fn removal_forgets_only_the_matching_pane_and_keeps_the_drag() {
            // Given
            let fixture = S::ServerFixture::new();
            let removed = fixture
                .ui()
                .client(b"removed");
            let retained = fixture
                .ui()
                .client(b"retained");
            for (key, pane) in [(removed, 42), (retained, 43)] {
                ClientView::new(
                    fixture
                        .borrow()
                        .clients(),
                    key,
                )
                .update(|client| {
                    let tty = client.tty_mut();
                    tty.note_drag(
                        LEFT,
                        Point {
                            x: 3,
                            y: 4,
                        },
                    );
                    tty.set_last_mouse_pane(pane);
                    tty.set_drag_update(Some(DragAction::CopyUpdate));
                    tty.set_drag_release(Some(DragAction::CopyRelease));
                    tty.grab_slider(7);
                });
            }

            // When
            ServerActions::new(fixture.borrow()).remove_pane(PaneId::new(42));

            // Then
            for (key, matches) in [(removed, true), (retained, false)] {
                ClientView::new(
                    fixture
                        .borrow()
                        .clients(),
                    key,
                )
                .read(|client| {
                    let tty = client.tty();
                    assert_eq!(tty.last_mouse_pane(), if matches { None } else { Some(43) });
                    assert_eq!(tty.drag_update(), if matches { None } else { Some(DragAction::CopyUpdate) });
                    assert_eq!(tty.is_slider_scrolling(), !matches);
                    assert!(tty.is_dragging(), "pane removal ended the button drag");
                    assert_eq!(
                        tty.drag_release(),
                        Some(DragAction::CopyRelease),
                        "pane removal cleared the release handler"
                    );
                    assert_eq!(tty.slider_grab(), 7);
                });
            }
        }
    }

    mod buffer_consumers {
        use super::*;
        use crate::process::PaneProcessRecord;
        use crate::runtime::test_support::{pending_endpoint, run_local};

        /// A pane with six binary bytes, four consumed by the parser and two by an optional pipe.
        fn buffered_pane(server: ServerBorrow<'_>, with_pipe: bool) -> PaneKey {
            let mut record = PaneProcessRecord::default();
            let pane = record.io_mut();
            let (pty, _peer) = UnixStream::pair().unwrap();
            let mut endpoint = pending_endpoint(pty.into(), true, false);
            endpoint.restore_ingress(b"a\0\xffbcd".to_vec());
            endpoint.set_read_enabled(false);
            pane.install_endpoint(*endpoint);
            pane.set_base_offset(100);
            if with_pipe {
                pane.output_offset_mut()
                    .set_used(102);
                let (pipe, _peer) = UnixStream::pair().unwrap();
                pane.start_pipe(*pending_endpoint(pipe.into(), false, false));
            }
            pane.output_offset_mut()
                .set_used(104);
            server
                .mux()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let key = crate::mux::test_support::model_registry::insert_pane(
                        registry,
                        crate::mux::test_support::pane::empty(),
                    );
                    crate::mux::test_support::pane::bind(
                        registry
                            .pane_mut(key)
                            .unwrap(),
                        PaneId::new(0),
                        key,
                    );
                    processes
                        .register(key, record)
                        .unwrap();
                    key
                })
        }

        /// Given no attached clients, when maintaining output, then parser-consumed bytes drain exactly once.
        #[test]
        fn no_clients_drain_only_parser_consumed_bytes() {
            run_local(|| async {
                // Given
                let fixture = S::ServerFixture::new();
                let pane = buffered_pane(fixture.borrow(), false);

                // When
                ServerActions::new(fixture.borrow()).check_pane_buffer(pane);
                ServerActions::new(fixture.borrow()).check_pane_buffer(pane);

                // Then
                fixture
                    .borrow()
                    .mux()
                    .with_pane_process(pane, |record| {
                        let pane = record.io();
                        assert_eq!(pane.base_offset(), 104);
                        assert_eq!(pane.new_data(*pane.output_offset()), b"cd");
                        assert_eq!(pane.input_len(), 2);
                    });
            })
            .expect("test runtime");
        }

        /// Given a slower pipe consumer, when maintaining output, then its unread binary bytes remain buffered.
        #[test]
        fn pipe_cursor_limits_the_drain() {
            run_local(|| async {
                // Given
                let fixture = S::ServerFixture::new();
                let pane = buffered_pane(fixture.borrow(), true);

                // When
                ServerActions::new(fixture.borrow()).check_pane_buffer(pane);

                // Then
                fixture
                    .borrow()
                    .mux()
                    .with_pane_process(pane, |record| {
                        let pane = record.io();
                        assert_eq!(pane.base_offset(), 102);
                        assert_eq!(pane.new_data(*pane.pipe_offset()), b"\xffbcd");
                        assert_eq!(pane.input_len(), 4);
                    });
            })
            .expect("test runtime");
        }

        /// Given an unattached control client, when maintaining output, then it cannot retain pane bytes.
        #[test]
        fn unattached_control_client_does_not_retain_output() {
            run_local(|| async {
                // Given
                let fixture = S::ServerFixture::new();
                let _client = fixture
                    .ui()
                    .client_with(b"control", ClientFlags::CONTROL, None);
                let pane = buffered_pane(fixture.borrow(), false);

                // When
                ServerActions::new(fixture.borrow()).check_pane_buffer(pane);

                // Then
                fixture
                    .borrow()
                    .mux()
                    .with_pane_process(pane, |record| {
                        let pane = record.io();
                        assert_eq!(pane.base_offset(), 104);
                        assert_eq!(pane.input_len(), 2);
                    });
            })
            .expect("test runtime");
        }
    }

    mod resize_deadlines {
        use super::*;

        /// Given an empty resize queue, when checking it, then no resize deadline is armed.
        #[test]
        fn empty_queue_does_not_arm_a_timer() {
            // Given
            let fixture = S::ServerFixture::new();
            let (_, pane, _) = S::split_window(fixture.borrow(), 81, 24);
            fixture
                .borrow()
                .mux()
                .with_pane_process_mut(pane, |record| {
                    record
                        .io_mut()
                        .clear_pending_resizes()
                });

            // When
            ServerActions::new(fixture.borrow()).check_pane_resize(pane, Size::default());

            // Then
            assert!(
                !fixture
                    .borrow()
                    .mux()
                    .deadlines()
                    .is_armed(DeadlineOwner::Pane(pane), DeadlineKind::PaneResize)
            );
        }

        /// Given a resize returning to its original size, when a timer is armed, then the final resize waits.
        #[test]
        fn returning_to_the_start_waits_for_the_follow_up_timer() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let (window, pane, _) = S::split_window(fixture.borrow(), 81, 24);
            let mux = fixture
                .borrow()
                .mux();
            mux.with_registry_and_pane_process_mut(|registry, processes| {
                crate::mux::test_support::model_registry::pin_window(registry, window).unwrap();
                processes
                    .get_mut(pane)
                    .unwrap()
                    .io_mut()
                    .clear_pending_resizes();
            });
            let server = fixture.borrow();
            for width in [50, 40] {
                crate::server::layout_fix::resize_pane(
                    server,
                    pane,
                    Size {
                        width,
                        height: 24,
                    },
                );
            }

            // When
            for _ in 0..2 {
                ServerActions::new(server).check_pane_resize(pane, Size::default());
            }

            // Then
            assert!(
                mux.deadlines()
                    .is_armed(DeadlineOwner::Pane(pane), DeadlineKind::PaneResize)
            );
            mux.with_pane_process(pane, |record| {
                let pane = record.io();
                let pending: Vec<_> = pane
                    .pending_resizes()
                    .map(|resize| resize.size())
                    .collect();
                assert_eq!(pending, [(40, 24)]);
            });

            // When
            mux.deadlines()
                .disarm(DeadlineOwner::Pane(pane), DeadlineKind::PaneResize);
            ServerActions::new(server).check_pane_resize(pane, Size::default());

            // Then
            mux.with_pane_process(pane, |record| {
                assert!(
                    !record
                        .io()
                        .has_pending_resizes()
                )
            });
            assert!(
                mux.deadlines()
                    .is_armed(DeadlineOwner::Pane(pane), DeadlineKind::PaneResize)
            );
        }
    }
}
