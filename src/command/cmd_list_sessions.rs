use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::error::{CommandError, Error};
use crate::format::{FormatContext, FormatFlags, FormatTag, FormatTree, format_true};
use crate::ui::sort::{SortCriteria, SortOrder, sort_get_sessions, sort_order_from_string};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::{CommandEntry, CommandTargetSpec};

use crate::command::cmd::CmdEntryFlags;
pub const LIST_SESSIONS_TEMPLATE: &[u8] = b"#{session_name}: #{session_windows} windows (created #{t:session_created})#{?session_grouped, (group ,}#{session_group}#{?session_grouped,),}#{?session_attached, (attached),}";
pub static CMD_LIST_SESSIONS_ENTRY: CommandEntry = CommandEntry {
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
fn cmd_list_sessions_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let criteria = SortCriteria {
        order: match arguments.get(b'O') {
            Some(value) => sort_order_from_string(value),
            None => sort_order_from_string(b""),
        },
        reversed: arguments.flag_count(b'r') as i32,
        order_seq: &[],
    };
    let template: &[u8] = match arguments.get(b'F') {
        Some(template) => template,
        None => LIST_SESSIONS_TEMPLATE,
    };
    let filter = arguments.get(b'f');
    if criteria.order == SortOrder::SORT_END && arguments.flag_count(b'O') != 0 {
        let error = Error::from(CommandError::ArgumentsSortOrderInvalid);
        ctx.report(&error);
        return Err(error);
    }
    let core = ctx.core();
    let sessions = sort_get_sessions(core, &criteria);
    for (line_number, key) in sessions
        .into_iter()
        .enumerate()
    {
        let live = core.with_registry(|registry| {
            registry
                .session(key)
                .is_some()
        });
        if !live {
            continue;
        }
        let mut tree = FormatTree::new_for_keys(
            core,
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
    Ok(CmdFlow::Normal)
}
