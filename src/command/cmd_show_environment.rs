use crate::command::arguments::Args;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::environment::{Environment, EnvironmentEntryView};
use crate::error::{CommandError, Error, KernelError, TargetObject};
use bstr::BString;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static CMD_SHOW_ENVIRONMENT_ENTRY: CommandEntry = CommandEntry {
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
fn print_environment_entry(arguments: &Args, ctx: &CmdCtx<'_, '_>, entry: EnvironmentEntryView) {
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
fn cmd_show_environment_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let core = ctx.core();
    let target_flag = arguments.get(b't');
    let name = arguments.string(0);
    let missing_session = core.with_registry(|registry| {
        let session = target.session_in(registry);
        session.is_none()
    });
    if missing_session && (target_flag.is_some() || arguments.flag_count(b'g') == 0) {
        let error = if let Some(target_flag) = target_flag {
            CommandError::TargetUnknown {
                object: TargetObject::Session,
                name: BString::from(target_flag),
            }
        } else {
            CommandError::TargetCurrentMissing {
                object: TargetObject::Session,
            }
        };
        let error = Error::from(error);
        ctx.report(&error);
        return Err(error);
    }
    let environment = if arguments.flag_count(b'g') != 0 {
        core.global_environment()
            .borrow()
            .clone()
    } else {
        core.with_registry(|registry| {
            let session = target
                .session_in(registry)
                .expect("command target session is registered");
            Environment::clone(session.environ())
        })
    };
    if let Some(name) = name {
        let Some(entry) = environment.find(name) else {
            let error = Error::from(KernelError::EnvironmentUnknown {
                name: BString::from(name),
            });
            ctx.report(&error);
            return Err(error);
        };
        print_environment_entry(arguments, ctx, entry);
        return Ok(CmdFlow::Normal);
    }
    for entry in environment.entries() {
        print_environment_entry(arguments, ctx, entry);
    }
    Ok(CmdFlow::Normal)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod shell_output {
        use super::*;

        /// Given shell metacharacters and non-UTF-8 bytes, when quoted, then only double-quote specials escape.
        #[test]
        fn escaping_preserves_raw_bytes_and_quotes_shell_specials() {
            // Given
            let value = b"$`\"\\'\xff\n";
            // When / Then
            assert_eq!(cmd_show_environment_escape(value), b"\\$\\`\\\"\\\\'\xff\n");
        }
    }
}
