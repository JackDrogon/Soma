#![allow(unsafe_code)]

use crate::app::core::CoreState;
use crate::app::server::ServerState;
use crate::app::server_client::server_client_remove_pane;
use crate::app::server_client::{ClientFlags, ClientView, request_client_detach};
use crate::app::server_sessions::ServerSessions;
use crate::app::tmux::sig2name;
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
use crate::events::{Events, Notification, NotificationData};
use crate::format::{FormatTree, draw::format_draw};
use crate::ipc::codec::{MAX_IMSGSIZE, WIRE_HEADER_LEN};
use crate::mux::layout::layout_close_pane;
use crate::mux::model::{ClientKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::mux::resize::recalculate_sizes;
use crate::mux::window::{
    PaneFlags, PaneLifecycleResult, window_add_ref, window_pane_request_server_destroy, window_pop_zoom,
    window_push_zoom, window_remove_pane, window_remove_ref, window_unzoom, winlink_remove,
};
use crate::platform::bytes::{ByteWriter, try_build_bytes};
use crate::process::proc::MessageType;
use crate::terminal::colour::Colour;
use crate::terminal::grid::grid_default_cell;
use crate::terminal::screen::ScreenMode;
use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::tty::TtyClient;
use bstr::BString;
use nix::errno::Errno;
use std::ptr;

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
                pane.id,
                pane.flags
                    .contains(PaneFlags::FLOATOVERZOOM),
                window.count_panes(registry, true),
            )
        });
        if pane_count == 1 {
            self.kill_window(window_key, true);
            recalculate_sizes(core);
            return;
        }
        window_push_zoom(core, window_key, false, float_over_zoom);
        server_client_remove_pane(core, pane_id);
        layout_close_pane(core, key);
        window_remove_pane(core, window_key, key);
        window_pop_zoom(core, window_key);
        self.redraw_window(window_key);
    }

    /// Pins the window while unlinking all its session references, retaining group and renumber rules.
    pub(crate) fn kill_window(&self, window: WindowKey, renumber: bool) {
        let core = self.core;
        window_add_ref(core, window, b"server_kill_window");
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
                        .winlink_by_window(&session.windows, window)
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
        recalculate_sizes(core);
        window_remove_ref(core, window, b"server_kill_window");
    }

    /// Requests the close barrier before applying remain-on-exit or removing pane storage.
    pub(crate) fn destroy_pane(&self, pane: PaneKey, notify: bool) {
        match window_pane_request_server_destroy(self.core, pane, notify) {
            PaneLifecycleResult::Ready => self.destroy_pane_after_close(pane, notify),
            PaneLifecycleResult::Pending | PaneLifecycleResult::Busy => {}
        }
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
                grid.width,
                grid.height,
                pane.status,
                pane.flags,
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
            let dead_time = crate::mux::session::SessionTime::now().tv_sec;
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .expect("closed pane disappeared");
                pane.flags
                    .insert(PaneFlags::STATUSDRAWN);
                pane.dead_time = Some(dead_time);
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
        // SAFETY: the close barrier retains registered pane/window boxes until deferred reclaim.
        // Legacy screen/zoom/removal adapters are called only after registry borrows end.
        unsafe {
            let pane_pointer = core.with_registry_mut(|registry| {
                ptr::from_mut(
                    registry
                        .pane_mut(key)
                        .expect("closed pane disappeared"),
                )
            });
            if remain {
                let format = option_string(core, owner, b"remain-on-exit-format");
                if !format.is_empty() {
                    let pane = &mut *pane_pointer;
                    let mut writer = ScreenWriter::start_pane(core, key, &mut pane.base);
                    let last_row = height - 1;
                    writer.scroll_region(0, last_row);
                    writer.cursor_move(Some(0), Some(last_row), false);
                    writer.linefeed(true, Colour::Default);
                    let expanded = FormatTree::expand_single(core, None, &format, None, None, None, Some(key));
                    format_draw(&mut writer, &grid_default_cell, width, &expanded, None, false);
                    writer.finish();
                }
                core.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(key)
                        .expect("remaining pane disappeared");
                    pane.base_mut()
                        .mode
                        .remove(ScreenMode::CURSOR);
                    pane.flags
                        .insert(PaneFlags::REDRAW);
                });
                return;
            }
            let float_over_zoom = core.with_registry(|registry| {
                registry
                    .pane(key)
                    .expect("exited pane disappeared")
                    .flags
                    .contains(PaneFlags::FLOATOVERZOOM)
            });
            window_push_zoom(core, window_key, false, float_over_zoom);
            server_client_remove_pane(core, (&*pane_pointer).id);
            layout_close_pane(core, key);
            window_remove_pane(core, window_key, key);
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
                window_pop_zoom(core, window_key);
                self.redraw_window(window_key);
            }
        }
    }

    /// Redraws only when unzoom actually restored the layout.
    pub(crate) fn unzoom_window(&self, key: WindowKey) {
        if window_unzoom(self.core, key, true) {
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
                crate::command::cmd_find::cmd_find_clear_state(
                    &mut marked,
                    crate::command::cmd_find::FindFlags::empty(),
                );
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
                            .flags
                            .insert(flags);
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
                        .is_some_and(|current| current.key == Some(window))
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
                        .flags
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
                        .tty
                        .native
                        .pending_lock = Some(command);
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
                        .flags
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
                    .flags
                    .intersects(ClientFlags::NO_DETACH)
                {
                    return;
                }
                let Some(session) = registry.client_session(key) else {
                    return;
                };
                let name = session
                    .name
                    .clone();
                let client = registry
                    .client_mut(key)
                    .expect("detached client disappeared");
                request_client_detach(client, message_type, name);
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
                            .flags &= !crate::app::server_fn::WINLINK_ALERTFLAGS;
                        registry
                            .winlinks_mut()
                            .remove_history(destination, existing);
                    });
                    winlink_remove(core, existing, None);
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
                    .idx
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
                    if key == excluded || (detached_only && candidate.attached != 0) {
                        continue;
                    }
                    let newer = match best {
                        Some((_, activity)) => candidate.activity_time > activity,
                        None => true,
                    };
                    if newer {
                        best = Some((key, candidate.activity_time));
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
                            .flags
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
                            .flags
                            .insert(ClientFlags::EXIT)
                    });
            }
        }
        recalculate_sizes(self.core);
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
                            .attached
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
    let message = match try_build_bytes(build) {
        Ok(message) => message,
        Err(_) => crate::fatal!(Errno::ENOMEM, "xvasprintf"),
    };
    BString::from(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::server_client::Client;
    use crate::mux::session::SessionTime;
    use crate::mux::session::fixtures::register_session;
    use crate::mux::window::{WinLink, window_empty};

    /// An indexed session with no windows, owned by this test root.
    fn session_fixture(core: &CoreState, id: u32, name: &[u8]) -> SessionKey {
        let key = register_session(core, id, name, 0);
        core.with_registry_mut(|registry| assert_eq!(registry.index_session(key), None));
        key
    }

    mod refresh {
        use super::*;

        /// Given a shared window, when refreshed, then redraw follows selection but status follows membership.
        #[test]
        fn redraw_selects_current_windows_but_status_selects_every_containing_session() {
            // Given
            let core = crate::app::core::test_core();
            let first = session_fixture(&core, 0, b"first");
            let second = session_fixture(&core, 1, b"second");
            let (target, clients) = core.with_registry_mut(|registry| {
                let mut windows = Vec::with_capacity(2);
                for _ in 0..2 {
                    let key = registry
                        .try_insert_window(Box::new(window_empty()))
                        .unwrap_or_else(|_| panic!("window fixture"));
                    registry
                        .window_mut(key)
                        .unwrap()
                        .key = Some(key);
                    windows.push(key);
                }
                for (session, index, window, current) in
                    [(first, 0, windows[0], true), (second, 0, windows[0], false), (second, 1, windows[1], true)]
                {
                    let link = Box::new(WinLink {
                        idx: index,
                        model: core.handle(),
                        key: None,
                        session,
                        window_key: Some(window),
                        flags: 0,
                    });
                    let key = registry
                        .try_insert_winlink(link)
                        .unwrap_or_else(|_| panic!("link fixture"));
                    registry
                        .winlink_mut(key)
                        .unwrap()
                        .key = Some(key);
                    registry
                        .window_mut(window)
                        .unwrap()
                        .winlinks
                        .push(key);
                    let owner = registry
                        .session_mut(session)
                        .unwrap();
                    owner
                        .windows
                        .insert(index, key);
                    if current {
                        owner.curw = Some(key);
                    }
                }
                let mut clients = Vec::with_capacity(4);
                for session in [Some(first), Some(second), None, Some(first)] {
                    let mut client = Box::new(Client::empty());
                    client.set_session(session.and_then(|key| registry.session(key)));
                    let key = registry
                        .try_insert_client(client)
                        .unwrap_or_else(|_| panic!("client fixture"));
                    clients.push(key);
                }
                registry.detach_client(clients[3]);
                (windows[0], clients)
            });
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
                            .flags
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
            let core = crate::app::core::test_core();
            let excluded = session_fixture(&core, 0, b"excluded");
            let first = session_fixture(&core, 1, b"alpha");
            let second = session_fixture(&core, 2, b"beta");
            core.with_registry_mut(|registry| {
                for key in [first, second] {
                    registry
                        .session_mut(key)
                        .unwrap()
                        .activity_time = SessionTime {
                        tv_sec: 10,
                        tv_usec: 1,
                    };
                }
                registry
                    .session_mut(first)
                    .unwrap()
                    .attached = 1;
            });
            let actions = ServerActions::new(&core);
            // When / Then
            assert_eq!(actions.replacement_session(excluded, false), Some(first));
            assert_eq!(actions.replacement_session(excluded, true), Some(second));
            core.with_registry_mut(|registry| {
                registry
                    .session_mut(second)
                    .unwrap()
                    .activity_time
                    .tv_usec = 2
            });
            assert_eq!(actions.replacement_session(excluded, false), Some(second));
        }

        /// Given only the excluded session, when choosing a replacement, then there is no destination.
        #[test]
        fn excluded_session_is_never_its_own_replacement() {
            // Given
            let core = crate::app::core::test_core();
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
            let core = crate::app::core::test_core();
            let session = session_fixture(&core, 0, b"linked");
            let link = core.with_registry_mut(|registry| {
                let window = registry
                    .try_insert_window(Box::new(window_empty()))
                    .unwrap_or_else(|_| panic!("window fixture"));
                registry
                    .window_mut(window)
                    .unwrap()
                    .key = Some(window);
                let link = registry
                    .try_insert_winlink(Box::new(WinLink {
                        idx: 3,
                        model: core.handle(),
                        key: None,
                        session,
                        window_key: Some(window),
                        flags: 0,
                    }))
                    .unwrap_or_else(|_| panic!("link fixture"));
                registry
                    .winlink_mut(link)
                    .unwrap()
                    .key = Some(link);
                registry
                    .session_mut(session)
                    .unwrap()
                    .windows
                    .insert(3, link);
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
