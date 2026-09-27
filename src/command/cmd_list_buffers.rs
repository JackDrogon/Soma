use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_print_data};
use crate::format::{format_create, format_defaults_paste_buffer, format_free, format_true_bytes};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::ui::sort::{sort_criteria, sort_get_buffers, sort_order, sort_order_from_string};
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::cmd::CmdEntryFlags;
pub const FORMAT_NONE: i32 = 0 as i32;
pub const LIST_BUFFERS_TEMPLATE: &[u8] = b"#{buffer_name}: #{buffer_size} bytes: \"#{buffer_sample}\"";
pub static cmd_list_buffers_entry: cmd_entry = cmd_entry {
    name: c"list-buffers",
    alias: Some(c"lsb"),
    args: args_parse {
        template: c"F:f:O:r",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-F format] [-f filter] [-O order]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_list_buffers_exec,
};
unsafe fn cmd_list_buffers_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let template: &[u8] = match arguments.get(b'F') {
        Some(template) => template,
        None => LIST_BUFFERS_TEMPLATE,
    };
    let filter = arguments.get(b'f');
    let mut sort_crit: sort_criteria = sort_criteria {
        order: sort_order::SORT_ACTIVITY,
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
        == sort_order::SORT_END.0
        && arguments.flag_count(b'O') != 0
    {
        cmdq_error_fmt(item, |message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    sort_crit.reversed = arguments.flag_count(b'r') as i32;
    let buffers = sort_get_buffers(&raw mut sort_crit);
    for buffer in buffers {
        let ft = format_create(io.core_handle(), cmdq_get_client(item), item, FORMAT_NONE, 0);
        format_defaults_paste_buffer(ft, buffer);
        // SAFETY: format_create returned an exclusively owned tree, freed below after this borrow ends.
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
    Ok(CmdFlow::Normal)
}
