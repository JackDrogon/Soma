use crate::app::server::marked_pane;
use crate::app::server_fn::server_redraw_session_group;
pub use crate::command::arguments::args;
use crate::command::arguments::args_has;
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_source, cmdq_get_target};
use crate::mux::resize::recalculate_sizes;
pub use crate::mux::session::session;
use crate::mux::session::{
    session_group, session_group_contains, session_group_synchronize_from, session_select,
};
pub use crate::mux::window::{window, winlink};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::u_char;
pub const CMD_FIND_DEFAULT_MARKED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_swap_window_entry: cmd_entry = cmd_entry {
    name: b"swap-window\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"swapw\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"ds:t:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-d] [-s src-window] [-t dst-window]\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 's' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_WINDOW,
        flags: CMD_FIND_DEFAULT_MARKED,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_WINDOW,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_swap_window_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_swap_window_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut source: *mut cmd_find_state = cmdq_get_source(item);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut src: *mut session = (*source).s;
    let mut dst: *mut session = (*target).s;
    let mut sg_src: *mut session_group = ::core::ptr::null_mut::<session_group>();
    let mut sg_dst: *mut session_group = ::core::ptr::null_mut::<session_group>();
    let mut wl_src: *mut winlink = (*source).wl;
    let mut wl_dst: *mut winlink = (*target).wl;
    let mut w_src: *mut window = ::core::ptr::null_mut::<window>();
    let mut w_dst: *mut window = ::core::ptr::null_mut::<window>();
    sg_src = session_group_contains(src);
    sg_dst = session_group_contains(dst);
    if src != dst && !sg_src.is_null() && !sg_dst.is_null() && sg_src == sg_dst {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"can't move window, sessions are grouped")
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if (*wl_dst).window == (*wl_src).window {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    w_dst = (*wl_dst).window;
    if !(*wl_dst).wentry.tqe_next.is_null() {
        (*(*wl_dst).wentry.tqe_next).wentry.tqe_prev = (*wl_dst).wentry.tqe_prev;
    } else {
        (*w_dst).winlinks.tqh_last = (*wl_dst).wentry.tqe_prev as *mut *mut winlink;
    }
    *(*wl_dst).wentry.tqe_prev = (*wl_dst).wentry.tqe_next;
    w_src = (*wl_src).window;
    if !(*wl_src).wentry.tqe_next.is_null() {
        (*(*wl_src).wentry.tqe_next).wentry.tqe_prev = (*wl_src).wentry.tqe_prev;
    } else {
        (*w_src).winlinks.tqh_last = (*wl_src).wentry.tqe_prev as *mut *mut winlink;
    }
    *(*wl_src).wentry.tqe_prev = (*wl_src).wentry.tqe_next;
    (*wl_dst).window = w_src;
    (*wl_dst).window_key = (*w_src).key;
    (*wl_dst).wentry.tqe_next = ::core::ptr::null_mut::<winlink>();
    (*wl_dst).wentry.tqe_prev = (*w_src).winlinks.tqh_last as *mut *mut winlink;
    *(*w_src).winlinks.tqh_last = wl_dst as *mut winlink;
    (*w_src).winlinks.tqh_last = &raw mut (*wl_dst).wentry.tqe_next as *mut *mut winlink;
    (*wl_src).window = w_dst;
    (*wl_src).window_key = (*w_dst).key;
    (*wl_src).wentry.tqe_next = ::core::ptr::null_mut::<winlink>();
    (*wl_src).wentry.tqe_prev = (*w_dst).winlinks.tqh_last as *mut *mut winlink;
    *(*w_dst).winlinks.tqh_last = wl_src as *mut winlink;
    (*w_dst).winlinks.tqh_last = &raw mut (*wl_src).wentry.tqe_next as *mut *mut winlink;
    if marked_pane.wl == wl_src {
        marked_pane.wl = wl_dst;
    }
    if args_has(args, 'd' as u_char) != 0 {
        session_select(dst, (*wl_dst).idx);
        if src != dst {
            session_select(src, (*wl_src).idx);
        }
    }
    session_group_synchronize_from(src);
    server_redraw_session_group(src);
    if src != dst {
        session_group_synchronize_from(dst);
        server_redraw_session_group(dst);
    }
    recalculate_sizes();
    return cmd_retval::CMD_RETURN_NORMAL;
}
