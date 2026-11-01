use bstr::BString;
use soma_client::client_view::remove_key_table;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_config::key_bindings::key_table_ref::KeyTableRef;
use soma_kernel::error::{ConfigError, Error, KernelError, Result};
use soma_kernel::key::key::Key;
use soma_kernel::queue_item::QueueFlow;
use soma_language::command::Command;
pub(crate) const CMD_UNBIND_KEY_EXEC: CmdExec = cmd_unbind_key_exec;
/// Executes `unbind-key`, port of `cmd_unbind_key_exec()` in `cmd-unbind-key.c`.
/// Removes a key or `-a` table from `-T`, root (`-n`), or prefix. Invalid combinations, keys, and
/// required tables fail even with `-q`, which suppresses reporting rather than changing the result.
/// # Errors
/// Returns invalid flag/key/table requests; reports them unless quiet mode was requested.
fn cmd_unbind_key_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let clients = command_pack.clients();
    let key_name = arguments.string(0);
    let quiet = arguments.flag_count(b'q') != 0;
    let table_name: &[u8] = if let Some(table_name) = arguments.get(b'T') {
        table_name.as_ref()
    } else if arguments.flag_count(b'n') != 0 {
        b"root"
    } else {
        b"prefix"
    };
    // Step 1: whole-table removal validates the flag combination before requiring the table.
    if arguments.flag_count(b'a') != 0 {
        if key_name.is_some() {
            let error = Error::from(ConfigError::KeyTableKeyWithAll);
            if !quiet {
                ctx.report(&error);
            }
            return Err(error);
        }
        require_key_table(ctx, table_name, quiet)?;
        remove_key_table(clients, table_name);
        return Ok(QueueFlow::Normal);
    }
    // Step 2: single-key removal validates the key before checking an explicit table.
    let Some(key_name) = key_name else {
        let error = Error::from(ConfigError::KeyTableKeyMissing);
        if !quiet {
            ctx.report(&error);
        }
        return Err(error);
    };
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
        if !quiet {
            ctx.report(&error);
        }
        return Err(error);
    }
    if arguments.flag_count(b'T') != 0 {
        require_key_table(ctx, table_name, quiet)?;
    }
    clients
        .bindings()
        .remove_binding(clients.characters(), table_name, key);
    Ok(QueueFlow::Normal)
}

/// Checks the required-table branches of `cmd_unbind_key_exec()` without creating a table.
/// Quiet mode suppresses only the report, not failure; no table reference is retained.
/// # Errors
/// Returns the unknown-table refusal and reports it unless quiet was requested.
fn require_key_table(ctx: &CmdCtx<'_, '_>, table_name: &[u8], quiet: bool) -> Result<()> {
    let command = ctx.command_borrow();
    let table = KeyTableRef::lookup(
        command
            .clients()
            .bindings(),
        table_name,
        false,
    );
    let Some(table) = table else {
        let error = Error::from(ConfigError::KeyTableUnknown {
            name: BString::from(table_name),
        });
        if !quiet {
            ctx.report(&error);
        }
        return Err(error);
    };
    table.release();
    Ok(())
}
