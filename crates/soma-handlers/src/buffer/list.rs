use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::syntax::format_true;
use soma_kernel::error::{CommandError, Error};
use soma_kernel::queue_item::QueueFlow;
use soma_kernel::sort::{SortCriteria, SortOrder};
use soma_language::command::Command;
use soma_ui::sort::{sort_get_buffers, sort_order_from_string};

pub(crate) const LIST_BUFFERS_TEMPLATE: &[u8] = b"#{buffer_name}: #{buffer_size} bytes: \"#{buffer_sample}\"";
pub(crate) const CMD_LIST_BUFFERS_EXEC: CmdExec = cmd_list_buffers_exec;
/// Executes `list-buffers`, port of `cmd_list_buffers_exec()` in `cmd-list-buffers.c`.
/// Prints buffers using `-F` and `-f`, ordered by `-O` and reversed by `-r`; reports invalid sort orders.
fn cmd_list_buffers_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let template: &[u8] = match arguments.get(b'F') {
        Some(template) => template,
        None => LIST_BUFFERS_TEMPLATE,
    };
    let filter = arguments.get(b'f');
    let criteria = SortCriteria::new(
        match arguments.get(b'O') {
            Some(value) => sort_order_from_string(value),
            None => sort_order_from_string(b""),
        },
        arguments.flag_count(b'r') as i32,
        &[],
    );
    if criteria.order() == SortOrder::SORT_END && arguments.flag_count(b'O') != 0 {
        let error = Error::from(CommandError::ArgumentsSortOrderInvalid);
        ctx.report(&error);
        return Err(error);
    }
    let command_pack = ctx.command_borrow();
    let formats = command_pack.formats();
    let buffers = sort_get_buffers(formats.buffers(), &criteria);
    for buffer in buffers {
        let mut tree = FormatTree::new_for_keys(
            command_pack.formats(),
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
    Ok(QueueFlow::Normal)
}
