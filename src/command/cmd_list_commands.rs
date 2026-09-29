use crate::command::cmd::{CMD_TABLE, cmd_find, cmd_get_args};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
pub use crate::format::FormatTree;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd::CmdEntryFlags;
pub const FORMAT_NONE: i32 = 0 as i32;
pub const LIST_COMMANDS_TEMPLATE: &[u8] =
    b"#{command_list_name}#{?command_list_alias, (#{command_list_alias}),} #{command_list_usage}";
pub static cmd_list_commands_entry: CommandEntry = CommandEntry {
    name: c"list-commands",
    alias: Some(c"lscm"),
    args: ArgumentParseSpec {
        template: c"F:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-F format] [command]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::START_SERVER.union(CmdEntryFlags::AFTER_HOOK),
    exec: cmd_list_commands,
};
unsafe fn cmd_list_single_command(
    entry: *const CommandEntry,
    tree: &mut FormatTree,
    template: &[u8],
    ctx: &CmdCtx<'_, '_>,
) {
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
        ctx.print_data(&line);
    }
}
unsafe fn cmd_list_commands(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let template: &[u8] = match arguments.get(b'F') {
        Some(template) => template,
        None => LIST_COMMANDS_TEMPLATE,
    };
    let mut tree = FormatTree::new(ctx.core_handle(), ctx.client(), ctx.item_id(), FORMAT_NONE, 0 as i32);
    tree.defaults(ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    if let Some(command) = arguments.string(0) {
        match cmd_find(command) {
            Ok(entry) => cmd_list_single_command(entry, &mut tree, template, ctx),
            Err(cause) => {
                ctx.error_fmt(|message| message.bytes(&cause));
                return Err(CmdError);
            }
        }
    } else {
        for entry in CMD_TABLE {
            cmd_list_single_command(entry, &mut tree, template, ctx);
        }
    }
    Ok(CmdFlow::Normal)
}
