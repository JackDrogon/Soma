use crate::app::server_fn::{server_destroy_session, server_redraw_session};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
pub use crate::format::FormatTree;
use crate::format::format_true;
pub use crate::mux::session::Session;
use crate::mux::session::{
    session_destroy, session_group, session_group_contains, sessions_first, sessions_next,
};
pub use crate::mux::window::WinLink;
use crate::mux::window::{winlinks_first, winlinks_next};
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use bstr::BStr;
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
pub static cmd_kill_session_entry: CommandEntry = CommandEntry {
    name: c"kill-session",
    alias: None,
    args: ArgumentParseSpec {
        template: c"aCgf:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-aCg] [-f filter] [-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_kill_session_exec,
};
unsafe fn cmd_kill_session_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let target = ctx.target();
    let mut s: *mut Session = target.session();
    let mut sloop: *mut Session = ptr::null_mut();
    let mut stmp: *mut Session = ptr::null_mut();
    let mut sg: *mut session_group = ptr::null_mut();
    let mut wl: *mut WinLink = ptr::null_mut();
    let filter = arguments.get(b'f');
    if filter.is_some() && (arguments.flag_count(b'a') == 0 || arguments.flag_count(b'C') != 0) {
        ctx.error_fmt(|message| message.bytes(b"-f only valid with -a"));
        return Err(CmdError);
    }
    if arguments.flag_count(b'C') != 0 {
        wl = winlinks_first(&raw mut (*s).windows);
        while !wl.is_null() {
            let winlink = &*wl;
            let window = &mut *winlink.window();
            window.flags &= !WINDOW_ALERTFLAGS;
            (*wl).flags &= !WINLINK_ALERTFLAGS;
            wl = winlinks_next(wl);
        }
        server_redraw_session(s);
    } else if arguments.flag_count(b'a') != 0 {
        return cmd_kill_session_all(ctx, filter);
    } else if arguments.flag_count(b'g') != 0 && {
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
unsafe fn cmd_kill_session_all(ctx: &CmdCtx<'_, '_>, filter: Option<&BStr>) -> CmdResult {
    let mut s: *mut Session = ctx
        .target()
        .session();
    let mut sloop: *mut Session = ptr::null_mut();
    let mut stmp: *mut Session = ptr::null_mut();
    sloop = sessions_first();
    while !sloop.is_null() && {
        stmp = sessions_next(sloop);
        1 as i32 != 0
    } {
        if sloop != s {
            if cmd_kill_session_filter(ctx, sloop, filter) != 0 {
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
unsafe fn cmd_kill_session_filter(ctx: &CmdCtx<'_, '_>, mut s: *mut Session, filter: Option<&BStr>) -> i32 {
    let Some(filter) = filter else {
        return 1 as i32;
    };
    let mut tree = FormatTree::new(ctx.core_handle(), ctx.client(), ctx.item_id(), FORMAT_NONE, 0 as i32);
    tree.defaults(ptr::null_mut(), s, ptr::null_mut(), ptr::null_mut());
    let expanded = tree.expand(filter);
    let flag = format_true(&expanded) as i32;
    flag
}
