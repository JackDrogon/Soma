pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};

use crate::command::cmd::CmdEntryFlags;
use crate::config::key_bindings::KeyTableRef;
pub use crate::config::key_string::Key;
pub static CMD_UNBIND_KEY_ENTRY: CommandEntry = CommandEntry {
    name: c"unbind-key",
    alias: Some(c"unbind"),
    args: ArgumentParseSpec {
        template: c"anqT:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-anq] [-T key-table] key",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_unbind_key_exec,
};
fn cmd_unbind_key_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let key_name = arguments.string(0);
    let quiet = arguments.flag_count(b'q') != 0;
    if arguments.flag_count(b'a') != 0 {
        if key_name.is_some() {
            if !quiet {
                ctx.error_fmt(|message| message.bytes(b"key given with -a"));
            }
            return Err(CmdError);
        }
        let table_name: &[u8] = match arguments.get(b'T') {
            Some(table_name) => table_name.as_ref(),
            None if arguments.flag_count(b'n') != 0 => b"root",
            None => b"prefix",
        };
        if KeyTableRef::lookup(ctx.core(), table_name, false).is_none() {
            if !quiet {
                ctx.error_fmt(|message| {
                    message.bytes(b"table ");
                    message.bytes(table_name);
                    message.bytes(b" doesn't exist");
                });
            }
            return Err(CmdError);
        }
        let core = ctx.core();
        core.key_bindings()
            .remove_table(core, table_name);
        return Ok(CmdFlow::Normal);
    }
    let Some(key_name) = key_name else {
        if !quiet {
            ctx.error_fmt(|message| message.bytes(b"missing key"));
        }
        return Err(CmdError);
    };
    let key = Key::from_name(
        ctx.core()
            .utf8(),
        key_name,
    )
    .unwrap_or(Key::UNKNOWN);
    if key == Key::NONE || key == Key::UNKNOWN {
        if !quiet {
            ctx.error_fmt(|message| {
                message.bytes(b"unknown key: ");
                message.bytes(key_name);
            });
        }
        return Err(CmdError);
    }
    let table_name: &[u8] = if let Some(table_name) = arguments.get(b'T') {
        if KeyTableRef::lookup(ctx.core(), table_name, false).is_none() {
            if !quiet {
                ctx.error_fmt(|message| {
                    message.bytes(b"table ");
                    message.bytes(table_name);
                    message.bytes(b" doesn't exist");
                });
            }
            return Err(CmdError);
        }
        table_name.as_ref()
    } else if arguments.flag_count(b'n') != 0 {
        b"root"
    } else {
        b"prefix"
    };
    ctx.core()
        .key_bindings()
        .remove_binding(
            ctx.core()
                .utf8(),
            table_name,
            key,
        );
    Ok(CmdFlow::Normal)
}
