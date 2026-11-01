use std::rc::Rc;

use bstr::BString;
use soma_command::command_borrow::CommandBorrow;
use soma_command::parser;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::queue::queues::CommandQueues;
use soma_config::key_bindings;
use soma_kernel::error::{Error, KernelError};
use soma_kernel::key::key::Key;
use soma_kernel::queue_item::QueueFlow;
use soma_language::arg_value::ArgValue;
use soma_language::cmd_list::CmdList;
use soma_language::command::Command;
pub(crate) const CMD_BIND_KEY_EXEC: CmdExec = cmd_bind_key_exec;

/// Compiles built-in scripts in override order, then queues the post-execution defaults snapshot.
/// Invalid built-in scripts retain the startup fatal diagnostic.
pub fn key_bindings_init(command: CommandBorrow<'_>) {
    use soma_kernel::error::Message;
    use soma_platform::log::log_bytes::LogBytes;

    let queues = CommandQueues::new(command);
    // Step 1: compile and queue each script before admitting the next one.
    for binding in key_bindings::key_bindings::DEFAULT_BINDINGS {
        let list = match parser::entry::parse(command, binding.as_bytes(), None) {
            Ok(list) => list,
            Err(error) => {
                soma_platform::log_debug!("{}", LogBytes::new(&error.message()));
                soma_platform::fatalx!("bad default key: {}", LogBytes::new(binding.as_bytes()));
            }
        };
        queues.queue_default_binding(list);
    }
    // Step 2: capture defaults only when execution reaches the original queue tail.
    queues.queue_defaults_done();
}

/// Executes `bind-key`, port of `cmd_bind_key_exec()` in `cmd-bind-key.c`.
/// Adds a binding to `-T`, root (`-n`), or prefix, with `-r` repeat and `-N` note metadata; command
/// blocks share their list, strings/argv are parsed. Reports unknown keys and command parse errors.
fn cmd_bind_key_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let clients = command_pack.clients();
    let note = arguments.get(b'N');
    let count = arguments.count();
    let key_name = arguments
        .string(0)
        .expect("bind-key requires a key");
    let key = Key::from_name(
        command_pack
            .mux()
            .widths(),
        clients.characters(),
        key_name,
    )
    .unwrap_or(Key::UNKNOWN);
    if key == Key::NONE || key == Key::UNKNOWN {
        let error = Error::from(KernelError::KeyUnknown {
            name: BString::from(key_name),
        });
        ctx.report(&error);
        return Err(error);
    }
    let table_name: &[u8] = if let Some(table_name) = arguments.get(b'T') {
        table_name.as_ref()
    } else if arguments.flag_count(b'n') != 0 {
        b"root"
    } else {
        b"prefix"
    };
    let repeat = arguments.flag_count(b'r') != 0;
    let command_list: Option<Rc<CmdList>> = if count == 1 {
        None
    } else if count == 2
        && let Some(ArgValue::Commands(list)) = arguments.value(1)
    {
        // The binding shares the block's list with this command.
        Some(list.clone())
    } else {
        let parsed = if count == 2 {
            let command = arguments
                .string(1)
                .expect("second argument exists");
            parser::entry::parse(command_pack, command, None)
        } else {
            parser::entry::parse_arguments(command_pack, &arguments.values()[1..], None)
        };
        match parsed {
            Ok(list) => Some(list),
            Err(error) => {
                ctx.report(&error);
                return Err(error);
            }
        }
    };
    clients
        .bindings()
        .add(clients.characters(), table_name, key, note.map(AsRef::as_ref), repeat, command_list);
    Ok(QueueFlow::Normal)
}
