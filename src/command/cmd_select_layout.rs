pub use crate::app::server_client::client;
use crate::platform::libc_bindings::free;
use std::{ffi::CStr, ptr};

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::cmdq_get_target_client;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::mux::window::{window, window_pane, winlink};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::app::server_fn::{server_redraw_window, server_unzoom_window};
use crate::command::cmd::{CMD_TARGET_WINDOW_USAGE, CmdEntryFlags, cmd_get_args};
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::events::events_fire_window;
use crate::mux::layout::layout_spread_out;
use crate::mux::layout_custom::{layout_dump, layout_parse};
use crate::mux::layout_set::{layout_set_lookup, layout_set_next, layout_set_previous, layout_set_select};
use crate::mux::resize::recalculate_sizes;
use crate::platform::bytes::build_c_string_or_fatal;
pub const CLIENT_CONTROL: i32 = 0x2000 as i32;
pub const CLIENT_CONTROL_NEWLAYOUTS: u64 = 0x800000000 as u64;
pub const LAYOUT_CUSTOM_OLD_FORMAT: i32 = 0x1 as i32;
pub static cmd_select_layout_entry: cmd_entry = cmd_entry {
    name: c"select-layout",
    alias: Some(c"selectl"),
    args: args_parse {
        template: c"Enopt:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-Enop] [-t target-pane] [layout-name]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_select_layout_exec,
};
pub static cmd_next_layout_entry: cmd_entry = cmd_entry {
    name: c"next-layout",
    alias: Some(c"nextl"),
    args: args_parse {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_WINDOW_USAGE,
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_select_layout_exec,
};
pub static cmd_previous_layout_entry: cmd_entry = cmd_entry {
    name: c"previous-layout",
    alias: Some(c"prevl"),
    args: args_parse {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_WINDOW_USAGE,
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_select_layout_exec,
};
unsafe fn cmd_select_layout_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((&raw const *command).cast_mut());
    let target = cmdq_get_target(item);
    let mut c: *mut client = cmdq_get_target_client(item);
    let mut wl: *mut winlink = target.winlink();
    let winlink = &*wl;
    let mut w: *mut window = winlink.window();
    let mut wp: *mut window_pane = target.pane();
    let mut oldlayout: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut next: i32 = 0;
    let mut previous: i32 = 0;
    let mut layout: i32 = 0;
    let mut flags: i32 = 0 as i32;
    server_unzoom_window(w);
    next = (ptr::eq(command.entry(), &cmd_next_layout_entry)) as i32;
    if arguments.flag_count(b'n') != 0 {
        next = 1 as i32;
    }
    previous = (ptr::eq(command.entry(), &cmd_previous_layout_entry)) as i32;
    if arguments.flag_count(b'p') != 0 {
        previous = 1 as i32;
    }
    if !c.is_null()
        && (*c).flags & CLIENT_CONTROL as u64 != 0
        && !(*c).flags as u64 & CLIENT_CONTROL_NEWLAYOUTS != 0
    {
        flags |= LAYOUT_CUSTOM_OLD_FORMAT;
    }
    oldlayout = (*w).old_layout;
    // SAFETY: the target winlink keeps the window live for this command.
    let window = &mut *w;
    let root = window.layout_root();
    window.old_layout = layout_dump(&mut window.layout, root, flags);
    '_changed: {
        if next != 0 || previous != 0 {
            if next != 0 {
                layout_set_next(w);
            } else {
                layout_set_previous(w);
            }
        } else if arguments.flag_count(b'E') != 0 {
            layout_spread_out(&*wp);
        } else {
            let layout_name: Option<&[u8]> = if arguments.count() != 0 {
                Some(
                    arguments
                        .string(0)
                        .expect("layout argument must be text")
                        .as_ref(),
                )
            } else if arguments.flag_count(b'o') != 0 {
                if oldlayout.is_null() {
                    None
                } else {
                    Some(CStr::from_ptr(oldlayout).to_bytes())
                }
            } else {
                None
            };
            if arguments.flag_count(b'o') == 0 {
                if layout_name.is_none() {
                    layout = (*w).lastlayout;
                } else {
                    let layout_name = layout_name.expect("present layout name");
                    layout = layout_set_lookup(
                        build_c_string_or_fatal(|output| output.bytes(layout_name)).as_c_str(),
                    );
                }
                if layout != -1 as i32 {
                    layout_set_select(w, layout as u32);
                    break '_changed;
                }
            }
            if let Some(layout_name) = layout_name {
                if layout_parse(
                    w,
                    build_c_string_or_fatal(|output| output.bytes(layout_name)).as_ptr(),
                    &raw mut cause,
                ) == -1 as i32
                {
                    cmdq_error_fmt(item, |message| {
                        message.c_str(cause);
                        message.bytes(b": ");
                        message.bytes(layout_name);
                    });
                    free(cause as *mut ::core::ffi::c_void);
                    free((*w).old_layout as *mut ::core::ffi::c_void);
                    (*w).old_layout = oldlayout;
                    return Err(CmdError);
                }
            } else {
                free(oldlayout as *mut ::core::ffi::c_void);
                return Ok(CmdFlow::Normal);
            }
        }
    }
    free(oldlayout as *mut ::core::ffi::c_void);
    recalculate_sizes();
    server_redraw_window(w);
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    Ok(CmdFlow::Normal)
}
