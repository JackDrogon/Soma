use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::format::FormatTree;
use crate::format::format_true;
pub use crate::mux::session::Session;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::ui::sort::{SortCriteria, SortOrder, sort_get_clients, sort_order_from_string};
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub const FORMAT_NONE: i32 = 0 as i32;
pub const LIST_CLIENTS_TEMPLATE: &[u8] = b"#{client_name}: #{session_name} [#{client_width}x#{client_height} #{client_termname}] #{?#{!=:#{client_uid},#{uid}},[user #{?client_user,#{client_user},#{client_uid},}] ,}#{?client_flags,(,}#{client_flags}#{?client_flags,),}";
pub static cmd_list_clients_entry: CommandEntry = CommandEntry {
    name: c"list-clients",
    alias: Some(c"lsc"),
    args: ArgumentParseSpec {
        template: c"F:f:O:rt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-F format] [-f filter] [-O order][-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::READ_ONLY.union(CmdEntryFlags::AFTER_HOOK),
    exec: cmd_list_clients_exec,
};
unsafe fn cmd_list_clients_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let target = ctx.target();
    let mut s: *mut Session = ptr::null_mut();
    let mut sort_crit: SortCriteria = SortCriteria {
        order: SortOrder::SORT_ACTIVITY,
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
        == SortOrder::SORT_END.0
        && arguments.flag_count(b'O') != 0
    {
        ctx.error_fmt(|message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    sort_crit.reversed = arguments.flag_count(b'r') as i32;
    let clients = sort_get_clients(&raw mut sort_crit);
    for (i, client) in clients
        .into_iter()
        .enumerate()
    {
        if !((*client)
            .session()
            .is_null()
            || !s.is_null() && s != (*client).session())
        {
            let mut tree =
                FormatTree::new(ctx.core_handle(), ctx.client(), ctx.item_id(), FORMAT_NONE, 0 as i32);
            tree.add(b"line", |value| write!(value, "{i}"));
            tree.defaults(client, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
            let visible = if let Some(filter) = filter {
                format_true(&tree.expand(filter))
            } else {
                true
            };
            if visible {
                let line = tree.expand(template);
                ctx.print_data(&line);
            }
        }
    }
    Ok(CmdFlow::Normal)
}
