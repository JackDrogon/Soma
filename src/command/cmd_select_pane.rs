use crate::app::server::{clients as server_clients, marked_pane_state};
use crate::app::server::{server_check_marked, server_clear_marked, server_is_marked, server_set_marked};
use crate::app::server_fn::{
    server_redraw_client, server_redraw_window, server_redraw_window_borders, server_status_window,
};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{cmd_find_from_pane, cmd_find_from_winlink, cmd_find_from_winlink_pane};
use crate::platform::bytes::build_c_string_or_fatal;
use std::ptr;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_get_args};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_current, cmdq_get_target, cmdq_insert_hook, cmdq_print_data,
};
use crate::format::format_single_from_target_bytes;
use crate::mux::session::session_has;

use crate::mux::window::{window, window_pane};
use crate::mux::window::{
    window_count_panes, window_pane_find_down, window_pane_find_left, window_pane_find_right,
    window_pane_find_up, window_pane_is_floating, window_pane_is_visible, window_pane_last_first,
    window_pane_next, window_pane_previous, window_pop_zoom, window_push_zoom, window_redraw_active_switch,
    window_set_active_pane,
};
use crate::terminal::screen::screen_set_title;

use crate::events::events_fire;
use crate::events::payload::{event_payload_create, event_payload_set_target};
use crate::terminal::tty::tty_window_bigger;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

pub const CLIENT_REDRAWSTATUS: i32 = 0x10 as i32;
pub const CLIENT_REDRAWBORDERS: i32 = 0x400 as i32;
pub const CLIENT_CONTROL: i32 = 0x2000 as i32;
use crate::command::cmd::CmdEntryFlags;
pub static cmd_select_pane_entry: cmd_entry = cmd_entry {
    name: c"select-pane",
    alias: Some(c"selectp"),
    args: args_parse {
        template: c"DdegLlMmP:RT:t:UZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-DdeLlMmRUZ] [-T title] [-t target-pane]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_select_pane_exec,
};
pub static cmd_last_pane_entry: cmd_entry = cmd_entry {
    name: c"last-pane",
    alias: Some(c"lastp"),
    args: args_parse {
        template: c"det:Z",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-deZ] [-t target-window]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_select_pane_exec,
};
unsafe fn cmd_select_pane_redraw(window: &window) {
    let window_pointer = ptr::from_ref(window).cast_mut();
    let mut client_pointer = server_clients.tqh_first;
    while !client_pointer.is_null() {
        let client = &*client_pointer;
        let session_pointer = client.session;
        if !session_pointer.is_null() && client.flags & CLIENT_CONTROL as u64 == 0 {
            let session = &*session_pointer;
            let winlink = &*session.current();
            let is_current = winlink.window() == window_pointer;
            if is_current && tty_window_bigger(&raw mut (*client_pointer).tty) != 0 {
                server_redraw_client(client_pointer);
            } else {
                let client = &mut *client_pointer;
                if is_current {
                    client.flags |= CLIENT_REDRAWBORDERS as u64;
                }
                if session_has(session_pointer, window_pointer) != 0 {
                    client.flags |= CLIENT_REDRAWSTATUS as u64;
                }
            }
        }
        let client = &*client_pointer;
        client_pointer = client
            .entry
            .tqe_next;
    }
}

unsafe fn cmd_select_pane_marked_pane(command: &Command, item: *mut cmdq_item) -> CmdResult {
    let arguments = &*cmd_get_args((&raw const *command).cast_mut());
    let target = cmdq_get_target(item);
    let mut event_target = cmd_find_state::default();
    let winlink_pointer = target.winlink();
    let pane_pointer = target.pane();
    let session_pointer = target.session();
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
    let payload = event_payload_create();
    let changed_pane_pointer = if !marked_pane_pointer.is_null() {
        marked_pane_pointer
    } else if !last_pane_pointer.is_null() {
        last_pane_pointer
    } else {
        pane_pointer
    };
    cmd_find_from_pane(&mut event_target, changed_pane_pointer, FindFlags::empty());
    event_payload_set_target(payload, &event_target);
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
    events_fire(c"marked-pane-changed".as_ptr(), payload);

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
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let arguments = &*cmd_get_args((&raw const *command).cast_mut());
    let entry = command.entry();
    let current = &mut *cmdq_get_current(item);
    let target = cmdq_get_target(item);
    let mut event_target = cmd_find_state::default();
    let winlink_pointer = target.winlink();
    let winlink = &*winlink_pointer;
    let window_pointer = winlink.window();
    let session_pointer = target.session();
    let mut pane_pointer = target.pane();
    let pane = &*pane_pointer;
    let options = pane.options;
    let zoom_flag = i32::from(arguments.flag_count(b'Z') != 0);
    let set_pane_input = |pane: &mut window_pane, enabled: bool| {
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
            cmdq_error_fmt(item, |message| message.bytes(b"no last pane"));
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
        return cmd_select_pane_marked_pane(command, item);
    }
    if let Some(style) = arguments.get(b'P') {
        let options = &mut *options;
        let option = options.set_string(b"window-style", style, false);
        if option.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"bad style: ");
                message.bytes(style);
            });
            return Err(CmdError);
        }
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
        let options = &mut *options;
        cmdq_print_data(item, &options.string(b"window-style"));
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
        let title = format_single_from_target_bytes(io.core_handle(), item, title_format);
        if screen_set_title(
            &raw mut (*pane_pointer).base,
            build_c_string_or_fatal(|value| value.bytes(&title)).as_ptr(),
            false,
        ) {
            let payload = event_payload_create();
            cmd_find_from_pane(&mut event_target, pane_pointer, FindFlags::empty());
            event_payload_set_target(payload, &event_target);
            let event = &mut *payload;
            event.set_pane(b"pane", &mut *pane_pointer);
            let pane = &*pane_pointer;
            let pane_window_pointer = pane.window();
            event.set_window(b"window", &*pane_window_pointer);
            event.set(b"new_title", &title);
            events_fire(c"pane-title-changed".as_ptr(), payload);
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
    cmdq_insert_hook(session_pointer, item, Some(current), |name| name.bytes(b"after-select-pane"));
    let window = &*window_pointer;
    cmd_select_pane_redraw(window);
    if visible == 0 && window_pop_zoom(window_pointer) != 0 {
        server_redraw_window(window_pointer);
    }
    Ok(CmdFlow::Normal)
}
