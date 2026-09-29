use crate::app::server_client::server_client_remove_pane;
use crate::app::server_fn::{server_kill_pane, server_redraw_window, server_unzoom_window};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
pub use crate::format::FormatTree;
use crate::format::format_true;
use crate::mux::layout::layout_close_pane;
pub use crate::mux::session::Session;
pub use crate::mux::window::{Pane, WinLink};
use crate::mux::window::{window_pane_first, window_pane_next, window_remove_pane};
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
use bstr::BStr;
pub const FORMAT_NONE: i32 = 0 as i32;
pub static cmd_kill_pane_entry: CommandEntry = CommandEntry {
    name: c"kill-pane",
    alias: Some(c"killp"),
    args: ArgumentParseSpec {
        template: c"af:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-a] [-f filter] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_kill_pane_exec,
};
unsafe fn cmd_kill_pane_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    let target = ctx.target();
    let mut wp: *mut Pane = target.pane();
    let filter = arguments.get(b'f');
    if filter.is_some() && arguments.flag_count(b'a') == 0 {
        ctx.error_fmt(|message| message.bytes(b"-f only valid with -a"));
        return Err(CmdError);
    }
    if arguments.flag_count(b'a') != 0 {
        return cmd_kill_pane_all(ctx, filter);
    }
    if wp.is_null() {
        ctx.error_fmt(|message| message.bytes(b"no active pane to kill"));
        return Err(CmdError);
    }
    server_kill_pane(wp);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_kill_pane_all(ctx: &CmdCtx<'_, '_>, filter: Option<&BStr>) -> CmdResult {
    let target = ctx.target();
    let mut s: *mut Session = target.session();
    let mut wl: *mut WinLink = target.winlink();
    let mut wp: *mut Pane = target.pane();
    let mut loopwp: *mut Pane = ptr::null_mut();
    let mut tmpwp: *mut Pane = ptr::null_mut();
    let winlink = &*wl;
    let window = winlink.window();
    server_unzoom_window(window);
    loopwp = window_pane_first(window);
    while !loopwp.is_null() && {
        tmpwp = window_pane_next(window, loopwp);
        1 as i32 != 0
    } {
        if loopwp != wp {
            if cmd_kill_pane_filter(ctx, s, wl, loopwp, filter) != 0 {
                server_client_remove_pane(loopwp);
                layout_close_pane(loopwp);
                window_remove_pane(window, loopwp);
            }
        }
        loopwp = tmpwp;
    }
    server_redraw_window(window);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_kill_pane_filter(
    ctx: &CmdCtx<'_, '_>,
    mut s: *mut Session,
    mut wl: *mut WinLink,
    mut wp: *mut Pane,
    filter: Option<&BStr>,
) -> i32 {
    let Some(filter) = filter else {
        return 1 as i32;
    };
    let mut tree = FormatTree::new(ctx.core_handle(), ctx.client(), ctx.item_id(), FORMAT_NONE, 0 as i32);
    tree.defaults(ptr::null_mut(), s, wl, wp);
    let expanded = tree.expand(filter);
    let flag = format_true(&expanded) as i32;
    flag
}
