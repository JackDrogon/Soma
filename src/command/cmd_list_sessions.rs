use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_get_args};
use crate::format::{FormatTree, format_true};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::ui::sort::{SortCriteria, SortOrder, sort_get_sessions, sort_order_from_string};
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::{CommandEntry, CommandTargetSpec};

use crate::command::cmd::CmdEntryFlags;
pub const LIST_SESSIONS_TEMPLATE: &[u8] = b"#{session_name}: #{session_windows} windows (created #{t:session_created})#{?session_grouped, (group ,}#{session_group}#{?session_grouped,),}#{?session_attached, (attached),}";
pub static cmd_list_sessions_entry: CommandEntry = CommandEntry {
    name: c"list-sessions",
    alias: Some(c"ls"),
    args: ArgumentParseSpec {
        template: c"F:f:O:r",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-r] [-F format] [-f filter] [-O order]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_list_sessions_exec,
};
unsafe fn cmd_list_sessions_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let mut sort_crit = SortCriteria {
        order: match arguments.get(b'O') {
            Some(value) => {
                sort_order_from_string(build_c_string_or_fatal(|output| output.bytes(value)).as_ptr())
            }
            None => sort_order_from_string(ptr::null()),
        },
        reversed: arguments.flag_count(b'r') as i32,
        order_seq: ptr::null_mut(),
    };
    let template: &[u8] = match arguments.get(b'F') {
        Some(template) => template,
        None => LIST_SESSIONS_TEMPLATE,
    };
    let filter = arguments.get(b'f');
    if sort_crit
        .order
        .0
        == SortOrder::SORT_END.0
        && arguments.flag_count(b'O') != 0
    {
        ctx.error_fmt(|message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    let core = ctx.core();
    let sessions = sort_get_sessions(&raw mut sort_crit);
    for (i, session) in sessions
        .into_iter()
        .enumerate()
    {
        // Confirm the key after the previous expand; format_defaults still takes the sort address.
        let Some(key) = (*session).key else { continue };
        let live = core.with_registry(|registry| matches!(registry.session(key), Some(_)));
        if !live {
            continue;
        }
        let mut ft = FormatTree::new(ctx.core_handle(), ctx.client(), ctx.item_id(), 0, 0);
        ft.add(b"line", |value| write!(value, "{i}"));
        ft.defaults(ctx.client(), session, ptr::null_mut(), ptr::null_mut());
        // SAFETY: format_defaults has returned, so this is the only live tree reference.
        let tree = &mut *ft;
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
    Ok(CmdFlow::Normal)
}
