use bstr::BString;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_kernel::environment::environment::Environment;
use soma_kernel::environment::environment_entry_view::EnvironmentEntryView;
use soma_kernel::error::{CommandError, Error, KernelError, TargetObject};
use soma_kernel::queue_item::QueueFlow;
use soma_language::args::Args;
use soma_language::command::Command;

pub(crate) const CMD_SHOW_ENVIRONMENT_EXEC: CmdExec = cmd_show_environment_exec;
/// Ports `cmd_show_environment_escape()` from `cmd-show-environment.c`.
/// Escapes double-quoted shell metacharacters while preserving all other raw bytes.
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
/// Prints entries matching `-h`, as assignments/unset markers or `-s` shell export/unset commands.
fn print_environment_entry(arguments: &Args, ctx: &CmdCtx<'_, '_>, entry: EnvironmentEntryView<'_>) {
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
/// Executes `show-environment`, port of `cmd_show_environment_exec()` in `cmd-show-environment.c`.
/// Prints one or all variables from `-g` or `-t`, with `-h` hidden filtering and `-s` shell syntax.
/// Validates explicit/session targets before variable lookup and reports unknown variables.
fn cmd_show_environment_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let target_flag = arguments.get(b't');
    let name = arguments.string(0);
    let missing_session = mux.with_registry(|registry| {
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
        let globals = mux.globals();
        globals
            .global_environment()
            .borrow()
            .clone()
    } else {
        mux.with_registry(|registry| {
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
        return Ok(QueueFlow::Normal);
    }
    for entry in environment.entries() {
        print_environment_entry(arguments, ctx, entry);
    }
    Ok(QueueFlow::Normal)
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
