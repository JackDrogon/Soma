use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::format::{FormatTree, format_true};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::ui::sort::{SortCriteria, SortOrder, sort_get_buffers, sort_order_from_string};
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd::CmdEntryFlags;
pub const FORMAT_NONE: i32 = 0 as i32;
pub const LIST_BUFFERS_TEMPLATE: &[u8] = b"#{buffer_name}: #{buffer_size} bytes: \"#{buffer_sample}\"";
pub static cmd_list_buffers_entry: CommandEntry = CommandEntry {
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
unsafe fn cmd_list_buffers_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let template: &[u8] = match arguments.get(b'F') {
        Some(template) => template,
        None => LIST_BUFFERS_TEMPLATE,
    };
    let filter = arguments.get(b'f');
    let mut sort_crit: SortCriteria = SortCriteria {
        order: SortOrder::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ptr::null_mut(),
    };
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
    let buffers = sort_get_buffers(ctx.core(), &raw mut sort_crit);
    for buffer in buffers {
        let mut tree = FormatTree::new(ctx.core_handle(), ctx.client(), ctx.item_id(), FORMAT_NONE, 0);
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
