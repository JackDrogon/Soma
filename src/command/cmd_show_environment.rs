use crate::command::arguments::Args;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::environment::{Environment, EnvironmentEntryView};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static cmd_show_environment_entry: CommandEntry = CommandEntry {
    name: c"show-environment",
    alias: Some(c"showenv"),
    args: ArgumentParseSpec {
        template: c"hgst:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-hgs] [-t target-session] [variable]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_show_environment_exec,
};
fn cmd_show_environment_escape(value: &[u8]) -> Vec<u8> {
    let mut escaped = Vec::with_capacity(value.len() * 2);
    for &byte in value {
        if matches!(byte, b'$' | b'`' | b'"' | b'\\') {
            escaped.push(b'\\');
        }
        escaped.push(byte);
    }
    escaped
}
fn cmd_show_environment_print(arguments: &Args, ctx: &CmdCtx<'_, '_>, entry: EnvironmentEntryView) {
    if (arguments.flag_count(b'h') != 0) != entry.is_hidden() {
        return;
    }
    match (arguments.flag_count(b's') != 0, entry.value()) {
        (false, Some(value)) => {
            ctx.print_fmt(|message| {
                message.bytes(entry.name());
                message.bytes(b"=");
                message.bytes(&value);
            });
        }
        (false, None) => {
            ctx.print_fmt(|message| {
                message.bytes(b"-");
                message.bytes(entry.name());
            });
        }
        (true, Some(value)) => {
            let escaped = cmd_show_environment_escape(&value);
            ctx.print_fmt(|message| {
                message.bytes(entry.name());
                message.bytes(b"=\"");
                message.bytes(&escaped);
                message.bytes(b"\"; export ");
                message.bytes(entry.name());
                message.bytes(b";");
            });
        }
        (true, None) => {
            ctx.print_fmt(|message| {
                message.bytes(b"unset ");
                message.bytes(entry.name());
                message.bytes(b";");
            });
        }
    }
}
unsafe fn cmd_show_environment_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let target = ctx.target();
    let target_flag = arguments.get(b't');
    let name = arguments.string(0);
    if let Some(target_flag) = target_flag {
        if target
            .session()
            .is_null()
        {
            ctx.error_fmt(|message| {
                message.bytes(b"no such session: ");
                message.bytes(target_flag);
            });
            return Err(CmdError);
        }
    }
    let environment = if arguments.flag_count(b'g') != 0 {
        let core = ctx.core_handle();
        let state = core.state();
        state
            .global_environment()
            .borrow()
            .clone()
    } else if target
        .session()
        .is_null()
    {
        if let Some(target_flag) = target_flag {
            ctx.error_fmt(|message| {
                message.bytes(b"no such session: ");
                message.bytes(target_flag);
            });
        } else {
            ctx.error_fmt(|message| message.bytes(b"no current session"));
        }
        return Err(CmdError);
    } else {
        let session = &*target.session();
        Environment::clone(&session.environ)
    };
    if let Some(name) = name {
        let Some(entry) = environment.find(name) else {
            ctx.error_fmt(|message| {
                message.bytes(b"unknown variable: ");
                message.bytes(name);
            });
            return Err(CmdError);
        };
        cmd_show_environment_print(arguments, ctx, entry);
        return Ok(CmdFlow::Normal);
    }
    for entry in environment.entries() {
        cmd_show_environment_print(arguments, ctx, entry);
    }
    Ok(CmdFlow::Normal)
}
