use crate::app::core::CoreHandle;
pub use crate::app::server_client::client;
use crate::app::server_fn::{server_destroy_session, server_redraw_session};
pub use crate::command::arguments::args;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_get_target};
pub use crate::format::format_tree;
use crate::format::{format_create, format_defaults, format_expand, format_free, format_true};
pub use crate::mux::session::session;
use crate::mux::session::{
    session_destroy, session_group, session_group_contains, sessions, sessions_RB_MINMAX,
    sessions_RB_NEXT,
};
pub use crate::mux::window::{window_pane, winlink};
use crate::mux::window::{winlinks_RB_MINMAX, winlinks_RB_NEXT};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::platform::libc_bindings::free;
pub use crate::platform::libc_bindings::u_char;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const WINDOW_BELL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINDOW_ACTIVITY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const WINDOW_SILENCE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const WINDOW_ALERTFLAGS: ::core::ffi::c_int = WINDOW_BELL | WINDOW_ACTIVITY | WINDOW_SILENCE;
pub const WINLINK_BELL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINLINK_ACTIVITY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const WINLINK_SILENCE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const WINLINK_ALERTFLAGS: ::core::ffi::c_int =
    WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_kill_session_entry: cmd_entry = cmd_entry {
    name: b"kill-session\0".as_ptr() as *const ::core::ffi::c_char,
    alias: ::core::ptr::null::<::core::ffi::c_char>(),
    args: args_parse {
        template: b"aCgf:t:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-aCg] [-f filter] [-t target-session]\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_SESSION,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_kill_session_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_kill_session_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut s: *mut session = (*target).s;
    let mut sloop: *mut session = ::core::ptr::null_mut::<session>();
    let mut stmp: *mut session = ::core::ptr::null_mut::<session>();
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut filter: *const ::core::ffi::c_char = args_get(args, 'f' as u_char);
    if !filter.is_null()
        && (args_has(args, 'a' as u_char) == 0 || args_has(args, 'C' as u_char) != 0)
    {
        cmdq_error_fmt(item, |message| message.bytes(b"-f only valid with -a"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_has(args, 'C' as u_char) != 0 {
        wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
        while !wl.is_null() {
            (*(*wl).window).flags &= !WINDOW_ALERTFLAGS;
            (*wl).flags &= !WINLINK_ALERTFLAGS;
            wl = winlinks_RB_NEXT(wl);
        }
        server_redraw_session(s);
    } else if args_has(args, 'a' as u_char) != 0 {
        return cmd_kill_session_all(item, filter, io);
    } else if args_has(args, 'g' as u_char) != 0 && {
        sg = session_group_contains(s);
        !sg.is_null()
    } {
        sloop = (*sg).sessions.tqh_first as *mut session;
        while !sloop.is_null() && {
            stmp = (*sloop).gentry.tqe_next;
            1 as ::core::ffi::c_int != 0
        } {
            server_destroy_session(sloop);
            session_destroy(
                sloop,
                1 as ::core::ffi::c_int,
                b"cmd_kill_session_exec\0".as_ptr() as *const ::core::ffi::c_char,
            );
            sloop = stmp;
        }
    } else {
        server_destroy_session(s);
        session_destroy(
            s,
            1 as ::core::ffi::c_int,
            b"cmd_kill_session_exec\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_kill_session_all(
    mut item: *mut cmdq_item,
    mut filter: *const ::core::ffi::c_char,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut s: *mut session = (*cmdq_get_target(item)).s;
    let mut sloop: *mut session = ::core::ptr::null_mut::<session>();
    let mut stmp: *mut session = ::core::ptr::null_mut::<session>();
    sloop = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !sloop.is_null() && {
        stmp = sessions_RB_NEXT(sloop);
        1 as ::core::ffi::c_int != 0
    } {
        if sloop != s {
            if cmd_kill_session_filter(io.core_handle(), item, sloop, filter) != 0 {
                server_destroy_session(sloop);
                session_destroy(
                    sloop,
                    1 as ::core::ffi::c_int,
                    b"cmd_kill_session_all\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
        }
        sloop = stmp;
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_kill_session_filter(
    core: CoreHandle,
    mut item: *mut cmdq_item,
    mut s: *mut session,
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
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
    expanded = format_expand(ft, filter);
    flag = format_true(expanded);
    free(expanded as *mut ::core::ffi::c_void);
    format_free(ft);
    return flag;
}
