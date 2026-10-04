use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::error::{CommandError, Error};
use crate::format::{FormatContext, FormatFlags, FormatTag, FormatTree, format_true};
use crate::ui::sort::{SortCriteria, SortOrder, sort_get_buffers, sort_order_from_string};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd::CmdEntryFlags;
pub const LIST_BUFFERS_TEMPLATE: &[u8] = b"#{buffer_name}: #{buffer_size} bytes: \"#{buffer_sample}\"";
pub static CMD_LIST_BUFFERS_ENTRY: CommandEntry = CommandEntry {
    name: c"list-buffers",
    alias: Some(c"lsb"),
    args: ArgumentParseSpec {
        template: c"F:f:O:r",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-F format] [-f filter] [-O order]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_list_buffers_exec,
};
fn cmd_list_buffers_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let template: &[u8] = match arguments.get(b'F') {
        Some(template) => template,
        None => LIST_BUFFERS_TEMPLATE,
    };
    let filter = arguments.get(b'f');
    let criteria = SortCriteria {
        order: match arguments.get(b'O') {
            Some(value) => sort_order_from_string(value),
            None => sort_order_from_string(b""),
        },
        reversed: arguments.flag_count(b'r') as i32,
        order_seq: &[],
    };
    if criteria.order == SortOrder::SORT_END && arguments.flag_count(b'O') != 0 {
        let error = Error::from(CommandError::ArgumentsSortOrderInvalid);
        ctx.report(&error);
        return Err(error);
    }
    let buffers = sort_get_buffers(ctx.core(), &criteria);
    for buffer in buffers {
        let mut tree = FormatTree::new_for_keys(
            ctx.core(),
            FormatContext::Jobs,
            ctx.client_key(),
            ctx.item_id(),
            FormatTag::None,
            FormatFlags::empty(),
        );
        tree.defaults_paste_buffer(&buffer);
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
