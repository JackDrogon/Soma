use crate::command::cmd::{CMD_TABLE, cmd_find, cmd_get_args};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_print_data};
pub use crate::format::format_tree;
use crate::format::{format_create, format_defaults, format_free};
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::cmd::CmdEntryFlags;
pub const FORMAT_NONE: i32 = 0 as i32;
pub const LIST_COMMANDS_TEMPLATE: &[u8] =
    b"#{command_list_name}#{?command_list_alias, (#{command_list_alias}),} #{command_list_usage}";
pub static cmd_list_commands_entry: cmd_entry = cmd_entry {
    name: c"list-commands",
    alias: Some(c"lscm"),
    args: args_parse {
        template: c"F:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-F format] [command]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::START_SERVER.union(CmdEntryFlags::AFTER_HOOK),
    exec: cmd_list_commands,
};
unsafe fn cmd_list_single_command(
    entry: *const cmd_entry,
    ft: *mut format_tree,
    template: &[u8],
    item: *mut cmdq_item,
) {
    // SAFETY: the caller exclusively owns this format tree for the synchronous visit.
    let tree = &mut *ft;
    tree.add(b"command_list_name", |value| {
        value.bytes(
            (*entry)
                .name
                .to_bytes(),
        )
    });
    tree.add(b"command_list_alias", |value| {
        value.bytes(
            (*entry)
                .alias
                .unwrap_or(c"")
                .to_bytes(),
        )
    });
    tree.add(b"command_list_usage", |value| {
        value.bytes(
            (*entry)
                .usage
                .to_bytes(),
        )
    });
    let line = tree.expand(template);
    if !line.is_empty() {
        cmdq_print_data(item, &line);
    }
}
unsafe fn cmd_list_commands(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let mut ft: *mut format_tree = ptr::null_mut();
    let template: &[u8] = match arguments.get(b'F') {
        Some(template) => template,
        None => LIST_COMMANDS_TEMPLATE,
    };
    ft = format_create(io.core_handle(), cmdq_get_client(item), item, FORMAT_NONE, 0 as i32);
    format_defaults(ft, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    if let Some(command) = arguments.string(0) {
        match cmd_find(command) {
            Ok(entry) => cmd_list_single_command(entry, ft, template, item),
            Err(cause) => {
                cmdq_error_fmt(item, |message| message.bytes(&cause));
                format_free(ft);
                return Err(CmdError);
            }
        }
    } else {
        for entry in CMD_TABLE {
            cmd_list_single_command(entry, ft, template, item);
        }
    }
    format_free(ft);
    Ok(CmdFlow::Normal)
}
