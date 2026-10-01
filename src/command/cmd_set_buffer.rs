use crate::app::paste::{paste_free_bytes, paste_get, paste_get_top, paste_rename_bytes, paste_set_bytes};
use crate::app::server_client::dispatch_client_tty_output;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::terminal::tty::TtyOutputCommand;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd::{CMD_BUFFER_USAGE, CmdEntryFlags};
pub static cmd_set_buffer_entry: CommandEntry = CommandEntry {
    name: c"set-buffer",
    alias: Some(c"setb"),
    args: ArgumentParseSpec {
        template: c"ab:t:n:w",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-aw] [-b buffer-name] [-n new-buffer-name] [-t target-client] [data]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_T_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL),
    exec: cmd_set_buffer_exec,
};
pub static cmd_delete_buffer_entry: CommandEntry = CommandEntry {
    name: c"delete-buffer",
    alias: Some(c"deleteb"),
    args: ArgumentParseSpec {
        template: c"b:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_BUFFER_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_set_buffer_exec,
};
fn cmd_set_buffer_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let target_client = ctx.target_client_key();
    let requested_name = arguments.get(b'b');
    let named_buffer = requested_name.and_then(|name| paste_get(core, name));

    if ptr::eq(command.entry(), &cmd_delete_buffer_entry) {
        let buffer = if requested_name.is_some() {
            named_buffer.clone()
        } else {
            paste_get_top(core)
        };
        let Some(buffer) = buffer else {
            if let Some(name) = requested_name {
                ctx.error_fmt(|message| {
                    message.bytes(b"unknown buffer: ");
                    message.bytes(name);
                });
            } else {
                ctx.error_fmt(|message| message.bytes(b"no buffer"));
            }
            return Err(CmdError);
        };
        paste_free_bytes(core, buffer.name(), buffer.order());
        return Ok(CmdFlow::Normal);
    }

    if let Some(new_name) = arguments.get(b'n') {
        let buffer = if requested_name.is_some() {
            named_buffer.clone()
        } else {
            paste_get_top(core)
        };
        let Some(buffer) = buffer else {
            if let Some(name) = requested_name {
                ctx.error_fmt(|message| {
                    message.bytes(b"unknown buffer: ");
                    message.bytes(name);
                });
            } else {
                ctx.error_fmt(|message| message.bytes(b"no buffer"));
            }
            return Err(CmdError);
        };
        if let Err(error) = paste_rename_bytes(core, buffer.name(), new_name) {
            let cause = error.message();
            ctx.error_fmt(|message| message.bytes(&cause));
            return Err(CmdError);
        }
        return Ok(CmdFlow::Normal);
    }

    let Some(data) = arguments.string(0) else {
        ctx.error_fmt(|message| message.bytes(b"no data specified"));
        return Err(CmdError);
    };
    if data.is_empty() {
        return Ok(CmdFlow::Normal);
    }
    let mut new_data = Vec::new();
    if arguments.flag_count(b'a') != 0
        && let Some(buffer) = named_buffer
    {
        new_data.extend_from_slice(buffer.data());
    }
    new_data.extend_from_slice(data);
    let selection = if arguments.flag_count(b'w') != 0 {
        target_client.map(|client| (client, new_data.clone()))
    } else {
        None
    };
    let requested_name: Option<&[u8]> = requested_name.map(|name| name.as_ref());
    if let Err(error) = paste_set_bytes(core, new_data, requested_name) {
        let cause = error.message();
        ctx.error_fmt(|message| message.bytes(&cause));
        return Err(CmdError);
    }
    if let Some((client, selection)) = selection {
        dispatch_client_tty_output(core, client, TtyOutputCommand::Selection(b"", &selection));
    }
    Ok(CmdFlow::Normal)
}
