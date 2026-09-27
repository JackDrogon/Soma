use crate::platform::libc_bindings::{free, strtonum};
use std::ptr;

use crate::command::arguments::Args;
use crate::command::arguments::{args_count, args_has, args_string, args_strtonum};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::config::options::options_set_number;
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
    let args: *mut Args = crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut wl: *mut winlink = target.winlink();
    let winlink = &*wl;
    let mut w: *mut window = winlink.window();
    let mut s: *mut session = target.session();
    let mut errstr: *const ::core::ffi::c_char = ptr::null();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut adjust: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut xpixel: u32 = 0 as u32;
    let mut ypixel: u32 = 0 as u32;
    if args_count(args) == 0 as u32 {
        adjust = 1 as u32;
    } else {
        adjust = strtonum(args_string(args, 0 as u32), 1 as i64, INT_MAX as i64, &raw mut errstr) as u32;
        if !errstr.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"adjustment ");
                message.c_str(errstr);
            });
            return Err(CmdError);
        }
    }
    sx = (*w).sx;
    sy = (*w).sy;
    if args_has(args, 'x' as u8) != 0 {
        sx = args_strtonum(args, 'x' as u8, WINDOW_MINIMUM as i64, WINDOW_MAXIMUM as i64, &raw mut cause) as u32;
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"width ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return Err(CmdError);
        }
    }
    if args_has(args, 'y' as u8) != 0 {
        sy = args_strtonum(args, 'y' as u8, WINDOW_MINIMUM as i64, WINDOW_MAXIMUM as i64, &raw mut cause) as u32;
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"height ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return Err(CmdError);
        }
    }
    if args_has(args, 'L' as u8) != 0 {
        if sx >= adjust {
            sx -= adjust;
        }
    } else if args_has(args, 'R' as u8) != 0 {
        sx += adjust;
    } else if args_has(args, 'U' as u8) != 0 {
        if sy >= adjust {
            sy -= adjust;
        }
    } else if args_has(args, 'D' as u8) != 0 {
        sy += adjust;
    }
    if args_has(args, 'A' as u8) != 0 {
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
    } else if args_has(args, b'a') != 0 {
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
    options_set_number(
        (*w).options,
        b"window-size\0".as_ptr() as *const ::core::ffi::c_char,
        WINDOW_SIZE_MANUAL as i64,
    );
    (*w).manual_sx = sx;
    (*w).manual_sy = sy;
    recalculate_size(w, 1 as i32);
    Ok(CmdFlow::Normal)
}
