use crate::app::server_fn::{server_kill_window, server_renumber_all, server_unlink_window};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
pub use crate::format::FormatTree;
use crate::format::format_true;
use crate::mux::resize::recalculate_sizes;
pub use crate::mux::session::Session;
use crate::mux::session::session_is_linked;
pub use crate::mux::window::{WinLink, Window};
use crate::mux::window::{winlinks_first, winlinks_next, winlinks_prev};
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use bstr::BStr;
pub const FORMAT_NONE: i32 = 0 as i32;
use crate::command::cmd::CmdEntryFlags;
pub static cmd_kill_window_entry: CommandEntry = CommandEntry {
    name: c"kill-window",
    alias: Some(c"killw"),
    args: ArgumentParseSpec {
        template: c"af:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-a] [-f filter] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_kill_window_exec,
};
pub static cmd_unlink_window_entry: CommandEntry = CommandEntry {
    name: c"unlink-window",
    alias: Some(c"unlinkw"),
    args: ArgumentParseSpec {
        template: c"kt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-k] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_kill_window_exec,
};
unsafe fn cmd_kill_window_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    let target = ctx.target();
    let mut wl: *mut WinLink = target.winlink();
    let winlink = &*wl;
    let mut w: *mut Window = winlink.window();
    let mut s: *mut Session = target.session();
    let filter = arguments.get(b'f');
    if filter.is_some() && arguments.flag_count(b'a') == 0 {
        ctx.error_fmt(|message| message.bytes(b"-f only valid with -a"));
        return Err(CmdError);
    }
    if ptr::eq(command.entry(), &cmd_unlink_window_entry) {
        if arguments.flag_count(b'k') == 0 && session_is_linked(s, w) == 0 {
            ctx.error_fmt(|message| message.bytes(b"window only linked to one session"));
            return Err(CmdError);
        }
        server_unlink_window(s, wl);
        recalculate_sizes();
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b'a') != 0 {
        return cmd_kill_window_all(ctx, filter);
    }
    server_kill_window(w, true);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_kill_window_all(ctx: &CmdCtx<'_, '_>, filter: Option<&BStr>) -> CmdResult {
    let target = ctx.target();
    let mut s: *mut Session = target.session();
    let mut wl: *mut WinLink = target.winlink();
    let mut r#loop: *mut WinLink = ptr::null_mut();
    let mut found: u32 = 0;
    let mut kill_current: u32 = 0;
    let target_window = {
        let target_winlink = &*wl;
        target_winlink.window()
    };
    if winlinks_prev(wl).is_null() && winlinks_next(wl).is_null() {
        return Ok(CmdFlow::Normal);
    }
    loop {
        found = 0 as u32;
        r#loop = winlinks_first(&raw mut (*s).windows);
        while !r#loop.is_null() {
            let loop_window = {
                let loop_winlink = &*r#loop;
                loop_winlink.window()
            };
            if loop_window != target_window && cmd_kill_window_filter(ctx, s, r#loop, filter) != 0 {
                server_kill_window(loop_window, false);
                found += 1;
                break;
            } else {
                r#loop = winlinks_next(r#loop);
            }
        }
        if found == 0 as u32 {
            break;
        }
    }
    kill_current = 0 as u32;
    found = kill_current;
    r#loop = winlinks_first(&raw mut (*s).windows);
    while !r#loop.is_null() {
        let loop_window = {
            let loop_winlink = &*r#loop;
            loop_winlink.window()
        };
        if loop_window == target_window {
            found += 1;
            if cmd_kill_window_filter(ctx, s, r#loop, filter) != 0 {
                kill_current = 1 as u32;
            }
        }
        r#loop = winlinks_next(r#loop);
    }
    if kill_current != 0 && found > 1 as u32 {
        server_kill_window(target_window, false);
    }
    server_renumber_all();
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_kill_window_filter(
    ctx: &CmdCtx<'_, '_>,
    mut s: *mut Session,
    mut wl: *mut WinLink,
    filter: Option<&BStr>,
) -> i32 {
    let Some(filter) = filter else {
        return 1 as i32;
    };
    let mut tree = FormatTree::new(ctx.core_handle(), ctx.client(), ctx.item_id(), FORMAT_NONE, 0 as i32);
    tree.defaults(ptr::null_mut(), s, wl, ptr::null_mut());
    let expanded = tree.expand(filter);
    let flag = format_true(&expanded) as i32;
    flag
}
