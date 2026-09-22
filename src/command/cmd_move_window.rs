pub use crate::command::cmd_find::cmd_find_state;
use crate::platform::libc_bindings::free;

use crate::app::server_fn::{server_link_window, server_status_session, server_unlink_window};
pub use crate::command::arguments::args;
use crate::command::arguments::{args_get, args_has};
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
use crate::command::cmd_find::cmd_find_target;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_source};
use crate::config::options::options_get_number;
use crate::mux::resize::recalculate_sizes;
pub use crate::mux::session::session;
use crate::mux::session::session_renumber_windows;
use crate::mux::window::winlink_shuffle_up;
pub use crate::mux::window::{window, window_pane, winlink};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::u_char;
pub const CMD_FIND_QUIET: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CMD_FIND_WINDOW_INDEX: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_move_window_entry: cmd_entry = cmd_entry {
    name: b"move-window\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"movew\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"abdkrs:t:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-abdkr] [-s src-window] [-t dst-window]\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 's' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_WINDOW,
        flags: 0 as ::core::ffi::c_int,
    },
    target: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_move_window_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_link_window_entry: cmd_entry = cmd_entry {
    name: b"link-window\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"linkw\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"abdks:t:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-abdk] [-s src-window] [-t dst-window]\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 's' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_WINDOW,
        flags: 0 as ::core::ffi::c_int,
    },
    target: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_move_window_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_move_window_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut source: *mut cmd_find_state = cmdq_get_source(item);
    let mut target: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut tflag: *const ::core::ffi::c_char = args_get(args, 't' as u_char);
    let mut src: *mut session = (*source).s;
    let mut dst: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = (*source).wl;
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut idx: ::core::ffi::c_int = 0;
    let mut kflag: ::core::ffi::c_int = 0;
    let mut dflag: ::core::ffi::c_int = 0;
    let mut sflag: ::core::ffi::c_int = 0;
    let mut before: ::core::ffi::c_int = 0;
    if args_has(args, 'r' as u_char) != 0 {
        if cmd_find_target(
            &raw mut target,
            item,
            tflag,
            cmd_find_type::CMD_FIND_SESSION,
            CMD_FIND_QUIET,
        ) != 0 as ::core::ffi::c_int
        {
            return cmd_retval::CMD_RETURN_ERROR;
        }
        session_renumber_windows(target.s);
        recalculate_sizes();
        server_status_session(target.s);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if cmd_find_target(
        &raw mut target,
        item,
        tflag,
        cmd_find_type::CMD_FIND_WINDOW,
        CMD_FIND_WINDOW_INDEX,
    ) != 0 as ::core::ffi::c_int
    {
        return cmd_retval::CMD_RETURN_ERROR;
    }
    dst = target.s;
    idx = target.idx;
    kflag = args_has(args, 'k' as u_char);
    dflag = args_has(args, 'd' as u_char);
    sflag = args_has(args, 's' as u_char);
    before = args_has(args, 'b' as u_char);
    if args_has(args, 'a' as u_char) != 0 || before != 0 {
        if !target.wl.is_null() {
            idx = winlink_shuffle_up(dst, target.wl, before);
        } else {
            idx = winlink_shuffle_up(dst, (*dst).curw, before);
        }
        if idx == -1 as ::core::ffi::c_int {
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    if server_link_window(
        src,
        wl,
        dst,
        idx,
        kflag,
        (dflag == 0) as ::core::ffi::c_int,
        &raw mut cause,
    ) != 0 as ::core::ffi::c_int
    {
        cmdq_error_fmt(item, |message| message.c_str(cause));
        free(cause as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if cmd_get_entry(self_0) == &raw const cmd_move_window_entry {
        server_unlink_window(src, wl);
    }
    if sflag == 0
        && options_get_number(
            (*src).options,
            b"renumber-windows\0".as_ptr() as *const ::core::ffi::c_char,
        ) != 0
    {
        session_renumber_windows(src);
    }
    recalculate_sizes();
    return cmd_retval::CMD_RETURN_NORMAL;
}
