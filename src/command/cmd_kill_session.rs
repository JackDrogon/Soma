use crate::app::core::CoreHandle;
use crate::app::server_fn::{server_destroy_session, server_redraw_session};
use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_get_target};
pub use crate::format::format_tree;
use crate::format::{format_create, format_defaults, format_expand, format_free, format_true};
pub use crate::mux::session::session;
use crate::mux::session::{
    session_destroy, session_group, session_group_contains, sessions_first, sessions_next,
};
pub use crate::mux::window::winlink;
use crate::mux::window::{winlinks_first, winlinks_next};
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::platform::libc_bindings::free;
pub const WINDOW_BELL: i32 = 0x1 as i32;
pub const WINDOW_ACTIVITY: i32 = 0x2 as i32;
pub const WINDOW_SILENCE: i32 = 0x4 as i32;
pub const WINDOW_ALERTFLAGS: i32 = WINDOW_BELL | WINDOW_ACTIVITY | WINDOW_SILENCE;
pub const WINLINK_BELL: i32 = 0x1 as i32;
pub const WINLINK_ACTIVITY: i32 = 0x2 as i32;
pub const WINLINK_SILENCE: i32 = 0x4 as i32;
pub const WINLINK_ALERTFLAGS: i32 = WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const FORMAT_NONE: i32 = 0 as i32;
use crate::command::cmd::CmdEntryFlags;
pub static cmd_kill_session_entry: cmd_entry = cmd_entry {
    name: c"kill-session",
    alias: None,
    args: args_parse {
        template: c"aCgf:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-aCg] [-f filter] [-t target-session]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_kill_session_exec,
};
unsafe fn cmd_kill_session_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut s: *mut session = target.session();
    let mut sloop: *mut session = ptr::null_mut();
    let mut stmp: *mut session = ptr::null_mut();
    let mut sg: *mut session_group = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut filter: *const ::core::ffi::c_char = args_get(args, 'f' as u8);
    if !filter.is_null() && (args_has(args, b'a') == 0 || args_has(args, 'C' as u8) != 0) {
        cmdq_error_fmt(item, |message| message.bytes(b"-f only valid with -a"));
        return Err(CmdError);
    }
    if args_has(args, 'C' as u8) != 0 {
        wl = winlinks_first(&raw mut (*s).windows);
        while !wl.is_null() {
            let winlink = &*wl;
            let window = &mut *winlink.window();
            window.flags &= !WINDOW_ALERTFLAGS;
            (*wl).flags &= !WINLINK_ALERTFLAGS;
            wl = winlinks_next(wl);
        }
        server_redraw_session(s);
    } else if args_has(args, b'a') != 0 {
        return cmd_kill_session_all(item, filter, io);
    } else if args_has(args, 'g' as u8) != 0 && {
        sg = session_group_contains(s);
        !sg.is_null()
    } {
        sloop = crate::mux::session::session_group_member(sg, 0);
        while !sloop.is_null() && {
            stmp = crate::mux::session::session_group_next_member(sg, sloop);
            1 as i32 != 0
        } {
            server_destroy_session(sloop);
            session_destroy(sloop, 1 as i32, b"cmd_kill_session_exec\0".as_ptr() as *const ::core::ffi::c_char);
            sloop = stmp;
        }
    } else {
        server_destroy_session(s);
        session_destroy(s, 1 as i32, b"cmd_kill_session_exec\0".as_ptr() as *const ::core::ffi::c_char);
    }
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_kill_session_all(
    mut item: *mut cmdq_item,
    mut filter: *const ::core::ffi::c_char,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut s: *mut session = cmdq_get_target(item).session();
    let mut sloop: *mut session = ptr::null_mut();
    let mut stmp: *mut session = ptr::null_mut();
    sloop = sessions_first();
    while !sloop.is_null() && {
        stmp = sessions_next(sloop);
        1 as i32 != 0
    } {
        if sloop != s {
            if cmd_kill_session_filter(io.core_handle(), item, sloop, filter) != 0 {
                server_destroy_session(sloop);
                session_destroy(
                    sloop,
                    1 as i32,
                    b"cmd_kill_session_all\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
        }
        sloop = stmp;
    }
    Ok(CmdFlow::Normal)
}
unsafe extern "C" fn cmd_kill_session_filter(
    core: CoreHandle,
    mut item: *mut cmdq_item,
    mut s: *mut session,
    mut filter: *const ::core::ffi::c_char,
) -> i32 {
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut flag: i32 = 0;
    if filter.is_null() {
        return 1 as i32;
    }
    ft = format_create(core, cmdq_get_client(item), item, FORMAT_NONE, 0 as i32);
    format_defaults(ft, ptr::null_mut(), s, ptr::null_mut(), ptr::null_mut());
    expanded = format_expand(ft, filter);
    flag = format_true(expanded);
    free(expanded as *mut ::core::ffi::c_void);
    format_free(ft);
    return flag;
}
