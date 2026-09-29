pub use crate::app::server_client::Client;
use crate::platform::libc_bindings::free;
use bstr::BString;
use std::{ffi::CStr, ptr};

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::mux::window::{Pane, WinLink, Window};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::app::server_fn::{server_redraw_window, server_unzoom_window};
use crate::command::cmd::{CMD_TARGET_WINDOW_USAGE, CmdEntryFlags, cmd_get_args};
use crate::events::{Notification, NotificationData, events_fire};
use crate::mux::layout::layout_spread_out;
use crate::mux::layout_custom::{layout_dump, layout_parse};
use crate::mux::layout_set::{layout_set_lookup, layout_set_next, layout_set_previous, layout_set_select};
use crate::mux::resize::recalculate_sizes;
use crate::platform::bytes::build_c_string_or_fatal;

pub const LAYOUT_CUSTOM_OLD_FORMAT: i32 = 0x1 as i32;
pub static cmd_select_layout_entry: CommandEntry = CommandEntry {
    name: c"select-layout",
    alias: Some(c"selectl"),
    args: ArgumentParseSpec {
        template: c"Enopt:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-Enop] [-t target-pane] [layout-name]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_select_layout_exec,
};
pub static cmd_next_layout_entry: CommandEntry = CommandEntry {
    name: c"next-layout",
    alias: Some(c"nextl"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_WINDOW_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_select_layout_exec,
};
pub static cmd_previous_layout_entry: CommandEntry = CommandEntry {
    name: c"previous-layout",
    alias: Some(c"prevl"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_WINDOW_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_select_layout_exec,
};

unsafe fn cmd_select_layout_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((&raw const *command).cast_mut());
    let target = ctx.target();
    let mut c: *mut Client = ctx.target_client();
    let mut wl: *mut WinLink = target.winlink();
    let winlink = &*wl;
    let mut w: *mut Window = winlink.window();
    let mut wp: *mut Pane = target.pane();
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
        && (*c)
            .flags
            .intersects(crate::app::server_client::ClientFlags::CONTROL)
        && !(*c)
            .flags
            .intersects(crate::app::server_client::ClientFlags::CONTROL_NEW_LAYOUTS)
    {
        flags |= LAYOUT_CUSTOM_OLD_FORMAT;
    }
    // SAFETY: the target winlink keeps the window live for this command.
    let window = &mut *w;
    let old_layout = window
        .old_layout
        .take();
    let root = window.layout_root();
    let dumped_layout = layout_dump(&mut window.layout, root, flags);
    window.old_layout = if dumped_layout.is_null() {
        None
    } else {
        let layout = BString::from(CStr::from_ptr(dumped_layout).to_bytes());
        free(dumped_layout.cast());
        Some(layout)
    };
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
                match &old_layout {
                    Some(layout) => Some(layout.as_slice()),
                    None => None,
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
                    ctx.error_fmt(|message| {
                        message.c_str(cause);
                        message.bytes(b": ");
                        message.bytes(layout_name);
                    });
                    free(cause as *mut ::core::ffi::c_void);
                    (*w).old_layout = old_layout;
                    return Err(CmdError);
                }
            } else {
                return Ok(CmdFlow::Normal);
            }
        }
    }
    recalculate_sizes();
    server_redraw_window(w);
    events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *w)));
    Ok(CmdFlow::Normal)
}
