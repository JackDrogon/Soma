use crate::app::server::{marked_pane_state, server_clients};
use crate::app::server::{server_check_marked, server_clear_marked, server_is_marked, server_set_marked};
use crate::app::server_fn::{
    server_redraw_client, server_redraw_window, server_redraw_window_borders, server_status_window,
};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{cmd_find_from_pane, cmd_find_from_winlink, cmd_find_from_winlink_pane};
use std::ptr;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_get_args};
use crate::command::cmd_queue::CmdCtx;
use crate::config::options::{OptionOwner, string as option_string};
use crate::format::format_single_from_target;
use crate::mux::session::session_has;

use crate::mux::window::{Pane, Window};
use crate::mux::window::{
    window_count_panes, window_pane_find_down, window_pane_find_left, window_pane_find_right,
    window_pane_find_up, window_pane_is_floating, window_pane_is_visible, window_pane_last_first,
    window_pane_next, window_pane_previous, window_pop_zoom, window_push_zoom, window_redraw_active_switch,
    window_set_active_pane,
};

use crate::events::{Notification, NotificationData, events_fire};
use crate::terminal::tty::tty_window_bigger;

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
unsafe fn cmd_select_pane_redraw(window: &Window) {
    let window_pointer = ptr::from_ref(window).cast_mut();
    for client_pointer in server_clients!(snapshot) {
        let client = &*client_pointer;
        let session_pointer = client.session();
        if !session_pointer.is_null()
            && !client
                .flags
                .intersects(crate::app::server_client::ClientFlags::CONTROL)
        {
            let session = &*session_pointer;
            let winlink = &*session.current();
            let is_current = winlink.window() == window_pointer;
            if is_current && tty_window_bigger(client_pointer) {
                server_redraw_client(client_pointer);
            } else {
                let client = &mut *client_pointer;
                if is_current {
                    client
                        .flags
                        .insert(crate::app::server_client::ClientFlags::REDRAW_BORDERS);
                }
                if session_has(session_pointer, window_pointer) != 0 {
                    client
                        .flags
                        .insert(crate::app::server_client::ClientFlags::REDRAW_STATUS);
                }
            }
        }
    }
}

unsafe fn cmd_select_pane_marked_pane(command: &Command, ctx: &CmdCtx<'_, '_>) -> CmdResult {
    let arguments = &*cmd_get_args((&raw const *command).cast_mut());
    let target = ctx.target();
    let mut event_target = FindState::default();
    let session_pointer = target.session();
    let winlink_pointer = target.winlink();
    let pane_pointer = target.pane();
    if arguments.flag_count(b'm') != 0 && window_pane_is_visible(pane_pointer) == 0 {
        return Ok(CmdFlow::Normal);
    }
    let last_pane_pointer = if server_check_marked() != 0 {
        marked_pane_state().pane()
    } else {
        ptr::null_mut()
    };
    if arguments.flag_count(b'M') != 0 || server_is_marked(session_pointer, winlink_pointer, pane_pointer) != 0 {
        server_clear_marked();
    } else {
        server_set_marked(session_pointer, winlink_pointer, pane_pointer);
    }
    let marked_pane_pointer = marked_pane_state().pane();
    let mut payload = NotificationData::new();
    let changed_pane_pointer = if !marked_pane_pointer.is_null() {
        marked_pane_pointer
    } else if !last_pane_pointer.is_null() {
        last_pane_pointer
    } else {
        pane_pointer
    };
    cmd_find_from_pane(&mut event_target, changed_pane_pointer, FindFlags::empty());
    payload.set_target(&event_target);
    let event = &mut *payload;
    event.set_pane(b"pane", &mut *changed_pane_pointer);
    if !marked_pane_pointer.is_null() {
        event.set_pane(b"new_pane", &mut *marked_pane_pointer);
    }
    let changed_pane = &*changed_pane_pointer;
    event.set_window(b"window", &*changed_pane.window());
    if !last_pane_pointer.is_null() {
        event.set_pane(b"old_pane", &mut *last_pane_pointer);
    }
    event.set_int(b"marked", !marked_pane_pointer.is_null() as i32);
    events_fire(Notification::MarkedPaneChanged(payload));

    for changed_pane_pointer in [last_pane_pointer, marked_pane_pointer] {
        if changed_pane_pointer.is_null() {
            continue;
        }
        let changed_pane = &mut *changed_pane_pointer;
        changed_pane
            .flags
            .insert(
                crate::mux::window::PaneFlags::REDRAW
                    | crate::mux::window::PaneFlags::STYLECHANGED
                    | crate::mux::window::PaneFlags::THEMECHANGED,
            );
        let window_pointer = changed_pane.window();
        server_redraw_window_borders(window_pointer);
        server_status_window(window_pointer);
    }
    if window_pane_is_floating(pane_pointer) != 0 {
        let pane = &*pane_pointer;
        let window_pointer = pane.window();
        window_redraw_active_switch(window_pointer, pane_pointer);
        window_set_active_pane(window_pointer, pane_pointer, 1);
    }
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_select_pane_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let arguments = &*cmd_get_args((&raw const *command).cast_mut());
    let entry = command.entry();
    let current = &mut *ctx.current();
    let target = ctx.target();
    let mut event_target = FindState::default();
    let winlink_pointer = target.winlink();
    let winlink = &*winlink_pointer;
    let window_pointer = winlink.window();
    let mut pane_pointer = target.pane();
    let pane = &*pane_pointer;
    let options = pane.options();
    let zoom_flag = i32::from(arguments.flag_count(b'Z') != 0);
    let set_pane_input = |pane: &mut Pane, enabled: bool| {
        if enabled {
            pane.flags
                .remove(crate::mux::window::PaneFlags::INPUTOFF);
        } else {
            pane.flags
                .insert(crate::mux::window::PaneFlags::INPUTOFF);
        }
        let window_pointer = pane.window();
        server_redraw_window_borders(window_pointer);
        server_status_window(window_pointer);
    };
    if ptr::eq(entry, &cmd_last_pane_entry) || arguments.flag_count(b'l') != 0 {
        let mut last_pane_pointer = window_pane_last_first(window_pointer);
        if last_pane_pointer.is_null() && window_count_panes(window_pointer, 1) == 2 {
            let window = &*window_pointer;
            last_pane_pointer = window_pane_previous(window_pointer, window.active());
            if last_pane_pointer.is_null() {
                last_pane_pointer = window_pane_next(window_pointer, window.active());
            }
        }
        if last_pane_pointer.is_null() {
            ctx.error_fmt(|message| message.bytes(b"no last pane"));
            return Err(CmdError);
        }
        if arguments.flag_count(b'e') != 0 {
            set_pane_input(&mut *last_pane_pointer, true);
        } else if arguments.flag_count(b'd') != 0 {
            set_pane_input(&mut *last_pane_pointer, false);
        } else {
            let window = &*window_pointer;
            let modal_pane_pointer = window.modal();
            let visible = if !modal_pane_pointer.is_null() && last_pane_pointer != modal_pane_pointer {
                1
            } else {
                window_pane_is_visible(last_pane_pointer)
            };
            if visible == 0 && window_push_zoom(window_pointer, 0, zoom_flag) != 0 {
                server_redraw_window(window_pointer);
            }
            window_redraw_active_switch(window_pointer, last_pane_pointer);
            if window_set_active_pane(window_pointer, last_pane_pointer, 1) != 0 {
                cmd_find_from_winlink(current, winlink_pointer, FindFlags::empty());
                let window = &*window_pointer;
                cmd_select_pane_redraw(window);
            }
            if visible == 0 && window_pop_zoom(window_pointer) != 0 {
                server_redraw_window(window_pointer);
            }
        }
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b'm') != 0 || arguments.flag_count(b'M') != 0 {
        return cmd_select_pane_marked_pane(command, ctx);
    }
    if let Some(style) = arguments.get(b'P') {
        let options = &mut *options;
        options.set_string(b"window-style", style, false);
        options.set_string(b"window-active-style", style, false);
        let pane = &mut *pane_pointer;
        pane.flags
            .insert(
                crate::mux::window::PaneFlags::REDRAW
                    | crate::mux::window::PaneFlags::STYLECHANGED
                    | crate::mux::window::PaneFlags::THEMECHANGED,
            );
    }
    if arguments.flag_count(b'g') != 0 {
        ctx.print_data(&option_string(ctx.core(), OptionOwner::Pane(pane.model_key()), b"window-style"));
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b'L') != 0 {
        window_push_zoom(window_pointer, 0, 1);
        pane_pointer = window_pane_find_left(pane_pointer);
        window_pop_zoom(window_pointer);
    } else if arguments.flag_count(b'R') != 0 {
        window_push_zoom(window_pointer, 0, 1);
        pane_pointer = window_pane_find_right(pane_pointer);
        window_pop_zoom(window_pointer);
    } else if arguments.flag_count(b'U') != 0 {
        window_push_zoom(window_pointer, 0, 1);
        pane_pointer = window_pane_find_up(pane_pointer);
        window_pop_zoom(window_pointer);
    } else if arguments.flag_count(b'D') != 0 {
        window_push_zoom(window_pointer, 0, 1);
        pane_pointer = window_pane_find_down(pane_pointer);
        window_pop_zoom(window_pointer);
    }
    if pane_pointer.is_null() {
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b'e') != 0 {
        set_pane_input(&mut *pane_pointer, true);
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b'd') != 0 {
        set_pane_input(&mut *pane_pointer, false);
        return Ok(CmdFlow::Normal);
    }
    if let Some(title_format) = arguments.get(b'T') {
        let title = format_single_from_target(ctx.core_handle(), ctx.item_id(), title_format);
        if (*pane_pointer)
            .base
            .set_title(&title, false)
        {
            let mut payload = NotificationData::new();
            cmd_find_from_pane(&mut event_target, pane_pointer, FindFlags::empty());
            payload.set_target(&event_target);
            let event = &mut *payload;
            event.set_pane(b"pane", &mut *pane_pointer);
            let pane = &*pane_pointer;
            let pane_window_pointer = pane.window();
            event.set_window(b"window", &*pane_window_pointer);
            event.set(b"new_title", &title);
            events_fire(Notification::PaneTitleChanged(payload));
            server_redraw_window_borders(pane_window_pointer);
            server_status_window(pane_window_pointer);
        }
        return Ok(CmdFlow::Normal);
    }
    let window = &*window_pointer;
    let active_pane_pointer = window.active();
    let modal_pane_pointer = window.modal();
    if pane_pointer == active_pane_pointer {
        return Ok(CmdFlow::Normal);
    }
    let visible = if !modal_pane_pointer.is_null() && pane_pointer != modal_pane_pointer {
        1
    } else {
        window_pane_is_visible(pane_pointer)
    };
    if visible == 0 && window_push_zoom(window_pointer, 0, zoom_flag) != 0 {
        server_redraw_window(window_pointer);
    }
    window_redraw_active_switch(window_pointer, pane_pointer);
    if window_set_active_pane(window_pointer, pane_pointer, 1) != 0 {
        cmd_find_from_winlink_pane(current, winlink_pointer, pane_pointer, FindFlags::empty());
    }
    ctx.insert_hook(Some(current), |name| name.bytes(b"after-select-pane"));
    let window = &*window_pointer;
    cmd_select_pane_redraw(window);
    if visible == 0 && window_pop_zoom(window_pointer) != 0 {
        server_redraw_window(window_pointer);
    }
    Ok(CmdFlow::Normal)
}
