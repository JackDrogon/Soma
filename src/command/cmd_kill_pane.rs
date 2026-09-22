use crate::app::core::CoreHandle;
pub use crate::app::server_client::client;
use crate::app::server_client::server_client_remove_pane;
use crate::app::server_fn::{server_kill_pane, server_redraw_window, server_unzoom_window};
pub use crate::command::arguments::args;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_get_target};
pub use crate::format::format_tree;
use crate::format::{format_create, format_defaults, format_expand, format_free, format_true};
use crate::mux::layout::layout_close_pane;
pub use crate::mux::session::session;
use crate::mux::window::window_remove_pane;
pub use crate::mux::window::{window_pane, winlink};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::platform::libc_bindings::free;
pub use crate::platform::libc_bindings::u_char;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_kill_pane_entry: cmd_entry = cmd_entry {
    name: b"kill-pane\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"killp\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"af:t:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-a] [-f filter] [-t target-pane]\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_kill_pane_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_kill_pane_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut wp: *mut window_pane = (*target).wp;
    let mut filter: *const ::core::ffi::c_char = args_get(args, 'f' as u_char);
    if !filter.is_null() && args_has(args, 'a' as u_char) == 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"-f only valid with -a"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_has(args, 'a' as u_char) != 0 {
        return cmd_kill_pane_all(item, filter, io);
    }
    if wp.is_null() {
        cmdq_error_fmt(item, |message| message.bytes(b"no active pane to kill"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    server_kill_pane(wp);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_kill_pane_all(
    mut item: *mut cmdq_item,
    mut filter: *const ::core::ffi::c_char,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut s: *mut session = (*target).s;
    let mut wl: *mut winlink = (*target).wl;
    let mut wp: *mut window_pane = (*target).wp;
    let mut loopwp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut tmpwp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    server_unzoom_window((*wl).window);
    loopwp = (*(*wl).window).panes.tqh_first;
    while !loopwp.is_null() && {
        tmpwp = (*loopwp).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if loopwp != wp {
            if cmd_kill_pane_filter(io.core_handle(), item, s, wl, loopwp, filter) != 0 {
                server_client_remove_pane(loopwp);
                layout_close_pane(loopwp);
                window_remove_pane((*wl).window, loopwp);
            }
        }
        loopwp = tmpwp;
    }
    server_redraw_window((*wl).window);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_kill_pane_filter(
    core: CoreHandle,
    mut item: *mut cmdq_item,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
    mut filter: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut flag: ::core::ffi::c_int = 0;
    if filter.is_null() {
        return 1 as ::core::ffi::c_int;
    }
    ft = format_create(
        core,
        cmdq_get_client(item),
        item,
        FORMAT_NONE,
        0 as ::core::ffi::c_int,
    );
    format_defaults(ft, ::core::ptr::null_mut::<client>(), s, wl, wp);
    expanded = format_expand(ft, filter);
    flag = format_true(expanded);
    free(expanded as *mut ::core::ffi::c_void);
    format_free(ft);
    return flag;
}
