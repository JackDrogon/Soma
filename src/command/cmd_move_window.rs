pub use crate::command::cmd_find::cmd_find_state;
use crate::platform::libc_bindings::free;

use crate::app::server_fn::{server_link_window, server_status_session, server_unlink_window};
use crate::command::arguments::Args;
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
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::{CmdEntryFlags, legacy_exec};
pub use crate::platform::libc_bindings::u_char;
pub static cmd_move_window_entry: cmd_entry = cmd_entry {
    name: c"move-window",
    alias: Some(c"movew"),
    args: args_parse {
        template: c"abdkrs:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-abdkr] [-s src-window] [-t dst-window]",
    source: cmd_entry_flag {
        flag: Some(b's'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::empty(),
    exec: legacy_exec!(cmd_move_window_exec),
};
pub static cmd_link_window_entry: cmd_entry = cmd_entry {
    name: c"link-window",
    alias: Some(c"linkw"),
    args: args_parse {
        template: c"abdks:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-abdk] [-s src-window] [-t dst-window]",
    source: cmd_entry_flag {
        flag: Some(b's'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::empty(),
    exec: legacy_exec!(cmd_move_window_exec),
};
unsafe extern "C" fn cmd_move_window_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut source: *mut cmd_find_state = cmdq_get_source(item);
    let mut target: cmd_find_state = cmd_find_state {
        flags: FindFlags::empty(),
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
        if cmd_find_target(&raw mut target, item, tflag, TargetKind::Session, FindFlags::QUIET)
            != 0 as ::core::ffi::c_int
        {
            return cmd_retval::CMD_RETURN_ERROR;
        }
        session_renumber_windows(target.s);
        recalculate_sizes();
        server_status_session(target.s);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if cmd_find_target(&raw mut target, item, tflag, TargetKind::Window, FindFlags::WINDOW_INDEX)
        != 0 as ::core::ffi::c_int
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
        if !target
            .wl
            .is_null()
        {
            idx = winlink_shuffle_up(dst, target.wl, before);
        } else {
            idx = winlink_shuffle_up(dst, (*dst).curw, before);
        }
        if idx == -1 as ::core::ffi::c_int {
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    if server_link_window(src, wl, dst, idx, kflag, (dflag == 0) as ::core::ffi::c_int, &raw mut cause)
        != 0 as ::core::ffi::c_int
    {
        cmdq_error_fmt(item, |message| message.c_str(cause));
        free(cause as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if cmd_get_entry(self_0) == &raw const cmd_move_window_entry {
        server_unlink_window(src, wl);
    }
    if sflag == 0
        && options_get_number((*src).options, b"renumber-windows\0".as_ptr() as *const ::core::ffi::c_char) != 0
    {
        session_renumber_windows(src);
    }
    recalculate_sizes();
    return cmd_retval::CMD_RETURN_NORMAL;
}
