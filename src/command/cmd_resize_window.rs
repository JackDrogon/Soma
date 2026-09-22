pub use crate::app::server_client::client;
pub use crate::command::cmd_find::cmd_find_state;
use crate::platform::libc_bindings::{free, strtonum};

pub use crate::command::arguments::args;
use crate::command::arguments::{args_count, args_has, args_string, args_strtonum};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::config::options::options_set_number;
use crate::mux::resize::{default_window_size, recalculate_size};
pub use crate::mux::session::session;
pub use crate::mux::window::{window, winlink};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::{INT_MAX, u_char, u_int};
pub const PANE_MINIMUM: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const WINDOW_MINIMUM: ::core::ffi::c_int = PANE_MINIMUM;
pub const WINDOW_MAXIMUM: ::core::ffi::c_int = 10000 as ::core::ffi::c_int;
pub const WINDOW_SIZE_LARGEST: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const WINDOW_SIZE_SMALLEST: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const WINDOW_SIZE_MANUAL: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_resize_window_entry: cmd_entry = cmd_entry {
    name: b"resize-window\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"resizew\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"aADLRt:Ux:y:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-aADLRU] [-x width] [-y height] [-t target-window] [adjustment]\0".as_ptr()
        as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_WINDOW,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_resize_window_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_resize_window_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut wl: *mut winlink = (*target).wl;
    let mut w: *mut window = (*wl).window;
    let mut s: *mut session = (*target).s;
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut adjust: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut xpixel: u_int = 0 as u_int;
    let mut ypixel: u_int = 0 as u_int;
    if args_count(args) == 0 as u_int {
        adjust = 1 as u_int;
    } else {
        adjust = strtonum(
            args_string(args, 0 as u_int),
            1 as ::core::ffi::c_longlong,
            INT_MAX as ::core::ffi::c_longlong,
            &raw mut errstr,
        ) as u_int;
        if !errstr.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"adjustment ");
                message.c_str(errstr);
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    sx = (*w).sx;
    sy = (*w).sy;
    if args_has(args, 'x' as u_char) != 0 {
        sx = args_strtonum(
            args,
            'x' as u_char,
            WINDOW_MINIMUM as ::core::ffi::c_longlong,
            WINDOW_MAXIMUM as ::core::ffi::c_longlong,
            &raw mut cause,
        ) as u_int;
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"width ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    if args_has(args, 'y' as u_char) != 0 {
        sy = args_strtonum(
            args,
            'y' as u_char,
            WINDOW_MINIMUM as ::core::ffi::c_longlong,
            WINDOW_MAXIMUM as ::core::ffi::c_longlong,
            &raw mut cause,
        ) as u_int;
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"height ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    if args_has(args, 'L' as u_char) != 0 {
        if sx >= adjust {
            sx = sx.wrapping_sub(adjust);
        }
    } else if args_has(args, 'R' as u_char) != 0 {
        sx = sx.wrapping_add(adjust);
    } else if args_has(args, 'U' as u_char) != 0 {
        if sy >= adjust {
            sy = sy.wrapping_sub(adjust);
        }
    } else if args_has(args, 'D' as u_char) != 0 {
        sy = sy.wrapping_add(adjust);
    }
    if args_has(args, 'A' as u_char) != 0 {
        default_window_size(
            ::core::ptr::null_mut::<client>(),
            s,
            w,
            &raw mut sx,
            &raw mut sy,
            &raw mut xpixel,
            &raw mut ypixel,
            WINDOW_SIZE_LARGEST,
        );
    } else if args_has(args, 'a' as u_char) != 0 {
        default_window_size(
            ::core::ptr::null_mut::<client>(),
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
        WINDOW_SIZE_MANUAL as ::core::ffi::c_longlong,
    );
    (*w).manual_sx = sx;
    (*w).manual_sy = sy;
    recalculate_size(w, 1 as ::core::ffi::c_int);
    return cmd_retval::CMD_RETURN_NORMAL;
}
