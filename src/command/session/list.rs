use crate::command::queue::CmdCtx;
use crate::command::table::{CmdExec, CmdResult};
use crate::format::{FormatContext, FormatFlags, FormatTag, FormatTree, format_true};
use crate::kernel::error::{CommandError, Error};
use crate::kernel::queue_item::QueueFlow;
use crate::kernel::sort::{SortCriteria, SortOrder};
use crate::language::Command;
use crate::mux::sort::sort_get_sessions;
use crate::ui::sort::sort_order_from_string;

pub const LIST_SESSIONS_TEMPLATE: &[u8] = b"#{session_name}: #{session_windows} windows (created #{t:session_created})#{?session_grouped, (group ,}#{session_group}#{?session_grouped,),}#{?session_attached, (attached),}";
pub(in crate::command) const CMD_LIST_SESSIONS_EXEC: CmdExec = cmd_list_sessions_exec;
/// Executes `list-sessions`, port of `cmd_list_sessions_exec()` in `cmd-list-sessions.c`.
/// Prints live sessions using `-F`/`-f` and `-O`/`-r` order, reporting invalid explicit sort orders.
/// Registry borrows end before format expansion and output; no target is required.
fn cmd_list_sessions_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let criteria = SortCriteria::new(
        match arguments.get(b'O') {
            Some(value) => sort_order_from_string(value),
            None => sort_order_from_string(b""),
        },
        arguments.flag_count(b'r') as i32,
        &[],
    );
    let template: &[u8] = match arguments.get(b'F') {
        Some(template) => template,
        None => LIST_SESSIONS_TEMPLATE,
    };
    let filter = arguments.get(b'f');
    if criteria.order() == SortOrder::SORT_END && arguments.flag_count(b'O') != 0 {
        let error = Error::from(CommandError::ArgumentsSortOrderInvalid);
        ctx.report(&error);
        return Err(error);
    }
    let command_pack = ctx.command_borrow();
    let sessions = sort_get_sessions(
        command_pack
            .mux()
            .mux(),
        &criteria,
    );
    for (line_number, key) in sessions
        .into_iter()
        .enumerate()
    {
        let live = command_pack
            .mux()
            .with_registry(|registry| {
                registry
                    .session(key)
                    .is_some()
            });
        if !live {
            continue;
        }
        let mut tree = FormatTree::new_for_keys(
            command_pack.formats(),
            FormatContext::Jobs,
            ctx.client_key(),
            ctx.item_id(),
            FormatTag::None,
            FormatFlags::empty(),
        );
        tree.add(b"line", |value| write!(value, "{line_number}"));
        tree.defaults_by_key(ctx.client_key(), Some(key), None, None);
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
    Ok(QueueFlow::Normal)
}
