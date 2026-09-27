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
use crate::ui::sort::{
    sort_criteria, sort_get_winlinks, sort_get_winlinks_session, sort_order, sort_order_from_string,
};
use std::{mem, ptr};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
use crate::platform::libc_bindings::free;
pub const FORMAT_NONE: i32 = 0 as i32;
pub const LIST_WINDOWS_WITH_SESSION_TEMPLATE: [::core::ffi::c_char; 127] = unsafe {
    mem::transmute::<
        [u8; 127],
        [::core::ffi::c_char; 127],
    >(
        *b"#{session_name}:#{window_index}: #{window_name}#{window_raw_flags} (#{window_panes} panes) [#{window_width}x#{window_height}] \0",
    )
};
pub static cmd_list_windows_entry: cmd_entry = cmd_entry {
    name: c"list-windows",
    alias: Some(c"lsw"),
    args: args_parse {
        template: c"aF:f:O:rt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-ar] [-F format] [-f filter] [-O order][-t target-session]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_list_windows_exec,
};
unsafe fn cmd_list_windows_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((&raw const *command).cast_mut());
    let target = cmdq_get_target(item);
    let mut c: *mut client = cmdq_get_client(item);
    let mut s: *mut session = ptr::null_mut();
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
    filter = args_get(args, 'f' as u8);
    sort_crit.order = sort_order_from_string(args_get(args, 'O' as u8));
    if sort_crit
        .order
        .0
        == sort_order::SORT_END.0
        && args_has(args, 'O' as u8) != 0
    {
        cmdq_error_fmt(item, |message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    sort_crit.reversed = args_has(args, 'r' as u8);
    let winlinks = if args_has(args, b'a') != 0 {
        if template.is_null() {
            template = LIST_WINDOWS_WITH_SESSION_TEMPLATE.as_ptr();
        }
        sort_get_winlinks(&raw mut sort_crit)
    } else {
        if template.is_null() {
            template = b"#{window_index}: #{window_name}#{window_raw_flags} (#{window_panes} panes) [#{window_width}x#{window_height}] [layout #{window_layout}] #{window_id}#{?window_active, (active),}\0"
            .as_ptr() as *const ::core::ffi::c_char;
        }
        sort_get_winlinks_session(target.session(), &raw mut sort_crit)
    };
    let n = winlinks.len();
    for wl in winlinks {
        let winlink = &*wl;
        s = winlink.session();
        ft = format_create(io.core_handle(), cmdq_get_client(item), item, FORMAT_NONE, 0 as i32);
        format_add(ft, c"line".as_ptr(), |value| write!(value, "{n}"));
        format_defaults(ft, c, s, wl, ptr::null_mut());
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
    Ok(CmdFlow::Normal)
}
