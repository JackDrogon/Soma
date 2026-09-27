use crate::app::core::CoreHandle;
pub use crate::app::server_client::client;
use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_get_target, cmdq_print_c_str};
pub use crate::format::format_tree;
use crate::format::{format_add, format_create, format_defaults, format_expand, format_free, format_true};
pub use crate::mux::session::session;
use crate::mux::session::{sessions_first, sessions_next};
pub use crate::mux::window::winlink;
use crate::mux::window::{winlinks_first, winlinks_next};
use crate::ui::sort::{sort_criteria, sort_get_panes_window, sort_order, sort_order_from_string};
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
use crate::platform::libc_bindings::free;
pub const FORMAT_NONE: i32 = 0 as i32;
pub static cmd_list_panes_entry: cmd_entry = cmd_entry {
    name: c"list-panes",
    alias: Some(c"lsp"),
    args: args_parse {
        template: c"aF:f:O:rst:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-asr] [-F format] [-f filter] [-O order][-t target-window]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_list_panes_exec,
};
unsafe fn cmd_list_panes_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((&raw const *command).cast_mut());
    let target = cmdq_get_target(item);
    let mut s: *mut session = target.session();
    let mut wl: *mut winlink = target.winlink();
    let mut order: sort_order = sort_order::SORT_ACTIVITY;
    order = sort_order_from_string(args_get(args, 'O' as u8));
    if order.0 == sort_order::SORT_END.0 && args_has(args, 'O' as u8) != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    if args_has(args, b'a') != 0 {
        cmd_list_panes_server(io.core_handle(), args, item);
    } else if args_has(args, 's' as u8) != 0 {
        cmd_list_panes_session(io.core_handle(), args, s, item, 1 as i32);
    } else {
        cmd_list_panes_window(io.core_handle(), args, s, wl, item, 0 as i32);
    }
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_list_panes_server(core: CoreHandle, args: *mut Args, item: *mut cmdq_item) {
    let mut s: *mut session = ptr::null_mut();
    s = sessions_first();
    while !s.is_null() {
        cmd_list_panes_session(core, args, s, item, 2 as i32);
        s = sessions_next(s);
    }
}
unsafe fn cmd_list_panes_session(
    core: CoreHandle,
    args: *mut Args,
    mut s: *mut session,
    mut item: *mut cmdq_item,
    mut r#type: i32,
) {
    let mut wl: *mut winlink = ptr::null_mut();
    wl = winlinks_first(&raw mut (*s).windows);
    while !wl.is_null() {
        cmd_list_panes_window(core, args, s, wl, item, r#type);
        wl = winlinks_next(wl);
    }
}
unsafe fn cmd_list_panes_window(
    core: CoreHandle,
    args: *mut Args,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut item: *mut cmdq_item,
    mut r#type: i32,
) {
    let mut c: *mut client = cmdq_get_client(item);
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut template: *const ::core::ffi::c_char = ptr::null();
    let mut filter: *const ::core::ffi::c_char = ptr::null();
    let mut line: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut flag: i32 = 0;
    let mut sort_crit: sort_criteria = sort_criteria {
        order: sort_order::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ptr::null_mut(),
    };
    template = args_get(args, b'F');
    if template.is_null() {
        match r#type {
            0 => {
                template = b"#{pane_index}: [#{pane_width}x#{pane_height}#{?pane_floating_flag, #{pane_x}#,#{pane_y}#,#{pane_z}}] [history #{history_size}/#{history_limit}, #{history_bytes} bytes] #{pane_id}#{?pane_active, (active),}#{?pane_dead, (dead),}\0"
                    .as_ptr() as *const ::core::ffi::c_char;
            }
            1 => {
                template = b"#{window_index}.#{pane_index}: [#{pane_width}x#{pane_height}#{?pane_floating_flag, #{pane_x}#,#{pane_y}#,#{pane_z}}] [history #{history_size}/#{history_limit}, #{history_bytes} bytes] #{pane_id}#{?pane_active, (active),}#{?pane_dead, (dead),}\0"
                    .as_ptr() as *const ::core::ffi::c_char;
            }
            2 => {
                template = b"#{session_name}:#{window_index}.#{pane_index}: [#{pane_width}x#{pane_height}#{?pane_floating_flag, #{pane_x}#,#{pane_y}#,#{pane_z}}] [history #{history_size}/#{history_limit}, #{history_bytes} bytes] #{pane_id}#{?pane_active, (active),}#{?pane_dead, (dead),}\0"
                    .as_ptr() as *const ::core::ffi::c_char;
            }
            _ => {}
        }
    }
    filter = args_get(args, 'f' as u8);
    sort_crit.order = sort_order_from_string(args_get(args, 'O' as u8));
    sort_crit.reversed = args_has(args, 'r' as u8);
    let winlink = &*wl;
    let panes = sort_get_panes_window(winlink.window(), &raw mut sort_crit);
    let n = panes.len();
    for wp in panes {
        ft = format_create(core, cmdq_get_client(item), item, FORMAT_NONE, 0 as i32);
        format_add(ft, c"line".as_ptr(), |value| write!(value, "{n}"));
        format_defaults(ft, c, s, wl, wp);
        if !filter.is_null() {
            expanded = format_expand(ft, filter);
            flag = format_true(expanded);
            free(expanded as *mut ::core::ffi::c_void);
        } else {
            flag = 1 as i32;
        }
        if flag != 0 {
            line = format_expand(ft, template);
            cmdq_print_c_str(item, line);
            free(line as *mut ::core::ffi::c_void);
        }
        format_free(ft);
    }
}
