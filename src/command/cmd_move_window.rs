pub use crate::command::cmd_find::cmd_find_state;
use crate::platform::libc_bindings::free;
use std::ptr;

use crate::app::server_fn::{server_link_window, server_status_session, server_unlink_window};
use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_find::cmd_find_target;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_source};
use crate::config::options::options_get_number;
use crate::mux::resize::recalculate_sizes;
pub use crate::mux::session::session;
use crate::mux::session::session_renumber_windows;
pub use crate::mux::window::winlink;
use crate::mux::window::winlink_shuffle_up;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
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
    exec: cmd_move_window_exec,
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
    exec: cmd_move_window_exec,
};
unsafe fn cmd_move_window_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    let source = cmdq_get_source(item);
    let mut target = cmd_find_state::default();
    let tflag: *const ::core::ffi::c_char = args_get(args, b't');
    let mut src: *mut session = source.session();
    let mut dst: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = source.winlink();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut idx: i32 = 0;
    let mut kflag: i32 = 0;
    let mut dflag: i32 = 0;
    let mut sflag: i32 = 0;
    let mut before: i32 = 0;
    if args_has(args, 'r' as u8) != 0 {
        if cmd_find_target(&mut target, item, tflag, TargetKind::Session, FindFlags::QUIET) != 0 as i32 {
            return Err(CmdError);
        }
        session_renumber_windows(target.session());
        recalculate_sizes();
        server_status_session(target.session());
        return Ok(CmdFlow::Normal);
    }
    if cmd_find_target(&mut target, item, tflag, TargetKind::Window, FindFlags::WINDOW_INDEX) != 0 as i32 {
        return Err(CmdError);
    }
    dst = target.session();
    idx = target.index;
    kflag = args_has(args, 'k' as u8);
    dflag = args_has(args, b'd');
    sflag = args_has(args, 's' as u8);
    before = args_has(args, 'b' as u8);
    if args_has(args, b'a') != 0 || before != 0 {
        if !target
            .winlink()
            .is_null()
        {
            idx = winlink_shuffle_up(dst, target.winlink(), before);
        } else {
            let destination_session = &*dst;
            idx = winlink_shuffle_up(dst, destination_session.current(), before);
        }
        if idx == -1 as i32 {
            return Err(CmdError);
        }
    }
    if server_link_window(src, wl, dst, idx, kflag, (dflag == 0) as i32, &raw mut cause) != 0 as i32 {
        cmdq_error_fmt(item, |message| message.c_str(cause));
        free(cause as *mut ::core::ffi::c_void);
        return Err(CmdError);
    }
    if ptr::eq(command.entry(), &cmd_move_window_entry) {
        server_unlink_window(src, wl);
    }
    if sflag == 0
        && options_get_number((*src).options, b"renumber-windows\0".as_ptr() as *const ::core::ffi::c_char) != 0
    {
        session_renumber_windows(src);
    }
    recalculate_sizes();
    Ok(CmdFlow::Normal)
}
