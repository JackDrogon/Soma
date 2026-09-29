use crate::app::server::{marked_pane_state, update_marked_pane_state};
use crate::app::server_fn::server_redraw_session_group;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::mux::resize::recalculate_sizes;
pub use crate::mux::session::Session;
use crate::mux::session::{
    session_group, session_group_contains, session_group_synchronize_from, session_select,
};
pub use crate::mux::window::WinLink;
use crate::mux::window::winlink_swap_windows;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static cmd_swap_window_entry: CommandEntry = CommandEntry {
    name: c"swap-window",
    alias: Some(c"swapw"),
    args: ArgumentParseSpec {
        template: c"ds:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-d] [-s src-window] [-t dst-window]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Window,
        flags: FindFlags::DEFAULT_MARKED,
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_swap_window_exec,
};
unsafe fn cmd_swap_window_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((&raw const *command).cast_mut());
    let source = ctx.source();
    let target = ctx.target();
    let mut src: *mut Session = source.session();
    let mut dst: *mut Session = target.session();
    let mut sg_src: *mut session_group = ptr::null_mut();
    let mut sg_dst: *mut session_group = ptr::null_mut();
    let mut wl_src: *mut WinLink = source.winlink();
    let mut wl_dst: *mut WinLink = target.winlink();
    sg_src = session_group_contains(src);
    sg_dst = session_group_contains(dst);
    if src != dst && !sg_src.is_null() && !sg_dst.is_null() && sg_src == sg_dst {
        ctx.error_fmt(|message| message.bytes(b"can't move window, sessions are grouped"));
        return Err(CmdError);
    }
    let destination_winlink = &*wl_dst;
    let source_winlink = &*wl_src;
    if destination_winlink.window() == source_winlink.window() {
        return Ok(CmdFlow::Normal);
    }
    winlink_swap_windows(wl_dst, wl_src);
    if marked_pane_state().winlink() == wl_src {
        update_marked_pane_state(|marked| marked.set_winlink(wl_dst.as_ref()));
    }
    if arguments.flag_count(b'd') != 0 {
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
    Ok(CmdFlow::Normal)
}
