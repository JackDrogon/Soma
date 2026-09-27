use crate::app::server::marked_pane_state;
use crate::app::server_fn::server_redraw_session_group;
use crate::command::arguments::Args;
use crate::command::arguments::args_has;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_source, cmdq_get_target};
use crate::mux::resize::recalculate_sizes;
pub use crate::mux::session::session;
use crate::mux::session::{
    session_group, session_group_contains, session_group_synchronize_from, session_select,
};
pub use crate::mux::window::winlink;
use crate::mux::window::winlink_swap_windows;
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
pub static cmd_swap_window_entry: cmd_entry = cmd_entry {
    name: c"swap-window",
    alias: Some(c"swapw"),
    args: args_parse {
        template: c"ds:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-d] [-s src-window] [-t dst-window]",
    source: cmd_entry_flag {
        flag: Some(b's'),
        r#type: TargetKind::Window,
        flags: FindFlags::DEFAULT_MARKED,
    },
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_swap_window_exec,
};
unsafe fn cmd_swap_window_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((&raw const *command).cast_mut());
    let source = cmdq_get_source(item);
    let target = cmdq_get_target(item);
    let mut src: *mut session = source.session();
    let mut dst: *mut session = target.session();
    let mut sg_src: *mut session_group = ptr::null_mut();
    let mut sg_dst: *mut session_group = ptr::null_mut();
    let mut wl_src: *mut winlink = source.winlink();
    let mut wl_dst: *mut winlink = target.winlink();
    sg_src = session_group_contains(src);
    sg_dst = session_group_contains(dst);
    if src != dst && !sg_src.is_null() && !sg_dst.is_null() && sg_src == sg_dst {
        cmdq_error_fmt(item, |message| message.bytes(b"can't move window, sessions are grouped"));
        return Err(CmdError);
    }
    let destination_winlink = &*wl_dst;
    let source_winlink = &*wl_src;
    if destination_winlink.window() == source_winlink.window() {
        return Ok(CmdFlow::Normal);
    }
    winlink_swap_windows(wl_dst, wl_src);
    let marked = marked_pane_state();
    if marked.winlink() == wl_src {
        marked.set_winlink(wl_dst.as_ref());
    }
    if args_has(args, b'd') != 0 {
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
