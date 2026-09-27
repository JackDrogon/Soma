use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_get_target, cmdq_print_data};
pub use crate::format::format_tree;
use crate::format::{format_create, format_defaults, format_free, format_true_bytes};
pub use crate::mux::session::session;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::ui::sort::{sort_criteria, sort_get_clients, sort_order, sort_order_from_string};
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
pub const FORMAT_NONE: i32 = 0 as i32;
pub const LIST_CLIENTS_TEMPLATE: &[u8] = b"#{client_name}: #{session_name} [#{client_width}x#{client_height} #{client_termname}] #{?#{!=:#{client_uid},#{uid}},[user #{?client_user,#{client_user},#{client_uid},}] ,}#{?client_flags,(,}#{client_flags}#{?client_flags,),}";
pub static cmd_list_clients_entry: cmd_entry = cmd_entry {
    name: c"list-clients",
    alias: Some(c"lsc"),
    args: args_parse {
        template: c"F:f:O:rt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-F format] [-f filter] [-O order][-t target-session]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::READ_ONLY.union(CmdEntryFlags::AFTER_HOOK),
    exec: cmd_list_clients_exec,
};
unsafe fn cmd_list_clients_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut s: *mut session = ptr::null_mut();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut sort_crit: sort_criteria = sort_criteria {
        order: sort_order::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ptr::null_mut(),
    };
    if arguments.flag_count(b't') != 0 {
        s = target.session();
    } else {
        s = ptr::null_mut();
    }
    let template: &[u8] = match arguments.get(b'F') {
        Some(template) => template,
        None => LIST_CLIENTS_TEMPLATE,
    };
    let filter = arguments.get(b'f');
    sort_crit.order = match arguments.get(b'O') {
        Some(value) => sort_order_from_string(build_c_string_or_fatal(|output| output.bytes(value)).as_ptr()),
        None => sort_order_from_string(ptr::null()),
    };
    if sort_crit
        .order
        .0
        == sort_order::SORT_END.0
        && arguments.flag_count(b'O') != 0
    {
        cmdq_error_fmt(item, |message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    sort_crit.reversed = arguments.flag_count(b'r') as i32;
    let clients = sort_get_clients(&raw mut sort_crit);
    for (i, client) in clients
        .into_iter()
        .enumerate()
    {
        if !((*client)
            .session
            .is_null()
            || !s.is_null() && s != (*client).session)
        {
            ft = format_create(io.core_handle(), cmdq_get_client(item), item, FORMAT_NONE, 0 as i32);
            // SAFETY: format_create returned an exclusively owned tree; this borrow ends before format_defaults.
            (&mut *ft).add(b"line", |value| write!(value, "{i}"));
            format_defaults(ft, client, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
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
    Ok(CmdFlow::Normal)
}
