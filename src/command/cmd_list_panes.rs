use crate::app::core::CoreHandle;
pub use crate::app::server_client::client;
use crate::command::arguments::Args;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_get_target, cmdq_print_data};
pub use crate::format::format_tree;
use crate::format::{format_create, format_defaults, format_free, format_true_bytes};
pub use crate::mux::session::session;
use crate::mux::session::{sessions_first, sessions_next};
pub use crate::mux::window::winlink;
use crate::mux::window::{winlinks_first, winlinks_next};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::ui::sort::{sort_criteria, sort_get_panes_window, sort_order, sort_order_from_string};
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
pub const FORMAT_NONE: i32 = 0 as i32;
const WINDOW_PANES_TEMPLATE: &[u8] = b"#{pane_index}: [#{pane_width}x#{pane_height}#{?pane_floating_flag, #{pane_x}#,#{pane_y}#,#{pane_z}}] [history #{history_size}/#{history_limit}, #{history_bytes} bytes] #{pane_id}#{?pane_active, (active),}#{?pane_dead, (dead),}";
const SESSION_PANES_TEMPLATE: &[u8] = b"#{window_index}.#{pane_index}: [#{pane_width}x#{pane_height}#{?pane_floating_flag, #{pane_x}#,#{pane_y}#,#{pane_z}}] [history #{history_size}/#{history_limit}, #{history_bytes} bytes] #{pane_id}#{?pane_active, (active),}#{?pane_dead, (dead),}";
const SERVER_PANES_TEMPLATE: &[u8] = b"#{session_name}:#{window_index}.#{pane_index}: [#{pane_width}x#{pane_height}#{?pane_floating_flag, #{pane_x}#,#{pane_y}#,#{pane_z}}] [history #{history_size}/#{history_limit}, #{history_bytes} bytes] #{pane_id}#{?pane_active, (active),}#{?pane_dead, (dead),}";
#[derive(Copy, Clone)]
enum ListPanesScope {
    Window,
    Session,
    Server,
}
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
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((&raw const *command).cast_mut());
    let target = cmdq_get_target(item);
    let mut s: *mut session = target.session();
    let mut wl: *mut winlink = target.winlink();
    let order = match arguments.get(b'O') {
        Some(value) => sort_order_from_string(build_c_string_or_fatal(|output| output.bytes(value)).as_ptr()),
        None => sort_order_from_string(ptr::null()),
    };
    if order.0 == sort_order::SORT_END.0 && arguments.flag_count(b'O') != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    if arguments.flag_count(b'a') != 0 {
        cmd_list_panes_server(io.core_handle(), arguments, item);
    } else if arguments.flag_count(b's') != 0 {
        cmd_list_panes_session(io.core_handle(), arguments, s, item, ListPanesScope::Session);
    } else {
        cmd_list_panes_window(io.core_handle(), arguments, s, wl, item, ListPanesScope::Window);
    }
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_list_panes_server(core: CoreHandle, arguments: &Args, item: *mut cmdq_item) {
    let mut s: *mut session = ptr::null_mut();
    s = sessions_first();
    while !s.is_null() {
        cmd_list_panes_session(core, arguments, s, item, ListPanesScope::Server);
        s = sessions_next(s);
    }
}
unsafe fn cmd_list_panes_session(
    core: CoreHandle,
    arguments: &Args,
    mut s: *mut session,
    mut item: *mut cmdq_item,
    scope: ListPanesScope,
) {
    let mut wl: *mut winlink = ptr::null_mut();
    wl = winlinks_first(&raw mut (*s).windows);
    while !wl.is_null() {
        cmd_list_panes_window(core, arguments, s, wl, item, scope);
        wl = winlinks_next(wl);
    }
}
unsafe fn cmd_list_panes_window(
    core: CoreHandle,
    arguments: &Args,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut item: *mut cmdq_item,
    scope: ListPanesScope,
) {
    let mut c: *mut client = cmdq_get_client(item);
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut sort_crit: sort_criteria = sort_criteria {
        order: sort_order::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ptr::null_mut(),
    };
    let template: &[u8] = match arguments.get(b'F') {
        Some(template) => template,
        None => match scope {
            ListPanesScope::Window => WINDOW_PANES_TEMPLATE,
            ListPanesScope::Session => SESSION_PANES_TEMPLATE,
            ListPanesScope::Server => SERVER_PANES_TEMPLATE,
        },
    };
    let filter = arguments.get(b'f');
    sort_crit.order = match arguments.get(b'O') {
        Some(value) => sort_order_from_string(build_c_string_or_fatal(|output| output.bytes(value)).as_ptr()),
        None => sort_order_from_string(ptr::null()),
    };
    sort_crit.reversed = arguments.flag_count(b'r') as i32;
    let winlink = &*wl;
    let panes = sort_get_panes_window(winlink.window(), &raw mut sort_crit);
    let n = panes.len();
    for wp in panes {
        ft = format_create(core, cmdq_get_client(item), item, FORMAT_NONE, 0 as i32);
        // SAFETY: format_create returned an exclusively owned tree; this borrow ends before format_defaults.
        (&mut *ft).add(b"line", |value| write!(value, "{n}"));
        format_defaults(ft, c, s, wl, wp);
        // SAFETY: format_defaults has returned, so this is the only live tree reference.
        let tree = &mut *ft;
        let visible = if let Some(filter) = filter {
            format_true_bytes(&tree.expand(filter))
        } else {
            true
        };
        if visible {
            let line = tree.expand(template);
            cmdq_print_data(item, &line);
        }
        format_free(ft);
    }
}
