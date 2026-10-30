use super::ServerBorrow;
use crate::client::DetachMode;
use crate::config::options::OptionOwner;
use crate::deadline::{DeadlineKind, DeadlineOwner};
use crate::emulator::screen::ScreenMode;
use crate::emulator::screen_write::ScreenWriter;
use crate::events::{Notification, NotificationData};
use crate::format::draw::draw_exit;
use crate::format::{FormatDrawInputs, format_tidy_jobs};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::colour::Colour;
use crate::kernel::error::{MuxError, Result};
use crate::kernel::geometry::Size;
use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::kernel::pane_id::PaneId;
use crate::mux::window::Windows;
use crate::mux::window::{PaneFlags, window_pane_request_server_destroy};
use crate::platform::get_timer;
use crate::platform::log::LogBytes;
use crate::platform::sig2name;
use crate::process::PaneIo;
use crate::server::client_terminal;
use crate::server::window_resizes::WindowResizes;
use crate::server::{ServerSessions, layout_fix, server_client_lost, session_links, set_client_session};
use bstr::BString;
use soma_tmux_ipc::message;
use std::time::Duration;
use tokio::time::Instant;

/// Server refresh, lock and session-teardown operations over role-owned state.
/// Borrows concrete state for snapshots and refreshes; rooted effects use keys across borrow boundaries.
/// Collects tmux's `server.c`, `server-fn.c` and client-maintenance operations without a separate lifecycle.
#[derive(Clone, Copy)]
pub struct ServerActions<'a> {
    server: ServerBorrow<'a>,
}

impl<'a> ServerActions<'a> {
    /// Lends server inputs without borrowing cells or retaining lifecycle owners.
    pub fn new(server: ServerBorrow<'a>) -> Self {
        Self {
            server,
        }
    }

    /// Schedules the next server-wide maintenance pass using its persistent deadline rank.
    pub fn arm_tidy(&self) {
        let mux = self
            .server
            .mux();
        let deadlines = mux.deadlines();
        let order = deadlines.role_deadline_order(DeadlineKind::ServerTidy);
        deadlines.arm(
            DeadlineOwner::Role,
            DeadlineKind::ServerTidy,
            order,
            Instant::now() + Duration::from_secs(3600),
        );
    }

    /// Tidies format jobs and rearms maintenance; unlike C, no allocator trim is needed.
    /// Port of `server_tidy_event()`; retiring jobs may queue closures before the next hourly deadline is armed.
    pub fn tidy(&self) {
        let started = get_timer();
        let server = self.server;
        let clients = server.clients();
        format_tidy_jobs(clients.clients(), server.formats());
        crate::log_debug!(
            "server_tidy_event: took {} milliseconds",
            // Wraps like C: a stepped-back clock subtracts modulo 2^64.
            get_timer().wrapping_sub(started),
        );
        self.arm_tidy();
    }

    /// Requests client shutdown before destroying sessions, preserving suspended-client teardown.
    /// Port of `server_send_exit()`; flushes wait channels first, disconnects suspended clients,
    /// clears attachments, then destroys the session snapshot. Notifications may re-enter the root.
    pub fn send_exit(&self) {
        let server = self.server;
        let clients = server.clients();
        let mux = server.mux();
        crate::server::wait_release::flush(server);
        for key in self.active_clients() {
            let suspended = clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .expect("active client disappeared");
                if client
                    .flags()
                    .contains(ClientFlags::SUSPENDED)
                {
                    true
                } else {
                    client.request_shutdown_exit();
                    false
                }
            });
            if suspended {
                server_client_lost(server, key);
            }
            clients.with_clients_mut(|clients| {
                clients
                    .client_mut(key)
                    .expect("exiting client disappeared")
                    .set_session(None)
            });
        }
        let sessions = mux.with_registry(|registry| ServerSessions::new(registry).keys());
        for key in sessions {
            session_links::destroy(server, key, true, "server_send_exit");
        }
    }

    /// Applies a pending resize only when an attached session currently displays the window.
    /// Port of `server_client_check_window_resize()`; missing windows or unapplied hidden resizes are ignored.
    pub(crate) fn check_window_resize(&self, window_key: WindowKey) {
        let server = self.server;
        let mux = server.mux();
        let resize = mux.with_registry(|registry| {
            let window = registry.window(window_key)?;
            let (size, pixels) = window.pending_resize()?;
            let is_shown = window
                .winlink_keys()
                .any(|key| {
                    let winlink = registry
                        .winlink(key)
                        .expect("reverse link disappeared");
                    let session = registry
                        .session(
                            winlink
                                .session_key()
                                .expect("link owner key"),
                        )
                        .expect("link owner disappeared");
                    session.attached() != 0 && session.current_key() == Some(key)
                });
            is_shown.then_some((window.id(), size, pixels))
        });
        let Some((id, size, pixels)) = resize else { return };
        crate::log_debug!("server_client_check_window_resize: resizing window @{}", id.get());
        WindowResizes::new(server).resize(window_key, size, Some(pixels.width), Some(pixels.height));
    }

    /// Drains one pane resize and sets the follow-up delay without re-entering the pane registry.
    /// Port of `server_client_check_pane_resize()`; the pane must be registered and have a deadline rank.
    /// No pending resize or an already-armed delay is a no-op; applying one sends the PTY resize ioctl.
    pub(crate) fn check_pane_resize(&self, key: PaneKey, pixels: Size) {
        let mux = self
            .server
            .mux();
        let deadlines = mux.deadlines();
        // The ioctl and deadline table do not re-enter the pane registry.
        mux.with_registry_and_pane_process_mut(|registry, processes| {
            let pane = registry
                .pane(key)
                .expect("maintained pane disappeared");
            let Some(record) = processes.get_mut(key) else {
                return;
            };
            let io = record.io_mut();
            let owner = DeadlineOwner::Pane(key);
            let deadlines = deadlines.records();
            if !io.has_pending_resizes()
                || deadlines
                    .borrow()
                    .is_armed(owner, DeadlineKind::PaneResize)
            {
                return;
            }
            crate::log_debug!(
                "server_client_check_pane_resize: %{} needs to be resized",
                pane.id()
                    .get()
            );
            for resize in io.pending_resizes() {
                let (old_width, old_height) = resize.old_size();
                let (width, height) = resize.size();
                crate::log_debug!("queued resize: {old_width}x{old_height} -> {width}x{height}");
            }
            let (resize, needs_follow_up) = io
                .take_pending_resize()
                .expect("pending resize disappeared");
            let (width, height) = resize.size();
            io.send_resize(
                pane.id()
                    .get(),
                Size {
                    width,
                    height,
                },
                pixels,
            );
            let delay = Duration::from_millis(if needs_follow_up { 10 } else { 250 });
            let order = io
                .resize_deadline_order()
                .expect("registered pane has no resize deadline order");
            mux.deadlines()
                .arm(owner, DeadlineKind::PaneResize, order, Instant::now() + delay);
        });
    }

    /// Drains bytes consumed by every parser, pipe and control cursor, then updates pane read flow.
    /// Port of `server_client_check_pane_buffer()`; the pane and its input offsets must remain consistent.
    /// Copies metadata before control queries, advances the shared base only past all consumers and
    /// disables reads only when attached control clients all block progress.
    ///
    /// # Panics
    /// Panics if the maintained pane/client disappears synchronously or its buffer cursors are inconsistent.
    pub(crate) fn check_pane_buffer(&self, key: PaneKey) {
        let server = self.server;
        let client_inputs = server.clients();
        let mux = server.mux();
        // Step 1: snapshot parser and pipe cursors before control queries can re-enter the registries.
        let (pane_id, base_offset, mut minimum, input_length, clients) = client_inputs
            .with_registry_and_clients(|models, clients| {
                let pane = models
                    .pane(key)
                    .expect("maintained pane disappeared");
                let (base, minimum, length) = mux
                    .with_pane_process(key, |record| {
                        let io = record.io();
                        let minimum = if io
                            .pipe_descriptor()
                            .is_some()
                        {
                            io.output_offset()
                                .used()
                                .min(
                                    io.pipe_offset()
                                        .used(),
                                )
                        } else {
                            io.output_offset()
                                .used()
                        };
                        (io.base_offset(), minimum, io.input_len())
                    })
                    .unwrap_or((0, 0, 0));
                (pane.id(), base, minimum, length, clients.client_keys())
            });

        // Step 2: include every attached control cursor before deciding what all consumers have released.
        let mut reads_blocked = true;
        let mut attached_clients = 0;
        for client_key in clients {
            let flags = client_inputs.with_clients(|clients| {
                let client = clients.active_client(client_key)?;
                client.session_key()?;
                Some(client.flags())
            });
            let Some(flags) = flags else { continue };
            attached_clients += 1;
            if !flags.contains(ClientFlags::CONTROL) {
                reads_blocked = false;
                continue;
            }
            let read_state = crate::control::ControlClients::new(server.control())
                .context(client_key)
                .pane_offset(pane_id);
            if !read_state.blocked {
                reads_blocked = false;
            }
            let Some(offset) = read_state.offset else { continue };
            let new_size = input_length - PaneIo::consumed_input(base_offset, offset, input_length);
            client_inputs.with_clients(|clients| {
                let client = clients
                    .client(client_key)
                    .expect("buffer client disappeared");
                crate::log_debug!(
                    "server_client_check_pane_buffer: {} has {} bytes used and {} left for %{}",
                    LogBytes::new(client.name()),
                    offset.used() - base_offset,
                    new_size,
                    pane_id.get(),
                );
            });
            minimum = minimum.min(offset.used());
        }
        if attached_clients == 0 {
            reads_blocked = false;
        }
        minimum -= base_offset;
        // Step 3: drain the shared prefix before publishing the next read gate and its maintenance observation.
        self.drain_pane_buffer(key, pane_id, minimum, attached_clients, reads_blocked);
    }

    /// Commits the consumed prefix and read gate from `server_client_check_pane_buffer()`.
    /// `minimum` is relative to the current base and must not exceed buffered input; missing process state is ignored.
    /// No callbacks may change consumer cursors between the snapshot and this commit.
    fn drain_pane_buffer(
        &self,
        key: PaneKey,
        pane_id: PaneId,
        minimum: usize,
        attached_clients: u32,
        reads_blocked: bool,
    ) {
        let mux = self
            .server
            .mux();
        mux.with_pane_process_mut(key, |record| {
            let pane = record.io_mut();
            if minimum != 0 {
                crate::log_debug!(
                    "server_client_check_pane_buffer: %{} has {} minimum (of {}) bytes used",
                    pane_id.get(),
                    minimum,
                    pane.input_len(),
                );
                pane.drain_input(minimum);
                pane.set_base_offset(pane.base_offset() + minimum);
            }
            crate::log_debug!(
                "server_client_check_pane_buffer: pane %{} is {}",
                pane_id.get(),
                if reads_blocked { "off" } else { "on" },
            );
            crate::resource_probe::observe_pane_maintenance(
                pane_id.get(),
                attached_clients,
                reads_blocked,
                || {
                    (
                        pane.input_len(),
                        pane.pipe_descriptor()
                            .is_some(),
                        pane.pipe_queue(),
                    )
                },
            );
            pane.set_read_enabled(!reads_blocked);
        });
    }

    /// Iterates an accept-order snapshot, rechecking activity after each caller's effects.
    pub fn active_clients(&self) -> impl Iterator<Item = ClientKey> + use<'a> {
        let clients = self
            .server
            .clients()
            .clients();
        clients.assert_registry_unborrowed();
        let keys = clients
            .registry()
            .borrow()
            .client_keys();
        keys.into_iter()
            .filter(move |key| {
                clients.assert_registry_unborrowed();
                let registry = clients
                    .registry()
                    .borrow();
                registry
                    .active_client(*key)
                    .is_some()
            })
    }

    /// Counts only live session attachments that are not marked unattached.
    pub fn attached_client_count(&self) -> usize {
        let mux = self
            .server
            .mux()
            .mux();
        let clients = self
            .server
            .clients()
            .clients();
        mux.assert_registry_unborrowed();
        clients.assert_registry_unborrowed();
        let models = mux
            .registry()
            .borrow();
        let clients = clients
            .registry()
            .borrow();
        let keys = clients.client_keys();
        keys.into_iter()
            .filter(|&key| {
                let client = clients
                    .client(key)
                    .expect("active client disappeared");
                // C server-client.c:64 (~c->flags & CLIENT_UNATTACHEDFLAGS) counts unless all bits are set.
                clients
                    .client_session(&models, key)
                    .is_some()
                    && !client
                        .flags()
                        .contains(ClientFlags::UNATTACHED)
            })
            .count()
    }

    /// Forgets a removed pane's mouse routing in every client without ending button drags.
    /// Port of `server_client_remove_pane()`; compares public pane IDs, not retained pane storage.
    pub fn remove_pane(&self, pane: PaneId) {
        let clients = self
            .server
            .clients();
        clients.with_clients_mut(|clients| {
            for key in clients.client_keys() {
                let client = clients
                    .client_mut(key)
                    .expect("active client disappeared");
                client
                    .tty_mut()
                    .forget_mouse_pane(pane.get());
            }
        });
    }

    /// Removes a pane, or its entire window when it is the last pane, outside registry borrows.
    /// Port of `server_kill_pane()`; the pane must be registered with its window.
    /// Preserves zoom around layout removal, forgets mouse routing and requests redraw or global size recalculation.
    pub fn kill_pane(&self, key: PaneKey) {
        let server = self.server;
        let mux = server.mux();
        let (window_key, pane_id, float_over_zoom, pane_count) = mux.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("killed pane disappeared");
            let window_key = pane
                .window_key()
                .expect("killed pane has no window");
            let window = registry
                .window(window_key)
                .expect("killed pane window disappeared");
            (
                window_key,
                pane.id(),
                pane.flags()
                    .contains(PaneFlags::FLOATOVERZOOM),
                window.count_panes(registry, true),
            )
        });
        if pane_count == 1 {
            self.kill_window(window_key, true);
            WindowResizes::new(server).recalculate_all(false);
            return;
        }
        crate::server::window_zoom::push_zoom(server, window_key, false, float_over_zoom);
        self.remove_pane(pane_id);
        layout_fix::close_pane(server, key);
        crate::server::pane_selection::remove_pane(server, window_key, key);
        crate::server::window_zoom::pop_zoom(server, window_key);
        self.redraw_window(window_key);
    }

    /// Pins the window while unlinking all its session references, retaining group and renumber rules.
    /// Port of `server_kill_window()`; the window must be registered before its temporary retention is acquired.
    /// Unlink and teardown notifications may re-enter; releases the pin only after recalculating sizes.
    pub fn kill_window(&self, window: WindowKey, renumber: bool) {
        let server = self.server;
        let mux = server.mux();
        Windows::new(mux).retain_window(window, b"server_kill_window");
        let sessions = mux.with_registry(|registry| ServerSessions::new(registry).keys());
        for session in sessions {
            if !mux.with_registry(|registry| {
                registry
                    .session_records()
                    .has_window(session, window)
            }) {
                continue;
            }
            self.unzoom_window(window);
            loop {
                let link = mux.with_registry(|registry| {
                    let session = registry.session(session)?;
                    registry
                        .winlinks()
                        .winlink_by_window(session.windows(), window)
                });
                let Some(link) = link else { break };
                if session_links::detach(server, session, link) {
                    self.destroy_session_group(session);
                    break;
                }
                self.refresh_session_group(session, ClientFlags::ALL_REDRAW);
            }
            if renumber {
                self.renumber_session(session);
            }
        }
        WindowResizes::new(server).recalculate_all(false);
        crate::server::window_lifecycle::release_window(server, window, b"server_kill_window");
    }

    /// Requests the close barrier before applying remain-on-exit or removing pane storage.
    /// Starts `server_destroy_pane()`'s teardown; endpoint release completes before the after-close policy runs.
    pub fn destroy_pane(&self, pane: PaneKey, notify: bool) {
        window_pane_request_server_destroy(
            self.server
                .mux(),
            pane,
            notify,
        );
    }

    /// Applies the exit notification and screen rules after this pane's endpoints have closed.
    /// Completes the port of `server_destroy_pane()` for a still-registered pane with a recorded child status.
    /// A pending status or already-drawn retained pane is a no-op. Optional exit notification precedes
    /// remain-on-exit rendering or layout removal; an empty window is then destroyed.
    ///
    /// # Panics
    /// Panics if the closed pane, its window or required process record disappears during synchronous teardown.
    pub fn destroy_pane_after_close(&self, key: PaneKey, notify: bool) {
        let server = self.server;
        let mux = server.mux();
        let formats = server.formats();
        // Step 1: read the recorded exit state only after descriptor closure, then decide retention once.
        let (window_key, width, height, status, flags) =
            mux.with_registry_and_pane_process(|registry, processes| {
                let pane = registry
                    .pane(key)
                    .expect("closed pane disappeared");
                let screens = mux
                    .screens()
                    .borrow();
                let grid = screens
                    .get(key)
                    .expect("closed pane screens disappeared")
                    .base()
                    .grid();
                (
                    pane.window_key()
                        .expect("closed pane has no window"),
                    grid.width(),
                    grid.height(),
                    processes
                        .get(key)
                        .map(|record| {
                            record
                                .process()
                                .exit_status()
                        })
                        .unwrap_or(0),
                    pane.flags(),
                )
            });
        if !flags.contains(PaneFlags::STATUSREADY) {
            return;
        }
        let owner = OptionOwner::Pane(key);
        let remain = match formats
            .options(owner)
            .number(b"remain-on-exit")
        {
            1 | 3 => true,
            2 | 4 => !(status & 0x7f == 0 && (status & 0xff00) >> 8 == 0),
            _ => false,
        };
        if remain && flags.contains(PaneFlags::STATUSDRAWN) {
            return;
        }
        // Step 2: mark retained panes dead before synchronous exit notifications can observe them.
        if remain {
            let dead_time = jiff::Timestamp::now().as_second();
            mux.with_registry_and_pane_process_mut(|registry, processes| {
                let pane = registry
                    .pane_mut(key)
                    .expect("closed pane disappeared");
                let process = processes
                    .get_mut(key)
                    .expect("closed pane process disappeared")
                    .process_mut();
                pane.mark_dead(process, dead_time);
            });
        }
        if notify {
            self.notify_pane_exit(key, status, remain);
        }
        // Step 3: render retention or remove the pane only after its exit notification has been delivered.
        if remain {
            self.draw_retained_pane(key, owner, width, height);
            return;
        }
        self.remove_exited_pane(key, window_key);
    }

    /// Publishes the recorded exit after retained panes are marked dead, before rendering or removal.
    fn notify_pane_exit(&self, key: PaneKey, status: i32, remain: bool) {
        let server = self.server;
        let mut payload = NotificationData::for_pane_key(server.mux(), key);
        // C WIFSIGNALED tests the signed low byte, excluding stopped children.
        if status & 0x7f == 0 {
            payload.set_int(b"exit_status", (status & 0xff00) >> 8);
        } else if ((status & 0x7f) + 1) as i8 as i32 >> 1 > 0 {
            payload.set(b"exit_signal", sig2name(status & 0x7f));
        }
        payload.set_int(b"exit_success", i32::from(status == 0));
        let notification = if remain {
            Notification::PaneDied(payload)
        } else {
            Notification::PaneExited(payload)
        };
        crate::server::event_dispatch::fire(server, notification);
    }

    /// Draws the retained-pane branch of `server_destroy_pane()` after its death notification.
    /// Keeps expanded bytes alive through writer completion, then hides the cursor and requests redraw.
    ///
    /// # Panics
    /// Panics if the pane is no longer registered or its screen has zero height.
    fn draw_retained_pane(&self, key: PaneKey, owner: OptionOwner, width: u32, height: u32) {
        let server = self.server;
        let mux = server.mux();
        let formats = server.formats();
        let format = formats
            .options(owner)
            .string(b"remain-on-exit-format");
        if !format.is_empty() {
            server
                .ui()
                .with_pane_writer(key, |borrow| {
                    let mut writer = ScreenWriter::start_moved(borrow, key);
                    let last_row = height - 1;
                    writer.scroll_region(0, last_row);
                    writer.cursor_move(Some(0), Some(last_row), false);
                    writer.linefeed(true, Colour::Default);
                    // Keep the rendered bytes alive through finish, as in the original inline drawing.
                    let _expanded = {
                        let inputs = FormatDrawInputs {
                            style_links: formats.style_links(),
                            screen_resources: server
                                .ui()
                                .screen_resources(),
                        };
                        draw_exit(formats, &inputs, key, &mut writer, &format, width)
                    };
                    writer.finish();
                });
        }
        mux.with_registry_and_screens_mut(|registry, screens| {
            registry
                .pane(key)
                .expect("remaining pane disappeared");
            screens
                .get_mut(key)
                .expect("remaining pane screens disappeared")
                .base_mut()
                .remove_mode(ScreenMode::CURSOR);
            screens
                .get_mut(key)
                .expect("remaining pane screens disappeared")
                .insert_flags(crate::emulator::pane_screens::ScreenFlags::REDRAW);
        });
    }

    /// Removes the exited pane from layout, mouse routing and its window after the exit notification.
    /// Port of `server_destroy_pane()`'s non-retained branch; zoom is restored only when the window survives.
    ///
    /// # Panics
    /// Panics if the pane or its owning window is no longer registered.
    fn remove_exited_pane(&self, key: PaneKey, window_key: WindowKey) {
        let server = self.server;
        let mux = server.mux();
        let (pane_id, float_over_zoom) = mux.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("exited pane disappeared");
            (
                pane.id(),
                pane.flags()
                    .contains(PaneFlags::FLOATOVERZOOM),
            )
        });
        crate::server::window_zoom::push_zoom(server, window_key, false, float_over_zoom);
        self.remove_pane(pane_id);
        layout_fix::close_pane(server, key);
        crate::server::pane_selection::remove_pane(server, window_key, key);
        let is_empty = mux.with_registry(|registry| {
            registry
                .window(window_key)
                .expect("exited pane window disappeared")
                .pane_keys()
                .next()
                .is_none()
        });
        if is_empty {
            self.kill_window(window_key, true);
        } else {
            crate::server::window_zoom::pop_zoom(server, window_key);
            self.redraw_window(window_key);
        }
    }

    /// Redraws only when unzoom actually restored the layout.
    /// Port of `server_unzoom_window()`; layout notifications occur through the window service.
    pub fn unzoom_window(&self, key: WindowKey) {
        if crate::server::window_zoom::unzoom(self.server, key, true) {
            self.redraw_window(key);
        }
    }

    /// Requests a full redraw for clients attached to this session.
    /// Port of `server_redraw_session()`.
    pub fn redraw_session(&self, session: SessionKey) {
        self.refresh_session(session, ClientFlags::ALL_REDRAW);
    }

    /// Requests a full redraw for clients attached to any member of this group.
    /// Port of `server_redraw_session_group()`.
    pub fn redraw_session_group(&self, session: SessionKey) {
        self.refresh_session_group(session, ClientFlags::ALL_REDRAW);
    }

    /// Requests status refresh without redrawing pane contents.
    /// Port of `server_status_session()`.
    pub fn status_session(&self, session: SessionKey) {
        self.refresh_session(session, ClientFlags::REDRAW_STATUS);
    }

    /// Requests status refresh for every member of this group.
    /// Port of `server_status_session_group()`.
    pub fn status_session_group(&self, session: SessionKey) {
        self.refresh_session_group(session, ClientFlags::REDRAW_STATUS);
    }

    /// Requests a full redraw only where the window is currently displayed.
    /// Port of `server_redraw_window()`.
    pub fn redraw_window(&self, window: WindowKey) {
        self.refresh_window(window, ClientFlags::ALL_REDRAW);
    }

    /// Requests menu refresh only where the window is currently displayed.
    /// Port of `server_redraw_window_menu()`.
    pub fn redraw_window_menu(&self, window: WindowKey) {
        self.refresh_window(window, ClientFlags::REDRAW_MENU);
    }

    /// Requests border refresh only where the window is currently displayed.
    /// Port of `server_redraw_window_borders()`.
    pub fn redraw_window_borders(&self, window: WindowKey) {
        self.refresh_window(window, ClientFlags::REDRAW_BORDERS);
    }

    /// Applies redraw flags to an owned client-key snapshot, skipping clients no longer active.
    /// Ends selection borrows before mutation and updates each client under a separate short borrow.
    fn refresh_clients(&self, clients: Vec<ClientKey>, flags: ClientFlags) {
        let inputs = self
            .server
            .clients()
            .clients();
        // The selection borrow ends before applying each update, so future redraw callbacks may re-enter.
        for key in clients {
            let mut clients = inputs
                .registry()
                .borrow_mut();
            if clients
                .active_client(key)
                .is_some()
            {
                clients
                    .client_mut(key)
                    .expect("active client disappeared")
                    .request_redraw_of(flags);
            }
        }
    }

    /// Marks the active clients of one session for refresh.
    pub fn refresh_session(&self, session: SessionKey, flags: ClientFlags) {
        let mux = self
            .server
            .mux()
            .mux();
        let clients = self
            .server
            .clients()
            .clients();
        let clients = {
            mux.assert_registry_unborrowed();
            clients.assert_registry_unborrowed();
            let models = mux
                .registry()
                .borrow();
            let clients = clients
                .registry()
                .borrow();
            ServerSessions::new(&models).clients(&clients, session)
        };
        self.refresh_clients(clients, flags);
    }

    /// Marks clients of every group member for refresh.
    pub(crate) fn refresh_session_group(&self, session: SessionKey, flags: ClientFlags) {
        let mux = self
            .server
            .mux()
            .mux();
        let clients = self
            .server
            .clients()
            .clients();
        let clients = {
            mux.assert_registry_unborrowed();
            clients.assert_registry_unborrowed();
            let models = mux
                .registry()
                .borrow();
            let clients = clients
                .registry()
                .borrow();
            let sessions = ServerSessions::new(&models);
            let mut keys = Vec::new();
            for member in sessions.group_keys(session) {
                keys.extend(sessions.clients(&clients, member));
            }
            keys
        };
        self.refresh_clients(clients, flags);
    }

    /// Marks only clients currently displaying the window for refresh.
    pub(crate) fn refresh_window(&self, window: WindowKey, flags: ClientFlags) {
        let mux = self
            .server
            .mux()
            .mux();
        let clients = self
            .server
            .clients()
            .clients();
        let clients = {
            mux.assert_registry_unborrowed();
            clients.assert_registry_unborrowed();
            let models = mux
                .registry()
                .borrow();
            let clients = clients
                .registry()
                .borrow();
            let mut keys = clients.client_keys();
            keys.retain(|&key| {
                clients
                    .client_current_window(&models, key)
                    .is_some_and(|current| current.key() == Some(window))
            });
            keys
        };
        self.refresh_clients(clients, flags);
    }

    /// Refreshes status in every containing session, even when another window is selected.
    /// Port of `server_status_window()`; snapshots attachments before marking still-active clients.
    pub fn status_window(&self, window: WindowKey) {
        let mux = self
            .server
            .mux()
            .mux();
        let clients = self
            .server
            .clients()
            .clients();
        let clients = {
            mux.assert_registry_unborrowed();
            clients.assert_registry_unborrowed();
            let models = mux
                .registry()
                .borrow();
            let clients = clients
                .registry()
                .borrow();
            let sessions = ServerSessions::new(&models);
            let mut keys = Vec::new();
            for session in sessions.keys() {
                if models
                    .session_records()
                    .has_window(session, window)
                {
                    keys.extend(sessions.clients(&clients, session));
                }
            }
            keys
        };
        self.refresh_clients(clients, ClientFlags::REDRAW_STATUS);
    }

    /// Stops eligible client terminals before queuing their configured lock commands.
    /// Port of `server_lock_client()`'s lock policy; skips inactive, control, suspended or sessionless clients.
    /// Empty or oversized commands are ignored; valid commands wait for terminal suspension before encoding.
    pub(crate) fn lock_clients(&self, clients: Vec<ClientKey>) {
        let server = self.server;
        let inputs = server.clients();
        let formats = server.formats();
        for key in clients {
            let session = inputs.with_clients(|clients| {
                let client = clients.active_client(key)?;
                if client
                    .flags()
                    .intersects(ClientFlags::CONTROL | ClientFlags::SUSPENDED)
                {
                    return None;
                }
                client.session_key()
            });
            let Some(session) = session else { continue };
            let command = formats
                .options(OptionOwner::Session(session))
                .string(b"lock-command");
            if command.is_empty()
                || !(message::Lock {
                    command: &command,
                })
                .fits()
            {
                continue;
            }
            client_terminal::stop(server, key);
            inputs.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .expect("locked client disappeared");
                client
                    .tty_mut()
                    .native_mut()
                    .defer_lock(command.to_vec());
            });
        }
    }

    /// Locks every attached active client, in client order.
    /// Port of `server_lock()`; individual eligibility and command checks occur before each terminal is stopped.
    pub fn lock(&self) {
        let inputs = self
            .server
            .clients();
        let clients = inputs.with_clients(|clients| {
            let mut keys = clients.client_keys();
            keys.retain(|&key| {
                clients
                    .client(key)
                    .expect("active client disappeared")
                    .session_key()
                    .is_some()
            });
            keys
        });
        self.lock_clients(clients);
    }

    /// Locks the active clients attached to one session.
    /// Port of `server_lock_session()`; preserves per-client exclusions and configured lock-command checks.
    pub fn lock_session(&self, session: SessionKey) {
        let inputs = self
            .server
            .clients();
        let clients = inputs
            .with_registry_and_clients(|models, clients| ServerSessions::new(models).clients(clients, session));
        self.lock_clients(clients);
    }

    /// Locks one registered client.
    /// Port of `server_lock_client()`; ineligible clients or unusable commands are left unchanged.
    pub fn lock_client(&self, client: ClientKey) {
        self.lock_clients(vec![client]);
    }

    /// Requests terminal suspension only for an attached client.
    /// Port of `server_client_suspend()`'s terminal stop step; requires a registered client.
    pub fn suspend_client(&self, key: ClientKey) {
        let server = self.server;
        let clients = server.clients();
        let eligible = clients.with_registry_and_clients(|models, clients| {
            let client = clients
                .client(key)
                .expect("suspended client disappeared");
            clients
                .client_session(models, key)
                .is_some()
                && !client
                    .flags()
                    .intersects(ClientFlags::UNATTACHED)
        });
        if !eligible {
            return;
        }
        client_terminal::stop(server, key);
    }

    /// Retains the session name and attachment until the client's exit path completes.
    /// Port of `server_client_detach()`; requires a registered client and ignores sessionless or no-detach clients.
    /// Records the requested detach mode rather than immediately removing session storage.
    pub fn detach_client(&self, key: ClientKey, mode: DetachMode) {
        let mux = self
            .server
            .mux()
            .mux();
        let clients = self
            .server
            .clients()
            .clients();
        let models = mux
            .registry()
            .borrow_mut();
        let mut clients = clients
            .registry()
            .borrow_mut();
        let client = clients
            .client(key)
            .expect("detached client disappeared");
        if client
            .flags()
            .intersects(ClientFlags::NO_DETACH)
        {
            return;
        }
        let Some(session) = clients.client_session(&models, key) else {
            return;
        };
        let name = BString::from(session.name());
        let client = clients
            .client_mut(key)
            .expect("detached client disappeared");
        client.request_detach(mode, name);
    }

    /// Renumbers all indexed sessions according to their options.
    /// Port of `server_renumber_all()`; takes a key snapshot before group renumbering effects.
    pub fn renumber_all(&self) {
        let mux = self
            .server
            .mux();
        let sessions = mux.with_registry(|registry| ServerSessions::new(registry).keys());
        for session in sessions {
            self.renumber_session(session);
        }
    }

    /// Detaches a link before destroying an empty group or refreshing its remaining clients.
    /// Port of `server_unlink_window()`; session and link must still be registered when detachment begins.
    pub fn unlink_window(&self, session: SessionKey, link: WinLinkKey) {
        if session_links::detach(self.server, session, link) {
            self.destroy_session_group(session);
        } else {
            self.redraw_session_group(session);
        }
    }

    /// Links a window while preserving grouped-session, replacement and selection rules.
    /// Port of `server_link_window()`; source, destination and source link must be registered.
    /// Returns group-link, same-index or attachment errors. When replacing, emits unlink notification
    /// before removing the old link; successful attachment updates the mark and selection before redraw.
    ///
    /// # Errors
    /// Rejects grouped sessions, an already-identical destination slot or a failed destination attachment.
    ///
    /// # Panics
    /// Panics if a supplied registered session/link or the newly attached link disappears during the operation.
    pub fn link_window(
        &self,
        source: SessionKey,
        source_link: WinLinkKey,
        destination: SessionKey,
        destination_index: Option<i32>,
        kill_existing: bool,
        mut select: bool,
    ) -> Result<()> {
        let server = self.server;
        let mux = server.mux();
        let formats = server.formats();
        // Step 1: reject grouped-session links before changing any destination link or selection.
        let (source_window, source_group, destination_group) = mux.with_registry(|registry| {
            let link = registry
                .winlink(source_link)
                .expect("source link disappeared");
            let window = link
                .window_key()
                .expect("source link has no window");
            let sessions = registry.session_records();
            (window, sessions.group_for(source), sessions.group_for(destination))
        });
        if source != destination && source_group.is_some() && source_group == destination_group {
            return Err(MuxError::SessionGroupWindowLink.into());
        }
        // Step 2: notify before replacing an occupied slot, retaining forced selection of a removed current link.
        select |= self.prepare_link_destination(source_window, destination, destination_index, kill_existing)?;

        // Step 3: attach before transferring the mark and selection, then redraw the destination group.
        let destination_index = match destination_index {
            Some(index) => index,
            None => {
                (-1 - formats
                    .options(OptionOwner::Session(destination))
                    .number(b"base-index")) as i32
            }
        };
        let destination_link = session_links::attach(server, destination, source_window, destination_index)?;
        if mux
            .mux()
            .marked()
            .winlink_key()
            == Some(source_link)
        {
            mux.with_registry(|registry| {
                mux.mux()
                    .update_marked(|marked| {
                        marked.set_winlink(registry.winlink(destination_link));
                    });
            });
        }
        if select {
            let index = mux.with_registry(|registry| {
                registry
                    .winlink(destination_link)
                    .expect("attached link disappeared")
                    .index()
            });
            session_links::select(server, destination, index);
        }
        self.refresh_session_group(destination, ClientFlags::ALL_REDRAW);
        Ok(())
    }

    /// Prepares the destination slot from `server_link_window()` without detaching its last window via session policy.
    /// An absent slot is unchanged; replacing the current link returns true to force later selection.
    /// Notification delivery precedes alert/history removal and may re-enter the root.
    ///
    /// # Errors
    /// Rejects a slot that already links the source window, even when replacement was requested.
    ///
    /// # Panics
    /// Panics if the destination session or its selected existing link disappears during this operation.
    fn prepare_link_destination(
        &self,
        source_window: WindowKey,
        destination: SessionKey,
        index: Option<i32>,
        kill_existing: bool,
    ) -> Result<bool> {
        let server = self.server;
        let mux = server.mux();
        let Some(index) = index else { return Ok(false) };
        let existing = mux.with_registry(|registry| {
            let session = registry
                .session(destination)
                .expect("destination session disappeared");
            let key = session.winlink_at_index(index)?;
            let window = registry
                .winlink(key)
                .expect("destination link disappeared")
                .window_key();
            Some((key, window))
        });
        let Some((existing, window)) = existing else {
            return Ok(false);
        };
        if window == Some(source_window) {
            return Err(MuxError::WinLinkSameIndex {
                index,
            }
            .into());
        }
        if !kill_existing {
            return Ok(false);
        }
        let payload = NotificationData::for_winlink_key(mux, existing);
        crate::server::event_dispatch::fire(server, Notification::WindowUnlinked(payload));
        mux.with_registry_mut(|registry| {
            registry
                .winlink_mut(existing)
                .expect("unlinked link disappeared")
                .clear_alerts();
            registry
                .winlinks_mut()
                .remove_history(destination, existing);
        });
        crate::server::window_lifecycle::remove_link(server, existing, None);
        let was_current = mux.with_registry_mut(|registry| {
            let session = registry
                .session_mut(destination)
                .expect("destination session disappeared");
            if session.current_key() == Some(existing) {
                session.assign_current(None);
                return true;
            }
            false
        });
        Ok(was_current)
    }

    /// Renumbers each group member when the session option enables it.
    /// Port of `server_renumber_session()`; resolves the option first and skips members removed from the snapshot.
    pub fn renumber_session(&self, session: SessionKey) {
        let server = self.server;
        let formats = server.formats();
        let mux = server.mux();
        if formats
            .options(OptionOwner::Session(session))
            .number(b"renumber-windows")
            == 0
        {
            return;
        }
        let members = mux.with_registry(|registry| ServerSessions::new(registry).group_keys(session));
        for key in members {
            if mux.with_registry(|registry| {
                registry
                    .session(key)
                    .is_some()
            }) {
                session_links::renumber_windows(server, key);
            }
        }
    }

    /// Moves clients before destroying each member of the selected group.
    /// Port of `server_destroy_session_group()`; attachment callbacks precede each session's destruction.
    pub(crate) fn destroy_session_group(&self, session: SessionKey) {
        let mux = self
            .server
            .mux();
        let members = mux.with_registry(|registry| ServerSessions::new(registry).group_keys(session));
        for key in members {
            self.move_session_clients(key);
            session_links::destroy(self.server, key, true, "server_destroy_session_group");
        }
    }

    /// Selects the most recently active indexed session other than `excluded`, optionally requiring no attachments.
    /// Ports `server_find_session()` with its newer-session predicates; ties retain the first session in key order.
    /// Returns `None` when no eligible replacement exists and performs no attachment changes.
    fn replacement_session(&self, excluded: SessionKey, detached_only: bool) -> Option<SessionKey> {
        let mux = self
            .server
            .mux()
            .mux();
        mux.assert_registry_unborrowed();
        let registry = mux
            .registry()
            .borrow();
        let mut best = None;
        for key in ServerSessions::new(&registry).keys() {
            let candidate = registry
                .session(key)
                .expect("indexed session disappeared");
            if key == excluded || (detached_only && candidate.attached() != 0) {
                continue;
            }
            let newer = match best {
                Some((_, activity)) => candidate.activity_time() > activity,
                None => true,
            };
            if newer {
                best = Some((key, candidate.activity_time()));
            }
        }
        best.map(|(key, _)| key)
    }

    /// Applies detach-on-destroy and commits client selection before reentrant attachment callbacks.
    /// Port of `server_destroy_session()`'s client migration; the source session must still be registered.
    /// Chooses activity or adjacent-session replacements, uses fallback only for eligible no-detach clients,
    /// requests exit when no replacement exists and recalculates sizes after processing the snapshot.
    pub fn move_session_clients(&self, session: SessionKey) {
        let server = self.server;
        let formats = server.formats();
        let inputs = server.clients();
        let mux = server.mux();
        let detach = formats
            .options(OptionOwner::Session(session))
            .number(b"detach-on-destroy");
        let replacement = match detach {
            0 => self.replacement_session(session, false),
            2 => self.replacement_session(session, true),
            3 | 4 => mux.with_registry(|registry| {
                let sessions = ServerSessions::new(registry).keys();
                let index = sessions
                    .iter()
                    .position(|&key| key == session)?;
                let adjacent = if detach == 4 {
                    (index + 1) % sessions.len()
                } else if index == 0 {
                    sessions.len() - 1
                } else {
                    index - 1
                };
                let next = sessions[adjacent];
                (next != session).then_some(next)
            }),
            _ => None,
        };
        let fallback = if replacement.is_none() && matches!(detach, 1 | 2) {
            self.replacement_session(session, false)
        } else {
            None
        };
        let clients = inputs
            .with_registry_and_clients(|models, clients| ServerSessions::new(models).clients(clients, session));
        for key in clients {
            let next = inputs.with_clients_mut(|clients| {
                clients.active_client(key)?;
                let client = clients
                    .client_mut(key)
                    .expect("selected client disappeared");
                if client.session_key() != Some(session) {
                    return None;
                }
                let next = if replacement.is_none()
                    && client
                        .flags()
                        .contains(ClientFlags::NO_DETACH_ON_DESTROY)
                {
                    fallback
                } else {
                    replacement
                };
                client.set_session(None);
                client.set_last_session(None);
                Some(next)
            });
            let Some(next) = next else { continue };
            set_client_session(server, key, next);
            if next.is_none() {
                inputs.with_clients_mut(|clients| {
                    clients
                        .client_mut(key)
                        .expect("moved client disappeared")
                        .request_exit()
                });
            }
        }
        WindowResizes::new(server).recalculate_all(false);
    }

    /// Destroys unattached sessions according to their group-sensitive option.
    /// Port of `server_check_unattached()`; rechecks liveness and attachment before each option read.
    /// Moves affected clients before destruction and applies keep-last/keep-group rules to current group size.
    pub(crate) fn check_unattached(&self) {
        let server = self.server;
        let mux = server.mux();
        let formats = server.formats();
        let sessions = mux.with_registry(|registry| ServerSessions::new(registry).keys());
        for key in sessions {
            let detached = mux.with_registry(|registry| {
                registry
                    .session_records()
                    .is_alive(key)
                    && registry
                        .session(key)
                        .expect("indexed session disappeared")
                        .attached()
                        == 0
            });
            if !detached {
                continue;
            }
            let destroy = match formats
                .options(OptionOwner::Session(key))
                .number(b"destroy-unattached")
            {
                0 => false,
                mode @ (2 | 3) => {
                    let count = mux.with_registry(|registry| {
                        let group = registry
                            .session_records()
                            .group_for(key)?;
                        Some(
                            registry
                                .group(group)
                                .expect("session group disappeared")
                                .len(),
                        )
                    });
                    if mode == 2 {
                        count.is_some_and(|count| count > 1)
                    } else {
                        count != Some(1)
                    }
                }
                _ => true,
            };
            if destroy {
                self.move_session_clients(key);
                session_links::destroy(server, key, true, "server_check_unattached");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    mod moved {
        use crate::emulator::screen::ScreenMode;
        use crate::server::ServerActions;
        use crate::server::test_support::PaneFixture;

        /// Given a dead pane with a cursor format, when retained on exit, then expansion sees the exit-message row.
        #[test]
        fn remain_on_exit_expands_the_cursor_after_scrolling() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let pane = fixture.pane();
            server
                .mux()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let process = processes
                        .get_mut(pane)
                        .unwrap()
                        .process_mut();
                    let pane = registry
                        .pane_mut(pane)
                        .unwrap();
                    pane.record_exit_status(process, 7 << 8);
                    pane.options_mut()
                        .set_number(b"remain-on-exit", 1);
                    pane.options_mut()
                        .set_string(b"remain-on-exit-format", b"cursor=#{cursor_x},#{cursor_y}", false);
                });

            // When
            ServerActions::new(server).destroy_pane_after_close(pane, false);

            // Then
            server
                .mux()
                .with_registry_and_screens(|_, screens| {
                    let pane = screens
                        .get(pane)
                        .unwrap();
                    let screen = pane.base();
                    let grid = screen.grid();
                    let message: Vec<_> = (0..10)
                        .map(|x| {
                            grid.view_cell(x, 4)
                                .character
                                .first_byte()
                        })
                        .collect();
                    assert_eq!(message, b"cursor=0,4", "exit format did not see the writer's cursor");
                    assert!(
                        !screen
                            .mode()
                            .contains(ScreenMode::CURSOR),
                        "dead pane kept its cursor"
                    );
                });
        }
    }

    /// Production payloads are built and fired at once, and `fire` drops them before returning.
    /// These pin what that gives every reader: the named objects outlive dispatch on their own,
    /// and dispatch leaves no reference count different from before.
    mod dispatch_witnesses {
        use crate::events::Events;
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::model_key::WindowKey;
        use crate::server::test_support as S;
        use crate::server::test_support::probe;
        use std::cell::RefCell;
        use std::rc::Rc;

        /// The two linked three-pane windows of a session with an attached client.
        struct Model {
            windows: [WindowKey; 2],
        }

        fn model(fixture: &S::ServerFixture) -> Model {
            let server = fixture.borrow();
            crate::config::test_support::install_non_command_defaults(
                server
                    .mux()
                    .globals(),
            );
            let session = crate::server::session_lifecycle::create_session(
                server,
                crate::mux::test_support::session_init(),
            );
            let links =
                [S::link_window(server, session, 0, b"first"), S::link_window(server, session, 1, b"second")];
            let windows = links.map(|link| {
                server
                    .mux()
                    .with_registry(|registry| {
                        registry
                            .winlink(link)
                            .and_then(|link| link.window_key())
                            .unwrap()
                    })
            });
            fixture
                .ui()
                .client_with(b"client", ClientFlags::empty(), Some(session));
            Model {
                windows,
            }
        }

        /// Killing a once-linked window announces the unlink, then the close, then destroys it
        /// (server-fn.c::server_kill_window; window.c::window_remove_ref).
        #[test]
        fn kill_window_unlinks_then_closes_then_destroys() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let model = model(&fixture);
            let killed = model.windows[1];
            let trace = Rc::new(RefCell::new(Vec::new()));
            for name in [b"window-unlinked".as_slice(), b"window-closed"] {
                let trace = Rc::clone(&trace);
                Events::new(
                    fixture
                        .borrow()
                        .events()
                        .dispatch(),
                )
                .add_sink(
                    name,
                    probe::sink(move |context| {
                        let mux = context
                            .server()
                            .mux();
                        assert_eq!(
                            context
                                .data()
                                .window_key(b"window"),
                            Some(killed)
                        );
                        let destroyed = mux.with_registry(|registry| {
                            registry
                                .window_storage(killed)
                                .unwrap()
                                .destroyed()
                        });
                        trace
                            .borrow_mut()
                            .push((name, destroyed));
                    }),
                );
            }

            crate::server::ServerActions::new(fixture.borrow()).kill_window(killed, false);

            let expected: [(&[u8], bool); 2] = [(b"window-unlinked", false), (b"window-closed", false)];
            assert_eq!(*trace.borrow(), expected);
            let destroyed = fixture
                .borrow()
                .mux()
                .with_registry(|registry| {
                    registry
                        .window_storage(killed)
                        .is_none_or(|window| window.destroyed())
                });
            assert!(destroyed);
        }
    }

    use super::*;
    use crate::client::test_support::client_registry;
    use crate::kernel::error::Message;
    use crate::kernel::mux_id::WindowId;
    use crate::mux::session::SessionTime;
    use crate::mux::test_support::{model_registry, register_session, session, win_link, window, window_empty};
    use crate::server::test_support as S;

    mod attachment_behaviour {
        use crate::client::test_support as C;
        use crate::kernel::client_flags::ClientFlags;
        use crate::server::ServerActions;
        use crate::server::test_support as S;

        /// Given only detached clients, when counted, then there are no live attachments.
        #[test]
        fn detached_clients_do_not_count() {
            // Given
            let fixture = S::ServerFixture::new();
            S::control::queued_client(fixture.borrow());
            // When / Then
            assert_eq!(
                ServerActions::new(fixture.borrow()).attached_client_count(),
                0,
                "detached client contributed"
            );
        }

        /// Given attached, unattached and stale sessions, when counted, then only a live attachment contributes.
        #[test]
        fn unattached_and_stale_sessions_do_not_count() {
            // Given
            let fixture = S::ServerFixture::new();
            let session = S::session(fixture.borrow(), b"count");
            let attached = S::control::queued_client(fixture.borrow());
            let unattached = S::control::queued_client(fixture.borrow());
            fixture
                .borrow()
                .clients()
                .with_clients_mut(|clients| {
                    *C::client::session_mut(
                        clients
                            .client_mut(attached)
                            .unwrap(),
                    ) = Some(session);
                    let client = clients
                        .client_mut(unattached)
                        .unwrap();
                    *C::client::session_mut(client) = Some(session);
                    C::client::flags_mut(client).insert(ClientFlags::UNATTACHED);
                });

            // When / Then
            assert_eq!(
                ServerActions::new(fixture.borrow()).attached_client_count(),
                1,
                "unattached client contributed"
            );
            fixture
                .borrow()
                .mux()
                .with_registry_mut(|registry| {
                    crate::mux::test_support::model_registry::remove_session(registry, session)
                })
                .unwrap();
            assert_eq!(
                ServerActions::new(fixture.borrow()).attached_client_count(),
                0,
                "stale session contributed"
            );
        }
    }

    mod detachment {
        use crate::client::test_support::client_registry;
        use crate::client::{DetachMode, ExitReply};
        use crate::kernel::client_flags::ClientFlags;
        use crate::server::ServerActions;
        use crate::server::test_support as S;
        use bstr::BString;

        /// Given an attached client with a byte session name, when detaching, then the message and name are retained.
        #[test]
        fn detach_keeps_message_type_and_raw_session_name_until_exit() {
            // Given
            let fixture = S::ServerFixture::new();
            let session = S::session(fixture.borrow(), b"work-\xff");
            let key = fixture
                .ui()
                .client_with(b"attached", ClientFlags::empty(), Some(session));
            // When
            ServerActions::new(fixture.borrow()).detach_client(key, DetachMode::KillParent);
            let client = fixture
                .borrow()
                .clients()
                .with_clients_mut(|clients| {
                    assert!(clients.detach_client(key));
                    assert_eq!(client_registry::unpin_client(clients, key), Ok(0));
                    clients
                        .remove_client(key)
                        .expect("detached client fixture")
                });
            // Then
            assert!(
                client
                    .flags()
                    .contains(ClientFlags::EXIT),
                "detach did not request exit"
            );
            assert_eq!(
                client.exit_reply(),
                &ExitReply::Detach {
                    mode: DetachMode::KillParent,
                    session: BString::from(b"work-\xff")
                },
                "exit kind or session name changed"
            );
            assert!(
                client
                    .session_key()
                    .is_some(),
                "detach cleared attachment before exit"
            );
        }

        /// Given a client already exiting, when a second detach arrives, then its existing exit is not replaced.
        #[test]
        fn repeated_detach_does_not_replace_the_pending_exit() {
            // Given
            let fixture = S::ServerFixture::new();
            let session = S::session(fixture.borrow(), b"work");
            let key = fixture
                .ui()
                .client_with(b"exiting", ClientFlags::EXIT, Some(session));
            // When
            ServerActions::new(fixture.borrow()).detach_client(key, DetachMode::KillParent);
            let client = fixture
                .borrow()
                .clients()
                .with_clients_mut(|clients| {
                    assert!(clients.detach_client(key));
                    assert_eq!(client_registry::unpin_client(clients, key), Ok(0));
                    clients
                        .remove_client(key)
                        .expect("detached client fixture")
                });
            // Then
            assert_eq!(
                client.exit_reply(),
                &ExitReply::default(),
                "second detach replaced the pending exit or stored a session name"
            );
        }
    }

    fn remove_test_client(server: ServerBorrow<'_>, key: ClientKey) {
        let owner = server
            .clients()
            .with_clients_mut(|clients| {
                assert!(clients.detach_client(key));
                assert_eq!(client_registry::unpin_client(clients, key), Ok(0));
                clients
                    .remove_client(key)
                    .expect("detached test client was not removed")
            });
        drop(owner);
    }

    #[test]
    fn client_iteration_rechecks_removal_and_keeps_acceptance_order() {
        let fixture = S::ServerFixture::new();
        let first = fixture
            .ui()
            .client(b"first");
        let removed = fixture
            .ui()
            .client(b"removed");
        let third = fixture
            .ui()
            .client(b"third");
        let fourth = fixture
            .ui()
            .client(b"fourth");
        let mut events = Vec::new();

        for key in ServerActions::new(fixture.borrow()).active_clients() {
            let name = fixture
                .borrow()
                .clients()
                .with_clients(|clients| {
                    clients
                        .client(key)
                        .unwrap()
                        .name()
                        .to_vec()
                });
            events.push(name.clone());
            if name == b"first" {
                remove_test_client(fixture.borrow(), removed);
                events.push(b"removed-second".to_vec());
            }
        }

        assert_eq!(
            events,
            [b"first".to_vec(), b"removed-second".to_vec(), b"third".to_vec(), b"fourth".to_vec(),],
        );
        assert!({
            fixture
                .borrow()
                .clients()
                .with_clients(|clients| {
                    clients
                        .client(removed)
                        .is_none()
                })
        });

        for key in [first, third, fourth] {
            remove_test_client(fixture.borrow(), key);
        }
    }

    /// Given accepted clients, when the first detaches the second and removes the third,
    /// then iteration skips both while retaining acceptance order.
    #[test]
    fn active_client_iteration_skips_clients_detached_or_removed_mid_loop() {
        // Given
        let fixture = S::ServerFixture::new();
        let clients = fixture
            .borrow()
            .clients();
        let first = fixture
            .ui()
            .client(b"first");
        let second = fixture
            .ui()
            .client(b"second");
        let third = fixture
            .ui()
            .client(b"third");
        let fourth = fixture
            .ui()
            .client(b"fourth");
        let mut visited = Vec::new();

        // When
        for key in ServerActions::new(fixture.borrow()).active_clients() {
            let name = clients.with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                client
                    .name()
                    .to_vec()
            });
            if name == b"first" {
                clients.with_clients_mut(|clients| assert!(clients.detach_client(second)));
                remove_test_client(fixture.borrow(), third);
            }
            visited.push(name);
        }

        // Then
        assert_eq!(visited, [b"first".to_vec(), b"fourth".to_vec()]);
        assert!(clients.with_clients(|clients| {
            clients
                .client(second)
                .is_some()
        }));
        assert!(clients.with_clients(|clients| {
            clients
                .client(third)
                .is_none()
        }));

        let detached = clients.with_clients_mut(|clients| {
            assert_eq!(client_registry::unpin_client(clients, second), Ok(0));
            clients
                .remove_client(second)
                .expect("detached second client")
        });
        drop(detached);
        for key in [first, fourth] {
            remove_test_client(fixture.borrow(), key);
        }
    }

    /// An indexed session with no windows, owned by this test root.
    fn session_fixture(server: ServerBorrow<'_>, id: u32, name: &[u8]) -> SessionKey {
        let key = register_session(server.mux(), id, name, 0);
        server
            .mux()
            .with_registry_mut(|registry| assert_eq!(registry.index_session(key), None));
        key
    }

    /// Exit/dead clients must not request suspension even while their terminals are still started.
    #[test]
    fn suspending_an_exiting_or_dead_client_requests_no_terminal_stop() {
        use crate::tty::TtyFlags;

        let flags = [ClientFlags::EXIT, ClientFlags::DEAD];
        let terminal_states = flags.map(|flag| {
            let fixture = S::PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let key = server
                .clients()
                .with_clients_mut(|clients| {
                    let key = clients.client_keys()[0];
                    let client = clients
                        .client_mut(key)
                        .unwrap();
                    client.apply_flags(flag, client.flags());
                    let tty = client.tty_mut();
                    tty.insert_flags(TtyFlags::STARTED);
                    assert!(
                        tty.flags()
                            .contains(TtyFlags::STARTED)
                    );
                    assert_eq!(
                        tty.native()
                            .stop_intent(),
                        None
                    );
                    key
                });
            ServerActions::new(server).suspend_client(key);
            server
                .clients()
                .with_clients(|clients| {
                    let client = clients
                        .client(key)
                        .unwrap();
                    assert_eq!(client.flags(), flag);
                    (
                        client
                            .tty()
                            .native()
                            .stop_intent(),
                        client
                            .tty()
                            .flags()
                            .contains(TtyFlags::STARTED),
                    )
                })
        });

        assert_eq!(terminal_states, [(None, true); 2], "terminal (stop intent, started) for {flags:?}");
    }

    mod state_borrows {
        use super::*;
        use std::panic::{AssertUnwindSafe, catch_unwind};

        /// Shared model operations retain the root helpers' debug-only reentry checks.
        #[test]
        fn model_snapshots_reject_nested_shared_access() {
            let fixture = S::ServerFixture::new();
            let session = session_fixture(fixture.borrow(), 0, b"borrowed");
            fixture
                .borrow()
                .mux()
                .with_registry(|_| {
                    let actions = ServerActions::new(fixture.borrow());
                    let results = [
                        catch_unwind(AssertUnwindSafe(|| actions.attached_client_count())).is_err(),
                        catch_unwind(AssertUnwindSafe(|| {
                            actions.refresh_session(session, ClientFlags::REDRAW_STATUS)
                        }))
                        .is_err(),
                        catch_unwind(AssertUnwindSafe(|| actions.replacement_session(session, false))).is_err(),
                    ];
                    assert_eq!(results, [cfg!(debug_assertions); 3]);
                });
        }

        /// Client snapshots check both initial selection and lazy activity rechecks after effects.
        #[test]
        fn client_snapshots_reject_nested_shared_access_at_each_read() {
            let fixture = S::ServerFixture::new();
            fixture
                .ui()
                .client_with(b"borrowed", ClientFlags::empty(), None);
            let actions = ServerActions::new(fixture.borrow());
            let mut snapshot = actions.active_clients();
            fixture
                .borrow()
                .clients()
                .with_clients(|_| {
                    assert_eq!(
                        catch_unwind(AssertUnwindSafe(|| actions
                            .active_clients()
                            .count()))
                        .is_err(),
                        cfg!(debug_assertions)
                    );
                    assert_eq!(
                        catch_unwind(AssertUnwindSafe(|| snapshot.next())).is_err(),
                        cfg!(debug_assertions)
                    );
                    assert_eq!(
                        catch_unwind(AssertUnwindSafe(|| actions.attached_client_count())).is_err(),
                        cfg!(debug_assertions)
                    );
                });
        }
    }

    mod remain_on_exit {
        use super::*;

        /// Given a pane retained on exit, when close handling repeats, then the first dead time stays fixed.
        #[test]
        fn remaining_pane_is_marked_once_and_loses_its_cursor() {
            // Given
            let fixture = S::ServerFixture::new();
            let (_, key, _) = S::split_window(fixture.borrow(), 81, 24);
            let mux = fixture
                .borrow()
                .mux();
            mux.with_registry_and_pane_process_mut(|registry, processes| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.record_exit_status(
                    processes
                        .get_mut(key)
                        .unwrap()
                        .process_mut(),
                    7 << 8,
                );
                pane.options_mut()
                    .set_number(b"remain-on-exit", 1);
                pane.options_mut()
                    .set_string(b"remain-on-exit-format", b"", false);
            });
            let actions = ServerActions::new(fixture.borrow());

            // When
            actions.destroy_pane_after_close(key, false);
            let dead_time = mux
                .with_pane_process(key, |record| {
                    record
                        .process()
                        .dead_time()
                })
                .unwrap();
            actions.destroy_pane_after_close(key, false);

            // Then
            mux.with_registry_and_pane_process(|registry, processes| {
                let pane = registry
                    .pane(key)
                    .unwrap();
                assert!(dead_time.is_some(), "pane was not marked dead");
                assert_eq!(
                    processes
                        .get(key)
                        .unwrap()
                        .process()
                        .dead_time(),
                    dead_time,
                    "repeated close reset the dead time"
                );
                assert!(
                    pane.flags()
                        .contains(PaneFlags::STATUSDRAWN)
                        && mux
                            .screens()
                            .pane_redraw_pending(key),
                    "remaining pane flags {:?}",
                    pane.flags()
                );
                assert!(
                    !mux.screens()
                        .with_pane(key, |screens| screens
                            .base()
                            .mode()
                            .contains(ScreenMode::CURSOR))
                        .unwrap(),
                    "dead pane kept its cursor"
                );
            });
        }
    }

    mod refresh {
        use super::*;

        /// Given a shared window, when refreshed, then redraw follows selection but status follows membership.
        #[test]
        fn redraw_selects_current_windows_but_status_selects_every_containing_session() {
            // Given
            let fixture = S::ServerFixture::new();
            let first = session_fixture(fixture.borrow(), 0, b"first");
            let second = session_fixture(fixture.borrow(), 1, b"second");
            let windows = fixture
                .borrow()
                .mux()
                .with_registry_mut(|registry| {
                    [0, 1].map(|_| {
                        let key = model_registry::insert_window(registry, window_empty());
                        window::bind(
                            registry
                                .window_mut(key)
                                .unwrap(),
                            WindowId::new(0),
                            key,
                        );
                        key
                    })
                });
            for (session, index, window, current) in
                [(first, 0, windows[0], true), (second, 0, windows[0], false), (second, 1, windows[1], true)]
            {
                fixture
                    .borrow()
                    .mux()
                    .with_registry_mut(|registry| {
                        let link = registry
                            .winlinks_mut()
                            .add_winlink(session, index)
                            .expect("link fixture");
                        win_link::link_window(
                            registry
                                .winlink_mut(link)
                                .unwrap(),
                            window,
                        );
                        window::add_winlink_key(
                            registry
                                .window_mut(window)
                                .unwrap(),
                            link,
                        );
                        if current {
                            registry
                                .session_mut(session)
                                .unwrap()
                                .set_current_key(Some(link));
                        }
                    });
            }
            let clients: Vec<_> = [Some(first), Some(second), None, Some(first)]
                .into_iter()
                .map(|session| {
                    fixture
                        .ui()
                        .client_with(b"refresh", ClientFlags::empty(), session)
                })
                .collect();
            fixture
                .borrow()
                .clients()
                .with_clients_mut(|c| assert!(c.detach_client(clients[3])));
            let target = windows[0];
            let actions = ServerActions::new(fixture.borrow());
            // When
            actions.refresh_window(target, ClientFlags::REDRAW_BORDERS);
            actions.status_window(target);
            actions.refresh_session_group(first, ClientFlags::REDRAW_MENU);
            // Then
            fixture
                .borrow()
                .clients()
                .with_clients(|c| {
                    let flags: Vec<_> = clients
                        .iter()
                        .map(|&key| {
                            c.client(key)
                                .unwrap()
                                .flags()
                        })
                        .collect();
                    assert_eq!(
                        flags[0],
                        ClientFlags::REDRAW_BORDERS | ClientFlags::REDRAW_STATUS | ClientFlags::REDRAW_MENU,
                        "selected {:?}",
                        flags[0]
                    );
                    assert_eq!(flags[1], ClientFlags::REDRAW_STATUS, "containing {:?}", flags[1]);
                    assert!(flags[2].is_empty(), "unattached {:?}", flags[2]);
                    assert!(flags[3].is_empty(), "retained {:?}", flags[3]);
                });
        }
    }

    mod replacement {
        use super::*;

        /// Given equally active sessions, when choosing a replacement, then name order wins subject to attachment.
        #[test]
        fn replacement_keeps_name_order_for_equal_activity_and_filters_attached_sessions() {
            // Given
            let fixture = S::ServerFixture::new();
            let excluded = session_fixture(fixture.borrow(), 0, b"excluded");
            let first = session_fixture(fixture.borrow(), 1, b"alpha");
            let second = session_fixture(fixture.borrow(), 2, b"beta");
            fixture
                .borrow()
                .mux()
                .with_registry_mut(|registry| {
                    for key in [first, second] {
                        session::touch_activity(
                            registry
                                .session_mut(key)
                                .unwrap(),
                            SessionTime::new(10, 1_000).unwrap(),
                        );
                    }
                    registry
                        .session_mut(first)
                        .unwrap()
                        .note_attached_client();
                });
            let actions = ServerActions::new(fixture.borrow());
            // When / Then
            assert_eq!(actions.replacement_session(excluded, false), Some(first));
            assert_eq!(actions.replacement_session(excluded, true), Some(second));
            fixture
                .borrow()
                .mux()
                .with_registry_mut(|registry| {
                    session::touch_activity(
                        registry
                            .session_mut(second)
                            .unwrap(),
                        SessionTime::new(10, 2_000).unwrap(),
                    )
                });
            assert_eq!(actions.replacement_session(excluded, false), Some(second));
        }

        /// Given only the excluded session, when choosing a replacement, then there is no destination.
        #[test]
        fn excluded_session_is_never_its_own_replacement() {
            // Given
            let fixture = S::ServerFixture::new();
            let excluded = session_fixture(fixture.borrow(), 0, b"only");
            let actions = ServerActions::new(fixture.borrow());
            // When / Then
            assert_eq!(actions.replacement_session(excluded, false), None, "excluded {excluded:?}");
            assert_eq!(actions.replacement_session(excluded, true), None, "excluded {excluded:?}");
        }
    }

    mod linking {
        use super::*;

        /// Given a destination already holding the source window, when linking at that index, then it is rejected.
        #[test]
        fn same_index_keeps_link() {
            // Given
            let fixture = S::ServerFixture::new();
            let session = session_fixture(fixture.borrow(), 0, b"linked");
            let link = fixture
                .borrow()
                .mux()
                .with_registry_mut(|registry| {
                    let window = model_registry::insert_window(registry, window_empty());
                    window::bind(
                        registry
                            .window_mut(window)
                            .unwrap(),
                        WindowId::new(0),
                        window,
                    );
                    let link = registry
                        .winlinks_mut()
                        .add_winlink(session, 3)
                        .expect("link fixture");
                    win_link::link_window(
                        registry
                            .winlink_mut(link)
                            .unwrap(),
                        window,
                    );
                    link
                });
            // When
            let result =
                ServerActions::new(fixture.borrow()).link_window(session, link, session, Some(3), true, true);
            // Then
            assert_eq!(
                result
                    .unwrap_err()
                    .message(),
                b"same index: 3",
                "same-window replacement"
            );
            fixture
                .borrow()
                .mux()
                .with_registry(|registry| {
                    assert_eq!(
                        registry
                            .session(session)
                            .unwrap()
                            .winlink_at_index(3),
                        Some(link),
                        "original link"
                    );
                });
        }
    }
}
