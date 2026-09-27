use std::ptr;

use crate::command::arguments::parse_number;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::mux::resize::{default_window_size, recalculate_size};
pub use crate::mux::session::session;
pub use crate::mux::window::{window, winlink};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

pub use crate::platform::libc_bindings::INT_MAX;
pub const PANE_MINIMUM: i32 = 1 as i32;
pub const WINDOW_MINIMUM: i32 = PANE_MINIMUM;
pub const WINDOW_MAXIMUM: i32 = 10000 as i32;
pub const WINDOW_SIZE_LARGEST: i32 = 0 as i32;
pub const WINDOW_SIZE_SMALLEST: i32 = 1 as i32;
pub const WINDOW_SIZE_MANUAL: i32 = 2 as i32;
use crate::command::cmd::CmdEntryFlags;
pub static cmd_resize_window_entry: cmd_entry = cmd_entry {
    name: c"resize-window",
    alias: Some(c"resizew"),
    args: args_parse {
        template: c"aADLRt:Ux:y:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-aADLRU] [-x width] [-y height] [-t target-window] [adjustment]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_resize_window_exec,
};
unsafe fn cmd_resize_window_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let arguments = &*crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut wl: *mut winlink = target.winlink();
    let winlink = &*wl;
    let mut w: *mut window = winlink.window();
    let mut s: *mut session = target.session();
    let mut adjust: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut xpixel: u32 = 0 as u32;
    let mut ypixel: u32 = 0 as u32;
    if arguments.count() == 0 {
        adjust = 1 as u32;
    } else {
        let adjustment = arguments
            .string(0)
            .expect("the argument count was checked");
        adjust = match parse_number(adjustment, 1, INT_MAX as i64) {
            Ok(adjustment) => adjustment as u32,
            Err(cause) => {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"adjustment ");
                    message.bytes(cause);
                });
                return Err(CmdError);
            }
        };
    }
    sx = (*w).sx;
    sy = (*w).sy;
    if arguments.flag_count(b'x') != 0 {
        sx = match arguments.number(b'x', WINDOW_MINIMUM as i64, WINDOW_MAXIMUM as i64) {
            Ok(width) => width as u32,
            Err(cause) => {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"width ");
                    message.bytes(cause);
                });
                return Err(CmdError);
            }
        };
    }
    if arguments.flag_count(b'y') != 0 {
        sy = match arguments.number(b'y', WINDOW_MINIMUM as i64, WINDOW_MAXIMUM as i64) {
            Ok(height) => height as u32,
            Err(cause) => {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"height ");
                    message.bytes(cause);
                });
                return Err(CmdError);
            }
        };
    }
    if arguments.flag_count(b'L') != 0 {
        if sx >= adjust {
            sx -= adjust;
        }
    } else if arguments.flag_count(b'R') != 0 {
        sx += adjust;
    } else if arguments.flag_count(b'U') != 0 {
        if sy >= adjust {
            sy -= adjust;
        }
    } else if arguments.flag_count(b'D') != 0 {
        sy += adjust;
    }
    if arguments.flag_count(b'A') != 0 {
        default_window_size(
            ptr::null_mut(),
            s,
            w,
            &raw mut sx,
            &raw mut sy,
            &raw mut xpixel,
            &raw mut ypixel,
            WINDOW_SIZE_LARGEST,
        );
    } else if arguments.flag_count(b'a') != 0 {
        default_window_size(
            ptr::null_mut(),
            s,
            w,
            &raw mut sx,
            &raw mut sy,
            &raw mut xpixel,
            &raw mut ypixel,
            WINDOW_SIZE_SMALLEST,
        );
    }
    let window_options = &mut *(*w).options;
    window_options.set_number(b"window-size", WINDOW_SIZE_MANUAL as i64);
    (*w).manual_sx = sx;
    (*w).manual_sy = sy;
    recalculate_size(w, 1 as i32);
    Ok(CmdFlow::Normal)
}
