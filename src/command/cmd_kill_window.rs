use crate::app::core::CoreHandle;
pub use crate::app::server_client::client;
use crate::app::server_fn::{server_kill_window, server_renumber_all, server_unlink_window};
pub use crate::command::arguments::args;
use crate::command::arguments::{args_get, args_has};
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_get_target};
pub use crate::format::format_tree;
use crate::format::{format_create, format_defaults, format_expand, format_free, format_true};
use crate::mux::resize::recalculate_sizes;
pub use crate::mux::session::session;
use crate::mux::session::session_is_linked;
pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{winlinks_RB_MINMAX, winlinks_RB_NEXT, winlinks_RB_PREV};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::platform::libc_bindings::free;
pub use crate::platform::libc_bindings::{u_char, u_int};
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_kill_window_entry: cmd_entry = cmd_entry {
    name: b"kill-window\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"killw\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"af:t:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-a] [-f filter] [-t target-window]\0".as_ptr() as *const ::core::ffi::c_char,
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
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_kill_window_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_unlink_window_entry: cmd_entry = cmd_entry {
    name: b"unlink-window\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"unlinkw\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"kt:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-k] [-t target-window]\0".as_ptr() as *const ::core::ffi::c_char,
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
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_kill_window_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_kill_window_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut wl: *mut winlink = (*target).wl;
    let mut w: *mut window = (*wl).window;
    let mut s: *mut session = (*target).s;
    let mut filter: *const ::core::ffi::c_char = args_get(args, 'f' as u_char);
    if !filter.is_null() && args_has(args, 'a' as u_char) == 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"-f only valid with -a"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if cmd_get_entry(self_0) == &raw const cmd_unlink_window_entry {
        if args_has(args, 'k' as u_char) == 0 && session_is_linked(s, w) == 0 {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"window only linked to one session")
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
        server_unlink_window(s, wl);
        recalculate_sizes();
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'a' as u_char) != 0 {
        return cmd_kill_window_all(item, filter, io);
    }
    server_kill_window((*wl).window, 1 as ::core::ffi::c_int);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_kill_window_all(
    mut item: *mut cmdq_item,
    mut filter: *const ::core::ffi::c_char,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut s: *mut session = (*target).s;
    let mut wl: *mut winlink = (*target).wl;
    let mut r#loop: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut found: u_int = 0;
    let mut kill_current: u_int = 0;
    if winlinks_RB_PREV(wl).is_null() && winlinks_RB_NEXT(wl).is_null() {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    loop {
        found = 0 as u_int;
        r#loop = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
        while !r#loop.is_null() {
            if (*r#loop).window != (*wl).window
                && cmd_kill_window_filter(io.core_handle(), item, s, r#loop, filter) != 0
            {
                server_kill_window((*r#loop).window, 0 as ::core::ffi::c_int);
                found = found.wrapping_add(1);
                break;
            } else {
                r#loop = winlinks_RB_NEXT(r#loop);
            }
        }
        if found == 0 as u_int {
            break;
        }
    }
    kill_current = 0 as u_int;
    found = kill_current;
    r#loop = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
    while !r#loop.is_null() {
        if (*r#loop).window == (*wl).window {
            found = found.wrapping_add(1);
            if cmd_kill_window_filter(io.core_handle(), item, s, r#loop, filter) != 0 {
                kill_current = 1 as u_int;
            }
        }
        r#loop = winlinks_RB_NEXT(r#loop);
    }
    if kill_current != 0 && found > 1 as u_int {
        server_kill_window((*wl).window, 0 as ::core::ffi::c_int);
    }
    server_renumber_all();
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_kill_window_filter(
    core: CoreHandle,
    mut item: *mut cmdq_item,
    mut s: *mut session,
    mut wl: *mut winlink,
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
    format_defaults(
        ft,
        ::core::ptr::null_mut::<client>(),
        s,
        wl,
        ::core::ptr::null_mut::<window_pane>(),
    );
    expanded = format_expand(ft, filter);
    flag = format_true(expanded);
    free(expanded as *mut ::core::ffi::c_void);
    format_free(ft);
    return flag;
}
