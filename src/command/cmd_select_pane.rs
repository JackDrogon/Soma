use crate::app::core::CoreState;
use crate::app::server::marked_pane_state;
use crate::app::server::{server_check_marked, server_clear_marked, server_is_marked};
use crate::app::server_actions::ServerActions;
pub use crate::command::cmd_find::FindState;
use std::ptr;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::config::options::{OptionOwner, string as option_string};
use crate::format::format_single_from_target;

use crate::mux::model::{PaneKey, WindowKey};
use crate::mux::window::PaneFlags;
use crate::mux::window::{
    Direction, window_pane_adjacent, window_pop_zoom, window_push_zoom, window_redraw_active_switch,
    window_set_active_pane,
};

use crate::events::{Notification, NotificationData};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static cmd_select_pane_entry: CommandEntry = CommandEntry {
    name: c"select-pane",
    alias: Some(c"selectp"),
    args: ArgumentParseSpec {
        template: c"DdegLlMmP:RT:t:UZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-DdeLlMmRUZ] [-T title] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_select_pane_exec,
};
pub static cmd_last_pane_entry: CommandEntry = CommandEntry {
    name: c"last-pane",
    alias: Some(c"lastp"),
    args: ArgumentParseSpec {
        template: c"det:Z",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-deZ] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_select_pane_exec,
};
/// Client redraws caused by changing the active pane of one window.
struct PaneSelection<'a> {
    core: &'a CoreState,
    window: WindowKey,
}

impl PaneSelection<'_> {
    fn set_input(&self, key: PaneKey, enabled: bool) {
        let window = self
            .core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .expect("input pane is registered");
                pane.flags
                    .set(PaneFlags::INPUTOFF, !enabled);
                pane.window_key()
                    .expect("input pane has a window")
            });
        ServerActions::new(self.core).redraw_window_borders(window);
        ServerActions::new(self.core).status_window(window);
    }

    fn visible(&self, key: PaneKey) -> bool {
        self.core
            .with_registry(|registry| {
                let window = registry
                    .window(self.window)
                    .expect("selected window is registered");
                let pane = registry
                    .pane(key)
                    .expect("selected pane is registered");
                window
                    .modal_key()
                    .is_some_and(|modal| modal != key)
                    || pane.is_visible(window)
            })
    }

    fn redraw(&self) {
        use crate::app::server_client::ClientFlags;

        let clients = self
            .core
            .with_registry(|registry| {
                let window = registry
                    .window(self.window)
                    .expect("selected window is registered");
                let mut clients = Vec::new();
                for key in registry.client_keys() {
                    let client = registry
                        .client(key)
                        .expect("client snapshot is registered");
                    let Some(session) = client.session_key() else { continue };
                    if client
                        .flags
                        .contains(ClientFlags::CONTROL)
                    {
                        continue;
                    }
                    let current = registry
                        .client_current_window(key)
                        .expect("attached client has a window");
                    clients.push((
                        key,
                        current.key == Some(self.window),
                        registry
                            .session_records()
                            .has_window(session, self.window),
                        client
                            .tty
                            .width
                            < window.sx,
                        client
                            .tty
                            .height,
                        window.sy,
                    ));
                }
                clients
            });
        for (key, is_current, is_linked, narrower, height, window_height) in clients {
            let full_redraw = is_current
                && (narrower
                    || height.saturating_sub(
                        self.core
                            .status_line()
                            .line_size(key),
                    ) < window_height);
            // Status geometry is resolved before committing flags, so no client borrow crosses a registry lookup.
            self.core
                .with_registry_mut(|registry| {
                    let Some(client) = registry.client_mut(key) else { return };
                    if full_redraw {
                        client.request_redraw();
                        return;
                    }
                    if is_current {
                        client
                            .flags
                            .insert(ClientFlags::REDRAW_BORDERS);
                    }
                    if is_linked {
                        client
                            .flags
                            .insert(ClientFlags::REDRAW_STATUS);
                    }
                });
        }
    }
}

fn cmd_select_pane_marked_pane(command: &Command, ctx: &CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let target = ctx.target();
    let pane_key = target
        .pane_key()
        .expect("marked target has a pane");
    let window_key = target
        .window_key()
        .expect("marked target has a window");
    let visible = core.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("marked pane is registered");
        let window = registry
            .window(window_key)
            .expect("marked window is registered");
        pane.is_visible(window)
    });
    if arguments.flag_count(b'm') != 0 && !visible {
        return Ok(CmdFlow::Normal);
    }
    let previous = if server_check_marked(core) != 0 {
        marked_pane_state(core).pane_key()
    } else {
        None
    };
    if arguments.flag_count(b'M') != 0
        || server_is_marked(core, target.session_key(), target.winlink_key(), Some(pane_key)) != 0
    {
        server_clear_marked(core);
    } else {
        ServerActions::new(core).set_marked(target.session_key(), target.winlink_key(), Some(pane_key));
    }
    let marked = marked_pane_state(core).pane_key();
    let changed = marked
        .or(previous)
        .unwrap_or(pane_key);
    let mut event_target = FindState::default();
    event_target.fill_from_pane(core, changed, FindFlags::empty());
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, &event_target);
    payload.set_pane_key(core, b"pane", changed);
    if let Some(marked) = marked {
        payload.set_pane_key(core, b"new_pane", marked);
    }
    let changed_window = core.with_registry(|registry| {
        let pane = registry
            .pane(changed)
            .expect("changed pane is registered");
        pane.window_key()
            .expect("changed pane has a window")
    });
    payload.set_window_key(core, b"window", changed_window);
    if let Some(previous) = previous {
        payload.set_pane_key(core, b"old_pane", previous);
    }
    payload.set_int(b"marked", i32::from(marked.is_some()));
    core.events()
        .fire(Notification::MarkedPaneChanged(payload));

    for changed in [previous, marked]
        .into_iter()
        .flatten()
    {
        let window = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(changed)
                .expect("changed pane is registered");
            pane.flags
                .insert(
                    crate::mux::window::PaneFlags::REDRAW
                        | crate::mux::window::PaneFlags::STYLECHANGED
                        | crate::mux::window::PaneFlags::THEMECHANGED,
                );
            pane.window_key()
                .expect("changed pane has a window")
        });
        ServerActions::new(core).redraw_window_borders(window);
        ServerActions::new(core).status_window(window);
    }
    let floating = core.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("selected pane is registered");
        let window = registry
            .window(window_key)
            .expect("selected window is registered");
        pane.is_floating(&window.layout)
    });
    if floating {
        window_redraw_active_switch(core, window_key, pane_key);
        window_set_active_pane(core, window_key, pane_key, true);
    }
    Ok(CmdFlow::Normal)
}
fn cmd_select_pane_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let target = ctx.target();
    let window = target
        .window_key()
        .expect("resolved target has a window");
    let winlink = target
        .winlink_key()
        .expect("resolved target has a winlink");
    let mut pane = target
        .pane_key()
        .expect("resolved target has a pane");
    let selection = PaneSelection {
        core,
        window,
    };
    let zoom = arguments.flag_count(b'Z') != 0;
    if ptr::eq(command.entry(), &cmd_last_pane_entry) || arguments.flag_count(b'l') != 0 {
        let last = core.with_registry(|registry| {
            let window = registry
                .window(window)
                .expect("selected window is registered");
            let mut last = window
                .history_keys()
                .next();
            if last.is_none() && window.count_panes(registry, true) == 2 {
                let active = window
                    .active_key()
                    .expect("selected window has an active pane");
                last = match window.ordered_pane_neighbor(&window.panes, active, false) {
                    Some(key) => Some(key),
                    None => window.ordered_pane_neighbor(&window.panes, active, true),
                };
            }
            last.filter(|&key| {
                registry
                    .pane(key)
                    .is_some()
            })
        });
        let Some(last) = last else {
            ctx.error_fmt(|message| message.bytes(b"no last pane"));
            return Err(CmdError);
        };
        if arguments.flag_count(b'e') != 0 || arguments.flag_count(b'd') != 0 {
            selection.set_input(last, arguments.flag_count(b'e') != 0);
            return Ok(CmdFlow::Normal);
        }
        let visible = selection.visible(last);
        if !visible && window_push_zoom(core, window, false, zoom) {
            ServerActions::new(core).redraw_window(window);
        }
        window_redraw_active_switch(core, window, last);
        if window_set_active_pane(core, window, last, true) {
            let mut current = ctx.current_target();
            current.fill_from_winlink(core, winlink, FindFlags::empty());
            ctx.set_current_target(current);
            selection.redraw();
        }
        if !visible && window_pop_zoom(core, window) {
            ServerActions::new(core).redraw_window(window);
        }
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b'm') != 0 || arguments.flag_count(b'M') != 0 {
        return cmd_select_pane_marked_pane(command, ctx);
    }
    if let Some(style) = arguments.get(b'P') {
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane)
                .expect("styled pane is registered");
            pane.options
                .set_string(b"window-style", style, false);
            pane.options
                .set_string(b"window-active-style", style, false);
            pane.flags
                .insert(PaneFlags::REDRAW | PaneFlags::STYLECHANGED | PaneFlags::THEMECHANGED);
        });
    }
    if arguments.flag_count(b'g') != 0 {
        ctx.print_data(&option_string(core, OptionOwner::Pane(pane), b"window-style"));
        return Ok(CmdFlow::Normal);
    }
    let direction = if arguments.flag_count(b'L') != 0 {
        Some(Direction::Left)
    } else if arguments.flag_count(b'R') != 0 {
        Some(Direction::Right)
    } else if arguments.flag_count(b'U') != 0 {
        Some(Direction::Up)
    } else if arguments.flag_count(b'D') != 0 {
        Some(Direction::Down)
    } else {
        None
    };
    if let Some(direction) = direction {
        window_push_zoom(core, window, false, true);
        let adjacent = window_pane_adjacent(core, pane, direction);
        window_pop_zoom(core, window);
        let Some(adjacent) = adjacent else {
            return Ok(CmdFlow::Normal);
        };
        pane = adjacent;
    }
    if arguments.flag_count(b'e') != 0 || arguments.flag_count(b'd') != 0 {
        selection.set_input(pane, arguments.flag_count(b'e') != 0);
        return Ok(CmdFlow::Normal);
    }
    if let Some(title_format) = arguments.get(b'T') {
        let title = format_single_from_target(core, ctx.item_id(), title_format);
        let changed = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane)
                .expect("titled pane is registered");
            pane.base_mut()
                .set_title(&title, false)
                .then(|| {
                    pane.window_key()
                        .expect("titled pane has a window")
                })
        });
        if let Some(window) = changed {
            let mut event_target = FindState::default();
            event_target.fill_from_pane(core, pane, FindFlags::empty());
            let mut payload = NotificationData::new();
            payload.set_target_keys(core, &event_target);
            payload.set_pane_key(core, b"pane", pane);
            payload.set_window_key(core, b"window", window);
            payload.set(b"new_title", &title);
            core.events()
                .fire(Notification::PaneTitleChanged(payload));
            ServerActions::new(core).redraw_window_borders(window);
            ServerActions::new(core).status_window(window);
        }
        return Ok(CmdFlow::Normal);
    }
    let active = core.with_registry(|registry| {
        registry
            .window(window)
            .expect("selected window is registered")
            .active_key()
    });
    if active == Some(pane) {
        return Ok(CmdFlow::Normal);
    }
    let visible = selection.visible(pane);
    if !visible && window_push_zoom(core, window, false, zoom) {
        ServerActions::new(core).redraw_window(window);
    }
    window_redraw_active_switch(core, window, pane);
    if window_set_active_pane(core, window, pane, true) {
        let mut current = ctx.current_target();
        current.fill_from_winlink_pane(core, winlink, pane, FindFlags::empty());
        ctx.set_current_target(current);
    }
    ctx.insert_hook(Some(&ctx.current_target()), |name| name.bytes(b"after-select-pane"));
    selection.redraw();
    if !visible && window_pop_zoom(core, window) {
        ServerActions::new(core).redraw_window(window);
    }
    Ok(CmdFlow::Normal)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod redraw {
        use super::*;
        use crate::app::server_client::ClientFlags;
        use crate::mux::window::{WinLink, window_empty};

        /// Given attached clients of different sizes, when selecting a pane, then only undersized clients fully redraw.
        #[test]
        fn fitting_clients_redraw_borders_and_status_but_control_clients_do_not() {
            // Given
            let core = crate::app::core::test_core();
            let (target, clients) = core.with_registry_mut(|registry| {
                let session = Box::new(crate::mux::session::Session {
                    id: crate::mux::SessionId::new(1),
                    model: Some(core.handle()),
                    key: None,
                    name: b"selection"
                        .as_slice()
                        .into(),
                    cwd: None,
                    creation_time: Default::default(),
                    last_attached_time: Default::default(),
                    activity_time: Default::default(),
                    lock_deadline_order: None,
                    curw: None,
                    lastw: Vec::new(),
                    windows: Default::default(),
                    statusat: 0,
                    statuslines: 0,
                    options: Box::new(crate::config::options::OptionStore::new(Some(
                        crate::config::options::OptionScope::SESSION,
                    ))),
                    flags: Default::default(),
                    attached: 0,
                    tio: None,
                    environ: Box::default(),
                });
                let session = registry
                    .try_insert_session(session)
                    .ok()
                    .unwrap();
                registry
                    .session_mut(session)
                    .unwrap()
                    .key = Some(session);
                registry
                    .unpin_session(session)
                    .unwrap();
                let mut window = Box::new(window_empty());
                window.id = registry.allocate_window_id();
                window.model = Some(core.handle());
                window.sx = 80;
                window.sy = 24;
                let window = registry
                    .try_insert_window(window)
                    .unwrap_or_else(|_| panic!("window fixture"));
                registry
                    .window_mut(window)
                    .unwrap()
                    .key = Some(window);
                let winlink = Box::new(WinLink {
                    idx: 0,
                    model: core.handle(),
                    key: None,
                    session,
                    window_key: Some(window),
                    flags: 0,
                });
                let winlink = registry
                    .try_insert_winlink(winlink)
                    .unwrap_or_else(|_| panic!("winlink fixture"));
                registry
                    .winlink_mut(winlink)
                    .unwrap()
                    .key = Some(winlink);
                registry
                    .window_mut(window)
                    .unwrap()
                    .winlinks
                    .push(winlink);
                let session_state = registry
                    .session_mut(session)
                    .unwrap();
                session_state.curw = Some(winlink);
                session_state
                    .windows
                    .insert(0, winlink);
                let mut clients = Vec::new();
                for (width, flags) in
                    [(80, ClientFlags::empty()), (79, ClientFlags::empty()), (79, ClientFlags::CONTROL)]
                {
                    let mut client = Box::new(crate::app::server_client::Client::empty());
                    client.core_handle = Some(core.handle());
                    client.set_session(registry.session(session));
                    client
                        .tty
                        .width = width;
                    client
                        .tty
                        .height = 24;
                    client.flags = flags;
                    let client = registry
                        .try_insert_client(client)
                        .unwrap_or_else(|_| panic!("client fixture"));
                    registry
                        .client_mut(client)
                        .unwrap()
                        .model_key = Some(client);
                    clients.push(client);
                }
                let mut target = FindState::default();
                target.set_window(registry.window(window));
                (target, clients)
            });

            // When
            PaneSelection {
                core: &core,
                window: target
                    .window_key()
                    .unwrap(),
            }
            .redraw();

            // Then
            core.with_registry(|registry| {
                let fitting = registry
                    .client(clients[0])
                    .unwrap()
                    .flags;
                let undersized = registry
                    .client(clients[1])
                    .unwrap()
                    .flags;
                let control = registry
                    .client(clients[2])
                    .unwrap()
                    .flags;
                assert!(
                    fitting.contains(ClientFlags::REDRAW_BORDERS | ClientFlags::REDRAW_STATUS),
                    "{fitting:?}"
                );
                assert!(
                    !fitting.contains(ClientFlags::REDRAW_WINDOW),
                    "fitting client fully redrew: {fitting:?}"
                );
                assert!(undersized.contains(ClientFlags::ALL_REDRAW), "{undersized:?}");
                assert_eq!(control, ClientFlags::CONTROL, "control client was dirtied");
            });
        }
    }
}
