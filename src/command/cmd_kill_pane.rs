use crate::app::core::CoreHandle;
use crate::app::server_client::server_client_remove_pane;
use crate::app::server_fn::{server_kill_pane, server_redraw_window, server_unzoom_window};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_get_target};
pub use crate::format::format_tree;
use crate::format::{format_create, format_defaults, format_free, format_true_bytes};
use crate::mux::layout::layout_close_pane;
pub use crate::mux::session::session;
pub use crate::mux::window::{window_pane, winlink};
use crate::mux::window::{window_pane_first, window_pane_next, window_remove_pane};
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
use bstr::BStr;
pub const FORMAT_NONE: i32 = 0 as i32;
pub static cmd_kill_pane_entry: cmd_entry = cmd_entry {
    name: c"kill-pane",
    alias: Some(c"killp"),
    args: args_parse {
        template: c"af:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-a] [-f filter] [-t target-pane]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_kill_pane_exec,
};
unsafe fn cmd_kill_pane_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut wp: *mut window_pane = target.pane();
    let filter = arguments.get(b'f');
    if filter.is_some() && arguments.flag_count(b'a') == 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"-f only valid with -a"));
        return Err(CmdError);
    }
    if arguments.flag_count(b'a') != 0 {
        return cmd_kill_pane_all(item, filter, io);
    }
    if wp.is_null() {
        cmdq_error_fmt(item, |message| message.bytes(b"no active pane to kill"));
        return Err(CmdError);
    }
    server_kill_pane(wp);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_kill_pane_all(
    mut item: *mut cmdq_item,
    filter: Option<&BStr>,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let target = cmdq_get_target(item);
    let mut s: *mut session = target.session();
    let mut wl: *mut winlink = target.winlink();
    let mut wp: *mut window_pane = target.pane();
    let mut loopwp: *mut window_pane = ptr::null_mut();
    let mut tmpwp: *mut window_pane = ptr::null_mut();
    let winlink = &*wl;
    let window = winlink.window();
    server_unzoom_window(window);
    loopwp = window_pane_first(window);
    while !loopwp.is_null() && {
        tmpwp = window_pane_next(window, loopwp);
        1 as i32 != 0
    } {
        if loopwp != wp {
            if cmd_kill_pane_filter(io.core_handle(), item, s, wl, loopwp, filter) != 0 {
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
    core: CoreHandle,
    mut item: *mut cmdq_item,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
    filter: Option<&BStr>,
) -> i32 {
    let mut ft: *mut format_tree = ptr::null_mut();
    let Some(filter) = filter else {
        return 1 as i32;
    };
    ft = format_create(core, cmdq_get_client(item), item, FORMAT_NONE, 0 as i32);
    format_defaults(ft, ptr::null_mut(), s, wl, wp);
    // SAFETY: format_create returned an exclusively owned tree, freed below after this borrow ends.
    let tree = &mut *ft;
    let expanded = tree.expand(filter);
    let flag = format_true_bytes(&expanded) as i32;
    format_free(ft);
    flag
}
