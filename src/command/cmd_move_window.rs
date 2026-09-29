pub use crate::command::cmd_find::FindState;
use std::ptr;

use crate::app::server_fn::{server_link_window, server_status_session, server_unlink_window};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_find::find_target;
use crate::config::options::number as option_number;
use crate::mux::resize::recalculate_sizes;
pub use crate::mux::session::Session;
use crate::mux::session::session_renumber_windows;
pub use crate::mux::window::WinLink;
use crate::mux::window::winlink_shuffle_up;
use crate::platform::bytes::build_c_string_or_fatal;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static cmd_move_window_entry: CommandEntry = CommandEntry {
    name: c"move-window",
    alias: Some(c"movew"),
    args: ArgumentParseSpec {
        template: c"abdkrs:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-abdkr] [-s src-window] [-t dst-window]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::empty(),
    exec: cmd_move_window_exec,
};
pub static cmd_link_window_entry: CommandEntry = CommandEntry {
    name: c"link-window",
    alias: Some(c"linkw"),
    args: ArgumentParseSpec {
        template: c"abdks:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-abdk] [-s src-window] [-t dst-window]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::empty(),
    exec: cmd_move_window_exec,
};
unsafe fn cmd_move_window_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    let source = ctx.source();
    let current = *ctx.current();
    let mut target = FindState::default();
    let target_flag = arguments.get(b't');
    let find_target =
        |target_name, kind, flags| find_target(ctx.core(), ctx.item_id(), current, target_name, kind, flags);
    let mut src: *mut Session = source.session();
    let mut dst: *mut Session = ptr::null_mut();
    let mut wl: *mut WinLink = source.winlink();
    let mut idx: i32 = 0;
    let mut kflag: i32 = 0;
    let mut dflag: i32 = 0;
    let mut sflag: i32 = 0;
    let mut before: i32 = 0;
    if arguments.flag_count(b'r') != 0 {
        let result = match target_flag {
            Some(value) => {
                let value = build_c_string_or_fatal(|output| output.bytes(value));
                find_target(value.as_ptr(), TargetKind::Session, FindFlags::QUIET)
            }
            None => find_target(ptr::null(), TargetKind::Session, FindFlags::QUIET),
        };
        target = result?;
        session_renumber_windows(target.session());
        recalculate_sizes();
        server_status_session(target.session());
        return Ok(CmdFlow::Normal);
    }
    let result = match target_flag {
        Some(value) => {
            let value = build_c_string_or_fatal(|output| output.bytes(value));
            find_target(value.as_ptr(), TargetKind::Window, FindFlags::WINDOW_INDEX)
        }
        None => find_target(ptr::null(), TargetKind::Window, FindFlags::WINDOW_INDEX),
    };
    target = result?;
    dst = target.session();
    idx = target.index;
    kflag = i32::from(arguments.flag_count(b'k') != 0);
    dflag = i32::from(arguments.flag_count(b'd') != 0);
    sflag = i32::from(arguments.flag_count(b's') != 0);
    before = i32::from(arguments.flag_count(b'b') != 0);
    if arguments.flag_count(b'a') != 0 || before != 0 {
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
    let destination_index = (idx != -1).then_some(idx);
    if let Err(cause) = server_link_window(src, wl, dst, destination_index, kflag != 0, dflag == 0) {
        ctx.error_fmt(|message| message.bytes(&cause));
        return Err(CmdError);
    }
    if ptr::eq(command.entry(), &cmd_move_window_entry) {
        server_unlink_window(src, wl);
    }
    if sflag == 0 && option_number(ctx.core(), (*src).option_owner(), b"renumber-windows") != 0 {
        session_renumber_windows(src);
    }
    recalculate_sizes();
    Ok(CmdFlow::Normal)
}
