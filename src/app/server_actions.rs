use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::app::server::{MessageEntry, ServerState};
use crate::app::server_client::{ClientFlags, ClientView};
use crate::app::server_sessions::ServerSessions;
use crate::app::tmux::{get_timer, sig2name};
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
use crate::events::{Events, Notification, NotificationData};
use crate::format::{FormatTree, draw::format_draw, format_tidy_jobs};
use crate::geometry::Size;
use crate::ipc::codec::{MAX_IMSGSIZE, WIRE_HEADER_LEN};
use crate::mux::PaneId;
use crate::mux::layout::layout_close_pane;
use crate::mux::model::{ClientKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::mux::resize::WindowResizes;
use crate::mux::window::{Pane, PaneFlags, window_pane_request_server_destroy};
use crate::platform::bytes::{ByteWriter, build_bytes, c_string_bytes};
use crate::platform::compat::vis::VisFlags;
use crate::process::proc::MessageType;
use crate::runtime::buffer::Buffer;
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};
use crate::terminal::colour::Colour;
use crate::terminal::grid::GRID_DEFAULT_CELL;
use crate::terminal::screen::ScreenMode;
use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::tty::TtyClient;
use crate::ui::window_copy::{WINDOW_VIEW_MODE, window_copy_add};
use bstr::BString;
use jiff::Timestamp;
use std::ptr;
use std::time::Duration;
use tokio::time::Instant;

/// Server refresh, lock and session-teardown operations over one role root.
#[derive(Clone, Copy)]
pub(crate) struct ServerActions<'a> {
    core: &'a CoreState,
}

impl<'a> ServerActions<'a> {
    /// Borrows the root without holding a registry borrow across effects.
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    /// Schedules the next server-wide maintenance pass using its persistent deadline rank.
    pub(crate) fn arm_tidy(&self) {
        let order = self
            .core
            .role_deadline_order(DeadlineKind::ServerTidy);
        self.core
            .arm(
                DeadlineOwner::Role,
                DeadlineKind::ServerTidy,
                order,
                Instant::now() + Duration::from_secs(3600),
            );
    }

    /// Tidies format jobs and rearms maintenance; unlike C, no allocator trim is needed.
    pub(crate) fn tidy(&self) {
        let started = get_timer();
        format_tidy_jobs(self.core);
        crate::log_debug!(
            "server_tidy_event: took {} milliseconds",
            // Wraps like C: a stepped-back clock subtracts modulo 2^64.
            get_timer().wrapping_sub(started),
        );
        self.arm_tidy();
    }

    /// Requests client shutdown before destroying sessions, preserving suspended-client teardown.
    pub(crate) fn send_exit(&self) {
        let core = self.core;
        core.wait_channels()
            .flush();
        for key in self.active_clients() {
            let suspended = core.with_registry_mut(|registry| {
                let client = registry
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
                ClientView::new(core, key).lost();
            }
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(key)
                    .expect("exiting client disappeared")
                    .set_session(None)
            });
        }
        let sessions = core.with_registry(|registry| ServerSessions::new(registry).keys());
        for key in sessions {
            core.sessions()
                .destroy(key, true, "server_send_exit");
        }
    }

    /// Applies a pending resize only when an attached session currently displays the window.
    pub(crate) fn check_window_resize(&self, window_key: WindowKey) {
        let core = self.core;
        let resize = core.with_registry(|registry| {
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
        WindowResizes::new(core).resize(window_key, size, Some(pixels.width), Some(pixels.height));
    }

    /// Drains one pane resize and sets the follow-up delay without re-entering the pane registry.
    pub(crate) fn check_pane_resize(&self, key: PaneKey, pixels: Size) {
        let core = self.core;
        // The ioctl and deadline table do not re-enter the pane registry.
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(key)
                .expect("maintained pane disappeared");
            let owner = DeadlineOwner::Pane(key);
            if !pane.has_pending_resizes() || core.is_armed(owner, DeadlineKind::PaneResize) {
                return;
            }
            crate::log_debug!(
                "server_client_check_pane_resize: %{} needs to be resized",
                pane.id()
                    .get()
            );
            for resize in pane.pending_resizes() {
                let (old_width, old_height) = resize.old_size();
                let (width, height) = resize.size();
                crate::log_debug!("queued resize: {old_width}x{old_height} -> {width}x{height}");
            }
            let (resize, needs_follow_up) = pane
                .take_pending_resize()
                .expect("pending resize disappeared");
            let (width, height) = resize.size();
            pane.send_resize(
                Size {
                    width,
                    height,
                },
                pixels,
            );
            let delay = Duration::from_millis(if needs_follow_up { 10 } else { 250 });
            let order = pane
                .resize_deadline_order()
                .expect("registered pane has no resize deadline order");
            core.arm(owner, DeadlineKind::PaneResize, order, Instant::now() + delay);
        });
    }

    /// Drains bytes consumed by every parser, pipe and control cursor, then updates pane read flow.
    pub(crate) fn check_pane_buffer(&self, key: PaneKey) {
        let core = self.core;
        let (pane_id, base_offset, mut minimum, input_length, clients) = core.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("maintained pane disappeared");
            let minimum = if pane
                .pipe_descriptor()
                .is_some()
            {
                pane.output_offset()
                    .used
                    .min(
                        pane.pipe_offset()
                            .used,
                    )
            } else {
                pane.output_offset()
                    .used
            };
            (pane.id(), pane.base_offset(), minimum, pane.input_len(), registry.client_keys())
        });

        // Control cursor reads re-enter the registry, so no pane borrow crosses them.
        let mut reads_blocked = true;
        let mut attached_clients = 0;
        for client_key in clients {
            let flags = core.with_registry(|registry| {
                let client = registry.active_client(client_key)?;
                client.session_key()?;
                Some(client.flags())
            });
            let Some(flags) = flags else { continue };
            attached_clients += 1;
            if !flags.contains(ClientFlags::CONTROL) {
                reads_blocked = false;
                continue;
            }
            let read_state = core
                .control_clients()
                .context(client_key)
                .pane_offset(pane_id);
            if !read_state.blocked {
                reads_blocked = false;
            }
            let Some(offset) = read_state.offset else { continue };
            let new_size = input_length - Pane::consumed_input(base_offset, offset, input_length);
            core.with_registry(|registry| {
                let client = registry
                    .client(client_key)
                    .expect("buffer client disappeared");
                crate::log_debug!(
                    "server_client_check_pane_buffer: {} has {} bytes used and {} left for %{}",
                    LogBytes(client.name()),
                    offset.used - base_offset,
                    new_size,
                    pane_id.get(),
                );
            });
            minimum = minimum.min(offset.used);
        }
        if attached_clients == 0 {
            reads_blocked = false;
        }
        minimum -= base_offset;
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(key)
                .expect("maintained pane disappeared");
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
            crate::runtime::probe::observe_pane_maintenance(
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

    /// Prepares and logs output even without a target, then selects the client's file, control or pane sink.
    pub(crate) fn print_client(&self, client: Option<ClientKey>, parse: bool, bytes: &[u8]) {
        let core = self.core;
        let mut terminated = Vec::new();
        let escaped = if !parse {
            Some(
                core.utf8()
                    .strvis(bytes, VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::NOSLASH),
            )
        } else {
            // The parsed path also feeds the terminator to the pane's input buffer.
            terminated.reserve_exact(bytes.len() + 1);
            terminated.extend_from_slice(bytes);
            if terminated
                .last()
                .copied()
                != Some(0)
            {
                terminated.push(0);
            }
            None
        };
        let msg_bytes = match escaped.as_ref() {
            Some(escaped) => escaped.as_slice(),
            None => c_string_bytes(&terminated),
        };
        crate::log_debug!("server_client_print: {}", LogBytes(msg_bytes));
        let Some(client) = client else { return };
        let Some((flags, session)) = core.with_registry(|registry| {
            let client = registry.client(client)?;
            Some((client.flags(), client.session_key()))
        }) else {
            return;
        };
        if session.is_none() || flags.contains(ClientFlags::CONTROL) {
            let sanitized = (!flags.contains(ClientFlags::UTF8)).then(|| {
                core.utf8()
                    .sanitize(msg_bytes)
            });
            let message = sanitized
                .as_deref()
                .unwrap_or(msg_bytes);
            if flags.contains(ClientFlags::CONTROL) {
                core.control_clients()
                    .context(client)
                    .write_fmt(|line| line.bytes(message));
            } else if !flags.intersects(ClientFlags::ATTACHED | ClientFlags::DEAD) {
                let line = build_bytes(|line| {
                    line.bytes(message);
                    line.bytes(b"\n");
                });
                core.client_files()
                    .print_file_bytes(client, crate::app::file::FileOutput::Stdout, c_string_bytes(&line));
            }
            return;
        }
        let (pane, view_mode_active) = core.with_registry(|registry| {
            let window = registry
                .client_current_window(client)
                .expect("output client has no current window");
            let pane_key = window
                .active_key()
                .expect("output window has no active pane");
            let pane = registry
                .pane(pane_key)
                .expect("output pane disappeared");
            let view_mode_active = match pane.current_mode_descriptor() {
                Some(descriptor) => ptr::eq(descriptor, &WINDOW_VIEW_MODE),
                None => false,
            };
            (pane.model_key(), view_mode_active)
        });
        if !view_mode_active {
            core.modes()
                .set_pane(pane, None, &WINDOW_VIEW_MODE, None, None, None);
        }
        if !parse {
            window_copy_add(core, pane, 0, |added| added.bytes(msg_bytes));
            return;
        }
        let mut buffer = Buffer::new();
        let printable = if bytes.is_empty() { bytes } else { terminated.as_slice() };
        buffer.append(printable);
        while let Some(line) = buffer.take_line_bytes(crate::runtime::BufferLineEnding::EVBUFFER_EOL_LF) {
            window_copy_add(core, pane, 1, |added| added.bytes(&line));
        }
        let remaining = buffer.as_bytes();
        if !remaining.is_empty() {
            window_copy_add(core, pane, 1, |added| added.bytes(remaining));
        }
    }

    /// Checks that the marked target still resolves to live registry objects.
    pub(crate) fn has_valid_mark(&self) -> bool {
        let marked = self
            .core
            .server_state()
            .marked_pane();
        marked.is_valid(self.core)
    }

    /// Matches a fully resolved target against the live server mark.
    pub(crate) fn is_marked(
        &self,
        session: Option<SessionKey>,
        winlink: Option<WinLinkKey>,
        pane: Option<PaneKey>,
    ) -> bool {
        if session.is_none() || winlink.is_none() || pane.is_none() {
            return false;
        }
        let marked = self
            .core
            .server_state()
            .marked_pane();
        marked.session_key() == session
            && marked.winlink_key() == winlink
            && marked.pane_key() == pane
            && marked.is_valid(self.core)
    }

    /// Iterates an accept-order snapshot, rechecking activity after each caller's effects.
    pub(crate) fn active_clients(&self) -> impl Iterator<Item = ClientKey> + 'a {
        let core = self.core;
        let keys = core.with_registry(|registry| registry.client_keys());
        keys.into_iter()
            .filter(move |key| {
                core.with_registry(|registry| {
                    registry
                        .active_client(*key)
                        .is_some()
                })
            })
    }

    /// Counts only live session attachments that are not marked unattached.
    pub(crate) fn attached_client_count(&self) -> usize {
        self.core
            .with_registry(|registry| {
                let clients = registry.client_keys();
                clients
                    .into_iter()
                    .filter(|&key| {
                        let client = registry
                            .client(key)
                            .expect("active client disappeared");
                        registry
                            .client_session(key)
                            .is_some()
                            && !client
                                .flags()
                                .contains(ClientFlags::UNATTACHED)
                    })
                    .count()
            })
    }

    /// Forgets a removed pane's mouse routing in every client without ending button drags.
    pub(crate) fn remove_pane(&self, pane: PaneId) {
        self.core
            .with_registry_mut(|registry| {
                for key in registry.client_keys() {
                    let client = registry
                        .client_mut(key)
                        .expect("active client disappeared");
                    client
                        .tty_mut()
                        .forget_mouse_pane(pane.get());
                }
            });
    }

    /// Builds a byte-preserving C-string message before borrowing the server log.
    pub(crate) fn add_message(&self, build: impl FnOnce(&mut ByteWriter)) {
        let mut text = build_bytes(build);
        text.truncate(c_string_bytes(&text).len());
        let text = BString::from(text);
        crate::log_debug!("message: {}", LogBytes(&text));
        let time = Timestamp::now();
        let limit = option_number(self.core, OptionOwner::Global, b"message-limit") as u32;
        self.core
            .server_state()
            .record_message(text, time, limit);
    }

    /// Returns retained messages in the order exposed by show-messages.
    pub(crate) fn messages_newest_first(&self) -> Vec<MessageEntry> {
        self.core
            .server_state()
            .messages_newest_first()
    }

    /// Removes a pane, or its entire window when it is the last pane, outside registry borrows.
    pub(crate) fn kill_pane(&self, key: PaneKey) {
        let core = self.core;
        let (window_key, pane_id, float_over_zoom, pane_count) = core.with_registry(|registry| {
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
            WindowResizes::new(core).recalculate_all(false);
            return;
        }
        core.windows()
            .push_zoom(window_key, false, float_over_zoom);
        self.remove_pane(pane_id);
        layout_close_pane(core, key);
        core.windows()
            .remove_pane(window_key, key);
        core.windows()
            .pop_zoom(window_key);
        self.redraw_window(window_key);
    }

    /// Pins the window while unlinking all its session references, retaining group and renumber rules.
    pub(crate) fn kill_window(&self, window: WindowKey, renumber: bool) {
        let core = self.core;
        core.windows()
            .retain_window(window, b"server_kill_window");
        let sessions = core.with_registry(|registry| ServerSessions::new(registry).keys());
        for session in sessions {
            if !core.with_registry(|registry| {
                registry
                    .session_records()
                    .has_window(session, window)
            }) {
                continue;
            }
            self.unzoom_window(window);
            loop {
                let link = core.with_registry(|registry| {
                    let session = registry.session(session)?;
                    registry
                        .winlinks()
                        .winlink_by_window(session.windows(), window)
                });
                let Some(link) = link else { break };
                if core
                    .sessions()
                    .detach(session, link)
                {
                    self.destroy_session_group(session);
                    break;
                }
                self.refresh_session_group(session, ClientFlags::ALL_REDRAW);
            }
            if renumber {
                self.renumber_session(session);
            }
        }
        WindowResizes::new(core).recalculate_all(false);
        core.windows()
            .release_window(window, b"server_kill_window");
    }

    /// Requests the close barrier before applying remain-on-exit or removing pane storage.
    pub(crate) fn destroy_pane(&self, pane: PaneKey, notify: bool) {
        window_pane_request_server_destroy(self.core, pane, notify);
    }

    /// Applies the exit notification and screen rules after this pane's endpoints have closed.
    pub(crate) fn destroy_pane_after_close(&self, key: PaneKey, notify: bool) {
        let core = self.core;
        let (window_key, width, height, status, flags) = core.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("closed pane disappeared");
            let grid = pane
                .base()
                .grid();
            (
                pane.window_key()
                    .expect("closed pane has no window"),
                grid.width(),
                grid.height(),
                pane.exit_status(),
                pane.flags(),
            )
        });
        if !flags.contains(PaneFlags::STATUSREADY) {
            return;
        }
        let owner = OptionOwner::Pane(key);
        let remain = match option_number(core, owner, b"remain-on-exit") {
            1 | 3 => true,
            2 | 4 => !(status & 0x7f == 0 && (status & 0xff00) >> 8 == 0),
            _ => false,
        };
        if remain && flags.contains(PaneFlags::STATUSDRAWN) {
            return;
        }
        if remain {
            let dead_time = jiff::Timestamp::now().as_second();
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .expect("closed pane disappeared");
                pane.mark_dead(dead_time);
            });
        }
        if notify {
            let mut payload = NotificationData::for_pane_key(core, key);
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
            Events::new(core).fire(notification);
        }
        if remain {
            let format = option_string(core, owner, b"remain-on-exit-format");
            if !format.is_empty() {
                let mut writer = ScreenWriter::start_moved(core, key);
                let last_row = height - 1;
                writer.scroll_region(0, last_row);
                writer.cursor_move(Some(0), Some(last_row), false);
                writer.linefeed(true, Colour::Default);
                let expanded = writer
                    .released(|| FormatTree::expand_single(core, None, &format, None, None, None, Some(key)));
                format_draw(&mut writer, &GRID_DEFAULT_CELL, width, &expanded, None, false);
                writer.finish();
            }
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .expect("remaining pane disappeared");
                pane.base_mut()
                    .remove_mode(ScreenMode::CURSOR);
                pane.insert_flags(PaneFlags::REDRAW);
            });
            return;
        }
        let (pane_id, float_over_zoom) = core.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("exited pane disappeared");
            (
                pane.id(),
                pane.flags()
                    .contains(PaneFlags::FLOATOVERZOOM),
            )
        });
        core.windows()
            .push_zoom(window_key, false, float_over_zoom);
        self.remove_pane(pane_id);
        layout_close_pane(core, key);
        core.windows()
            .remove_pane(window_key, key);
        let is_empty = core.with_registry(|registry| {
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
            core.windows()
                .pop_zoom(window_key);
            self.redraw_window(window_key);
        }
    }

    /// Redraws only when unzoom actually restored the layout.
    pub(crate) fn unzoom_window(&self, key: WindowKey) {
        if self
            .core
            .windows()
            .unzoom(key, true)
        {
            self.redraw_window(key);
        }
    }

    /// Records only targets that still resolve, retaining the nullable marked-pane contract.
    pub(crate) fn set_marked(
        &self,
        session: Option<SessionKey>,
        winlink: Option<WinLinkKey>,
        pane: Option<PaneKey>,
    ) {
        let marked = self
            .core
            .with_registry(|registry| {
                let mut marked = crate::command::cmd_find::FindState::default();
                marked.clear(crate::command::cmd_find::FindFlags::empty());
                marked.set_session(session.and_then(|key| registry.session(key)));
                let winlink = winlink.and_then(|key| registry.winlink(key));
                marked.set_winlink(winlink);
                if let Some(winlink) = winlink {
                    marked.set_window(
                        winlink
                            .window_key()
                            .and_then(|key| registry.window_storage(key)),
                    );
                }
                marked.set_pane(pane.and_then(|key| registry.pane(key)));
                marked
            });
        self.core
            .with_server_state(|state| state.update_marked_pane(|target| *target = marked));
    }

    /// Requests a full redraw for clients attached to this session.
    pub(crate) fn redraw_session(&self, session: SessionKey) {
        self.refresh_session(session, ClientFlags::ALL_REDRAW);
    }

    /// Requests a full redraw for clients attached to any member of this group.
    pub(crate) fn redraw_session_group(&self, session: SessionKey) {
        self.refresh_session_group(session, ClientFlags::ALL_REDRAW);
    }

    /// Requests status refresh without redrawing pane contents.
    pub(crate) fn status_session(&self, session: SessionKey) {
        self.refresh_session(session, ClientFlags::REDRAW_STATUS);
    }

    /// Requests status refresh for every member of this group.
    pub(crate) fn status_session_group(&self, session: SessionKey) {
        self.refresh_session_group(session, ClientFlags::REDRAW_STATUS);
    }

    /// Requests a full redraw only where the window is currently displayed.
    pub(crate) fn redraw_window(&self, window: WindowKey) {
        self.refresh_window(window, ClientFlags::ALL_REDRAW);
    }

    /// Requests menu refresh only where the window is currently displayed.
    pub(crate) fn redraw_window_menu(&self, window: WindowKey) {
        self.refresh_window(window, ClientFlags::REDRAW_MENU);
    }

    /// Requests border refresh only where the window is currently displayed.
    pub(crate) fn redraw_window_borders(&self, window: WindowKey) {
        self.refresh_window(window, ClientFlags::REDRAW_BORDERS);
    }

    fn refresh_clients(&self, clients: Vec<ClientKey>, flags: ClientFlags) {
        // The selection borrow ends before applying each update, so future redraw callbacks may re-enter.
        for key in clients {
            self.core
                .with_registry_mut(|registry| {
                    if registry
                        .active_client(key)
                        .is_some()
                    {
                        registry
                            .client_mut(key)
                            .expect("active client disappeared")
                            .request_redraw_of(flags);
                    }
                });
        }
    }

    /// Marks the active clients of one session for refresh.
    pub(crate) fn refresh_session(&self, session: SessionKey, flags: ClientFlags) {
        let clients = self
            .core
            .with_registry(|registry| ServerSessions::new(registry).clients(session));
        self.refresh_clients(clients, flags);
    }

    /// Marks clients of every group member for refresh.
    pub(crate) fn refresh_session_group(&self, session: SessionKey, flags: ClientFlags) {
        let clients = self
            .core
            .with_registry(|registry| {
                let sessions = ServerSessions::new(registry);
                let mut clients = Vec::new();
                for member in sessions.group_keys(session) {
                    clients.extend(sessions.clients(member));
                }
                clients
            });
        self.refresh_clients(clients, flags);
    }

    /// Marks only clients currently displaying the window for refresh.
    pub(crate) fn refresh_window(&self, window: WindowKey, flags: ClientFlags) {
        let clients = self
            .core
            .with_registry(|registry| {
                let mut clients = registry.client_keys();
                clients.retain(|&key| {
                    registry
                        .client_current_window(key)
                        .is_some_and(|current| current.key() == Some(window))
                });
                clients
            });
        self.refresh_clients(clients, flags);
    }

    /// Refreshes status in every containing session, even when another window is selected.
    pub(crate) fn status_window(&self, window: WindowKey) {
        let clients = self
            .core
            .with_registry(|registry| {
                let sessions = ServerSessions::new(registry);
                let mut clients = Vec::new();
                for session in sessions.keys() {
                    if registry
                        .session_records()
                        .has_window(session, window)
                    {
                        clients.extend(sessions.clients(session));
                    }
                }
                clients
            });
        self.refresh_clients(clients, ClientFlags::REDRAW_STATUS);
    }

    /// Stops eligible client terminals before queuing their configured lock commands.
    pub(crate) fn lock_clients(&self, clients: Vec<ClientKey>) {
        for key in clients {
            let session = self
                .core
                .with_registry(|registry| {
                    let client = registry.active_client(key)?;
                    if client
                        .flags()
                        .intersects(ClientFlags::CONTROL | ClientFlags::SUSPENDED)
                    {
                        return None;
                    }
                    client.session_key()
                });
            let Some(session) = session else { continue };
            let command = option_string(self.core, OptionOwner::Session(session), b"lock-command");
            if command.is_empty() || command.len() + 1 > MAX_IMSGSIZE as usize - WIRE_HEADER_LEN {
                continue;
            }
            TtyClient::new(self.core, key).stop();
            self.core
                .with_registry_mut(|registry| {
                    let client = registry
                        .client_mut(key)
                        .expect("locked client disappeared");
                    let mut command = command.to_vec();
                    command.push(0);
                    client
                        .tty_mut()
                        .native_mut()
                        .defer_lock(command);
                });
        }
    }

    /// Locks every attached active client, in client order.
    pub(crate) fn lock(&self) {
        let clients = self
            .core
            .with_registry(|registry| {
                let mut clients = registry.client_keys();
                clients.retain(|&key| {
                    registry
                        .client(key)
                        .expect("active client disappeared")
                        .session_key()
                        .is_some()
                });
                clients
            });
        self.lock_clients(clients);
    }

    /// Locks the active clients attached to one session.
    pub(crate) fn lock_session(&self, session: SessionKey) {
        let clients = self
            .core
            .with_registry(|registry| ServerSessions::new(registry).clients(session));
        self.lock_clients(clients);
    }

    /// Locks one registered client.
    pub(crate) fn lock_client(&self, client: ClientKey) {
        self.lock_clients(vec![client]);
    }

    /// Requests terminal suspension only for an attached client.
    pub(crate) fn suspend_client(&self, key: ClientKey) {
        let eligible = self
            .core
            .with_registry(|registry| {
                let client = registry
                    .client(key)
                    .expect("suspended client disappeared");
                registry
                    .client_session(key)
                    .is_some()
                    && !client
                        .flags()
                        .contains(ClientFlags::UNATTACHED)
            });
        if !eligible {
            return;
        }
        TtyClient::new(self.core, key).stop();
    }

    /// Retains the session name and attachment until the client's exit path completes.
    pub(crate) fn detach_client(&self, key: ClientKey, message_type: MessageType) {
        self.core
            .with_registry_mut(|registry| {
                let client = registry
                    .client(key)
                    .expect("detached client disappeared");
                if client
                    .flags()
                    .intersects(ClientFlags::NO_DETACH)
                {
                    return;
                }
                let Some(session) = registry.client_session(key) else {
                    return;
                };
                let name = BString::from(session.name());
                let client = registry
                    .client_mut(key)
                    .expect("detached client disappeared");
                client.request_detach(message_type, name);
            });
    }

    /// Renumbers all indexed sessions according to their options.
    pub(crate) fn renumber_all(&self) {
        let sessions = self
            .core
            .with_registry(|registry| ServerSessions::new(registry).keys());
        for session in sessions {
            self.renumber_session(session);
        }
    }

    /// Detaches a link before destroying an empty group or refreshing its remaining clients.
    pub(crate) fn unlink_window(&self, session: SessionKey, link: WinLinkKey) {
        if self
            .core
            .sessions()
            .detach(session, link)
        {
            self.destroy_session_group(session);
        } else {
            self.redraw_session_group(session);
        }
    }

    /// Links a window while preserving grouped-session, replacement and selection rules.
    pub(crate) fn link_window(
        &self,
        source: SessionKey,
        source_link: WinLinkKey,
        destination: SessionKey,
        destination_index: Option<i32>,
        kill_existing: bool,
        mut select: bool,
    ) -> Result<(), BString> {
        let core = self.core;
        let (source_window, source_group, destination_group) = core.with_registry(|registry| {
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
            return Err(link_window_error(|message| message.bytes(b"sessions are grouped")));
        }
        if let Some(index) = destination_index {
            let existing = core.with_registry(|registry| {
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
            if let Some((existing, window)) = existing {
                if window == Some(source_window) {
                    return Err(link_window_error(|message| {
                        message.write_fmt(format_args!("same index: {index}"))
                    }));
                }
                if kill_existing {
                    let payload = NotificationData::for_winlink_key(core, existing);
                    Events::new(core).fire(Notification::WindowUnlinked(payload));
                    core.with_registry_mut(|registry| {
                        registry
                            .winlink_mut(existing)
                            .expect("unlinked link disappeared")
                            .clear_alerts();
                        registry
                            .winlinks_mut()
                            .remove_history(destination, existing);
                    });
                    core.windows()
                        .remove_link(existing, None);
                    core.with_registry_mut(|registry| {
                        let session = registry
                            .session_mut(destination)
                            .expect("destination session disappeared");
                        if session.current_key() == Some(existing) {
                            select = true;
                            session.assign_current(None);
                        }
                    });
                }
            }
        }
        let destination_index = match destination_index {
            Some(index) => index,
            None => (-1 - option_number(core, OptionOwner::Session(destination), b"base-index")) as i32,
        };
        let destination_link = core
            .sessions()
            .attach(destination, source_window, destination_index)
            .map_err(|error| link_window_error(|message| message.write_fmt(format_args!("{error}"))))?;
        if core
            .with_server_state(ServerState::marked_pane)
            .winlink_key()
            == Some(source_link)
        {
            core.with_registry(|registry| {
                core.with_server_state(|state| {
                    state.update_marked_pane(|marked| {
                        marked.set_winlink(registry.winlink(destination_link));
                    })
                });
            });
        }
        if select {
            let index = core.with_registry(|registry| {
                registry
                    .winlink(destination_link)
                    .expect("attached link disappeared")
                    .index()
            });
            core.sessions()
                .select(destination, index);
        }
        self.refresh_session_group(destination, ClientFlags::ALL_REDRAW);
        Ok(())
    }

    /// Renumbers each group member when the session option enables it.
    pub(crate) fn renumber_session(&self, session: SessionKey) {
        if option_number(self.core, OptionOwner::Session(session), b"renumber-windows") == 0 {
            return;
        }
        let members = self
            .core
            .with_registry(|registry| ServerSessions::new(registry).group_keys(session));
        for key in members {
            if self
                .core
                .with_registry(|registry| {
                    registry
                        .session(key)
                        .is_some()
                })
            {
                self.core
                    .sessions()
                    .renumber_windows(key);
            }
        }
    }

    /// Moves clients before destroying each member of the selected group.
    pub(crate) fn destroy_session_group(&self, session: SessionKey) {
        let members = self
            .core
            .with_registry(|registry| ServerSessions::new(registry).group_keys(session));
        for key in members {
            self.move_session_clients(key);
            self.core
                .sessions()
                .destroy(key, true, "server_destroy_session_group");
        }
    }

    fn replacement_session(&self, excluded: SessionKey, detached_only: bool) -> Option<SessionKey> {
        self.core
            .with_registry(|registry| {
                let mut best = None;
                for key in ServerSessions::new(registry).keys() {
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
            })
    }

    /// Applies detach-on-destroy and commits client selection before reentrant attachment callbacks.
    pub(crate) fn move_session_clients(&self, session: SessionKey) {
        let detach = option_number(self.core, OptionOwner::Session(session), b"detach-on-destroy");
        let replacement = match detach {
            0 => self.replacement_session(session, false),
            2 => self.replacement_session(session, true),
            3 | 4 => self
                .core
                .with_registry(|registry| {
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
        let clients = self
            .core
            .with_registry(|registry| ServerSessions::new(registry).clients(session));
        for key in clients {
            let next = self
                .core
                .with_registry_mut(|registry| {
                    registry.active_client(key)?;
                    let client = registry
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
            ClientView::new(self.core, key).set_session(next);
            if next.is_none() {
                self.core
                    .with_registry_mut(|registry| {
                        registry
                            .client_mut(key)
                            .expect("moved client disappeared")
                            .request_exit()
                    });
            }
        }
        WindowResizes::new(self.core).recalculate_all(false);
    }

    /// Destroys unattached sessions according to their group-sensitive option.
    pub(crate) fn check_unattached(&self) {
        let sessions = self
            .core
            .with_registry(|registry| ServerSessions::new(registry).keys());
        for key in sessions {
            let detached = self
                .core
                .with_registry(|registry| {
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
            let destroy = match option_number(self.core, OptionOwner::Session(key), b"destroy-unattached") {
                0 => false,
                mode @ (2 | 3) => {
                    let count = self
                        .core
                        .with_registry(|registry| {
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
                self.core
                    .sessions()
                    .destroy(key, true, "server_check_unattached");
            }
        }
    }
}

fn link_window_error(build: impl FnOnce(&mut ByteWriter)) -> BString {
    BString::from(build_bytes(build))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::server_client::test_support;
    use crate::mux::WindowId;
    use crate::mux::session::SessionTime;
    use crate::mux::session::fixtures::register_session;
    use crate::mux::window::test_support::window_empty;

    /// An indexed session with no windows, owned by this test root.
    fn session_fixture(core: &CoreState, id: u32, name: &[u8]) -> SessionKey {
        let key = register_session(core, id, name, 0);
        core.with_registry_mut(|registry| assert_eq!(registry.index_session(key), None));
        key
    }

    mod remain_on_exit {
        use super::*;

        /// Given a pane retained on exit, when close handling repeats, then the first dead time stays fixed.
        #[test]
        fn remaining_pane_is_marked_once_and_loses_its_cursor() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let (_, key, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.record_exit_status(7 << 8);
                pane.options_mut()
                    .set_number(b"remain-on-exit", 1);
                pane.options_mut()
                    .set_string(b"remain-on-exit-format", b"", false);
            });
            let actions = ServerActions::new(&core);

            // When
            actions.destroy_pane_after_close(key, false);
            let dead_time = core.with_registry(|registry| {
                registry
                    .pane(key)
                    .unwrap()
                    .dead_time()
            });
            actions.destroy_pane_after_close(key, false);

            // Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .unwrap();
                assert!(dead_time.is_some(), "pane was not marked dead");
                assert_eq!(pane.dead_time(), dead_time, "repeated close reset the dead time");
                assert!(
                    pane.flags()
                        .contains(PaneFlags::STATUSDRAWN | PaneFlags::REDRAW),
                    "remaining pane flags {:?}",
                    pane.flags()
                );
                assert!(
                    !pane
                        .base()
                        .mode()
                        .contains(ScreenMode::CURSOR),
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
            let core = crate::app::core::test_support::test_core();
            let first = session_fixture(&core, 0, b"first");
            let second = session_fixture(&core, 1, b"second");
            let windows = core.with_registry_mut(|registry| {
                [0, 1].map(|_| {
                    let key = registry.insert_window(Box::new(window_empty()));
                    registry
                        .window_mut(key)
                        .unwrap()
                        .bind(WindowId::new(0), key);
                    key
                })
            });
            for (session, index, window, current) in
                [(first, 0, windows[0], true), (second, 0, windows[0], false), (second, 1, windows[1], true)]
            {
                core.with_registry_mut(|registry| {
                    let link = registry
                        .winlinks_mut()
                        .add_winlink(session, index)
                        .expect("link fixture");
                    registry
                        .winlink_mut(link)
                        .unwrap()
                        .link_window(window);
                    registry
                        .window_mut(window)
                        .unwrap()
                        .add_winlink_key(link);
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
                    test_support::register_test_client_with_flags_and_session(
                        &core,
                        b"refresh",
                        ClientFlags::empty(),
                        session,
                    )
                })
                .collect();
            core.with_registry_mut(|registry| assert!(registry.detach_client(clients[3])));
            let target = windows[0];
            let actions = ServerActions::new(&core);
            // When
            actions.refresh_window(target, ClientFlags::REDRAW_BORDERS);
            actions.status_window(target);
            actions.refresh_session_group(first, ClientFlags::REDRAW_MENU);
            // Then
            core.with_registry(|registry| {
                let flags: Vec<_> = clients
                    .iter()
                    .map(|&key| {
                        registry
                            .client(key)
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
            let core = crate::app::core::test_support::test_core();
            let excluded = session_fixture(&core, 0, b"excluded");
            let first = session_fixture(&core, 1, b"alpha");
            let second = session_fixture(&core, 2, b"beta");
            core.with_registry_mut(|registry| {
                for key in [first, second] {
                    registry
                        .session_mut(key)
                        .unwrap()
                        .touch_activity(SessionTime::new(10, 1_000).unwrap());
                }
                registry
                    .session_mut(first)
                    .unwrap()
                    .note_attached_client();
            });
            let actions = ServerActions::new(&core);
            // When / Then
            assert_eq!(actions.replacement_session(excluded, false), Some(first));
            assert_eq!(actions.replacement_session(excluded, true), Some(second));
            core.with_registry_mut(|registry| {
                registry
                    .session_mut(second)
                    .unwrap()
                    .touch_activity(SessionTime::new(10, 2_000).unwrap())
            });
            assert_eq!(actions.replacement_session(excluded, false), Some(second));
        }

        /// Given only the excluded session, when choosing a replacement, then there is no destination.
        #[test]
        fn excluded_session_is_never_its_own_replacement() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let excluded = session_fixture(&core, 0, b"only");
            let actions = ServerActions::new(&core);
            // When / Then
            assert_eq!(actions.replacement_session(excluded, false), None, "excluded {excluded:?}");
            assert_eq!(actions.replacement_session(excluded, true), None, "excluded {excluded:?}");
        }
    }

    mod linking {
        use super::*;

        /// Given a destination already holding the source window, when linking at that index, then it is rejected.
        #[test]
        fn the_same_index_error_does_not_replace_the_link() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = session_fixture(&core, 0, b"linked");
            let link = core.with_registry_mut(|registry| {
                let window = registry.insert_window(Box::new(window_empty()));
                registry
                    .window_mut(window)
                    .unwrap()
                    .bind(WindowId::new(0), window);
                let link = registry
                    .winlinks_mut()
                    .add_winlink(session, 3)
                    .expect("link fixture");
                registry
                    .winlink_mut(link)
                    .unwrap()
                    .link_window(window);
                link
            });
            // When
            let result = ServerActions::new(&core).link_window(session, link, session, Some(3), true, true);
            // Then
            assert_eq!(result, Err(BString::from("same index: 3")), "same-window replacement");
            core.with_registry(|registry| {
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
