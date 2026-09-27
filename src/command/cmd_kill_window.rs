use crate::app::core::CoreHandle;
use crate::app::server_fn::{server_kill_window, server_renumber_all, server_unlink_window};
use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_get_target};
pub use crate::format::format_tree;
use crate::format::{format_create, format_defaults, format_expand, format_free, format_true};
use crate::mux::resize::recalculate_sizes;
pub use crate::mux::session::session;
use crate::mux::session::session_is_linked;
pub use crate::mux::window::{window, winlink};
use crate::mux::window::{winlinks_first, winlinks_next, winlinks_prev};
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::platform::libc_bindings::free;
pub const FORMAT_NONE: i32 = 0 as i32;
use crate::command::cmd::CmdEntryFlags;
pub static cmd_kill_window_entry: cmd_entry = cmd_entry {
    name: c"kill-window",
    alias: Some(c"killw"),
    args: args_parse {
        template: c"af:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-a] [-f filter] [-t target-window]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_kill_window_exec,
};
pub static cmd_unlink_window_entry: cmd_entry = cmd_entry {
    name: c"unlink-window",
    alias: Some(c"unlinkw"),
    args: args_parse {
        template: c"kt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-k] [-t target-window]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_kill_window_exec,
};
unsafe fn cmd_kill_window_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut wl: *mut winlink = target.winlink();
    let winlink = &*wl;
    let mut w: *mut window = winlink.window();
    let mut s: *mut session = target.session();
    let mut filter: *const ::core::ffi::c_char = args_get(args, 'f' as u8);
    if !filter.is_null() && args_has(args, b'a') == 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"-f only valid with -a"));
        return Err(CmdError);
    }
    if ptr::eq(command.entry(), &cmd_unlink_window_entry) {
        if args_has(args, 'k' as u8) == 0 && session_is_linked(s, w) == 0 {
            cmdq_error_fmt(item, |message| message.bytes(b"window only linked to one session"));
            return Err(CmdError);
        }
        server_unlink_window(s, wl);
        recalculate_sizes();
        return Ok(CmdFlow::Normal);
    }
    if args_has(args, b'a') != 0 {
        return cmd_kill_window_all(item, filter, io);
    }
    server_kill_window(w, 1 as i32);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_kill_window_all(
    mut item: *mut cmdq_item,
    mut filter: *const ::core::ffi::c_char,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let target = cmdq_get_target(item);
    let mut s: *mut session = target.session();
    let mut wl: *mut winlink = target.winlink();
    let mut r#loop: *mut winlink = ptr::null_mut();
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
            if loop_window != target_window
                && cmd_kill_window_filter(io.core_handle(), item, s, r#loop, filter) != 0
            {
                server_kill_window(loop_window, 0 as i32);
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
            if cmd_kill_window_filter(io.core_handle(), item, s, r#loop, filter) != 0 {
                kill_current = 1 as u32;
            }
        }
        r#loop = winlinks_next(r#loop);
    }
    if kill_current != 0 && found > 1 as u32 {
        server_kill_window(target_window, 0 as i32);
    }
    server_renumber_all();
    Ok(CmdFlow::Normal)
}
unsafe extern "C" fn cmd_kill_window_filter(
    core: CoreHandle,
    mut item: *mut cmdq_item,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut filter: *const ::core::ffi::c_char,
) -> i32 {
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut flag: i32 = 0;
    if filter.is_null() {
        return 1 as i32;
    }
    ft = format_create(core, cmdq_get_client(item), item, FORMAT_NONE, 0 as i32);
    format_defaults(ft, ptr::null_mut(), s, wl, ptr::null_mut());
    expanded = format_expand(ft, filter);
    flag = format_true(expanded);
    free(expanded as *mut ::core::ffi::c_void);
    format_free(ft);
    return flag;
}
