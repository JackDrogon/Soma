use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_print_c_str};
use crate::format::{format_create, format_defaults_paste_buffer, format_expand, format_free, format_true};
use crate::ui::sort::{sort_criteria, sort_get_buffers, sort_order, sort_order_from_string};
use std::{mem, ptr};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::cmd::CmdEntryFlags;
use crate::platform::libc_bindings::free;
pub const FORMAT_NONE: i32 = 0 as i32;
pub const LIST_BUFFERS_TEMPLATE: [::core::ffi::c_char; 57] = unsafe {
    mem::transmute::<[u8; 57], [::core::ffi::c_char; 57]>(
        *b"#{buffer_name}: #{buffer_size} bytes: \"#{buffer_sample}\"\0",
    )
};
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
    let args = cmd_get_args((command as *const Command).cast_mut());
    let mut template = args_get(args, b'F');
    let filter = args_get(args, b'f');
    let mut sort_crit: sort_criteria = sort_criteria {
        order: sort_order::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ptr::null_mut(),
    };
    if template.is_null() {
        template = LIST_BUFFERS_TEMPLATE.as_ptr();
    }
    sort_crit.order = sort_order_from_string(args_get(args, b'O'));
    if sort_crit
        .order
        .0
        == sort_order::SORT_END.0
        && args_has(args, b'O') != 0
    {
        cmdq_error_fmt(item, |message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    sort_crit.reversed = args_has(args, b'r');
    let buffers = sort_get_buffers(&raw mut sort_crit);
    for buffer in buffers {
        let ft = format_create(io.core_handle(), cmdq_get_client(item), item, FORMAT_NONE, 0);
        format_defaults_paste_buffer(ft, buffer);
        let visible = if !filter.is_null() {
            let expanded = format_expand(ft, filter);
            let visible = format_true(expanded) != 0;
            free(expanded as *mut ::core::ffi::c_void);
            visible
        } else {
            true
        };
        if visible {
            let line = format_expand(ft, template);
            cmdq_print_c_str(item, line);
            free(line as *mut ::core::ffi::c_void);
        }
        format_free(ft);
    }
    Ok(CmdFlow::Normal)
}
