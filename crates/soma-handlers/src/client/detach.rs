use std::ptr;

use soma_client::client_view::ClientView;
use soma_client::exit_reply::DetachMode;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::error::{ClientError, Error, Result};
use soma_kernel::queue_item::QueueFlow;
use soma_language::catalogue::client::CMD_SUSPEND_CLIENT_ENTRY;
use soma_language::command::Command;
use soma_server::server_actions::ServerActions;

pub(crate) const CMD_DETACH_CLIENT_EXEC: CmdExec = cmd_detach_client_exec;
/// Executes `detach-client` and `suspend-client`, port of `cmd_detach_client_exec()` in `cmd-detach-client.c`.
/// Uses `-t`, `-s`, or `-a` to select clients, `-P` for detach-and-kill, and `-E` for shell replacement.
/// Read-only clients may detach only themselves; detaching the target/session stops the current queue.
/// # Panics
/// Panics if the invoking or resolved target client is absent.
/// # Errors
/// Reports read-only scope refusal before detaching any client.
fn cmd_detach_client_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let command_pack = ctx.command_borrow();
    let arguments = command.args();
    let target = ctx
        .target_client_key()
        .expect("detach target has a client");
    if ptr::eq(command.entry(), &CMD_SUSPEND_CLIENT_ENTRY) {
        ServerActions::new(command_pack.server()).suspend_client(target);
        return Ok(QueueFlow::Normal);
    }
    // Step 1: validate authority before a multi-client detach can affect another client.
    validate_detach_scope(command, ctx)?;
    // Step 2: choose the detach mode once, then visit clients in their original order.
    let mode = if arguments.flag_count(b'P') != 0 {
        DetachMode::KillParent
    } else {
        DetachMode::Detach
    };
    let detach = |client| {
        if let Some(shell_command) = arguments.get(b'E') {
            ClientView::new(command_pack.clients(), client).exec(shell_command);
        } else {
            ServerActions::new(command_pack.server()).detach_client(client, mode);
        }
    };
    if arguments.flag_count(b's') != 0 {
        let Some(session) = ctx
            .source()
            .session_key()
        else {
            return Ok(QueueFlow::Normal);
        };
        let clients = command_pack
            .clients()
            .with_clients(|clients| clients.client_keys());
        for client in clients {
            let matches = command_pack
                .clients()
                .with_clients(|clients| {
                    clients
                        .client(client)
                        .is_some_and(|client| client.session_key() == Some(session))
                });
            if matches {
                detach(client);
            }
        }
        return Ok(QueueFlow::Stop);
    }
    if arguments.flag_count(b'a') != 0 {
        let clients = command_pack
            .clients()
            .with_clients(|clients| clients.client_keys());
        for client in clients {
            let attached = command_pack
                .clients()
                .with_clients(|clients| {
                    clients
                        .client(client)
                        .is_some_and(|client| {
                            client
                                .session_key()
                                .is_some()
                        })
                });
            if client != target && attached {
                detach(client);
            }
        }
        return Ok(QueueFlow::Normal);
    }
    detach(target);
    Ok(QueueFlow::Stop)
}

/// Enforces the read-only scope check from `cmd_detach_client_exec()` before any detach.
/// # Panics
/// Panics if the invoking or target client was not resolved by the queue.
/// # Errors
/// Reports and returns read-only refusal when the requested scope reaches another client.
fn validate_detach_scope(command: &Command, ctx: &CmdCtx<'_, '_>) -> Result<()> {
    let command_pack = ctx.command_borrow();
    let arguments = command.args();
    let target = ctx
        .target_client_key()
        .expect("detach target has a client");
    let read_only = command_pack
        .clients()
        .with_clients(|clients| {
            clients
                .client(
                    ctx.client_key()
                        .expect("detach command has a client"),
                )
                .expect("detach client is live")
                .flags()
                .contains(ClientFlags::READ_ONLY)
        });
    if read_only
        && (arguments.flag_count(b's') != 0
            || arguments.flag_count(b'a') != 0
            || ctx.client_key() != Some(target))
    {
        let error = Error::from(ClientError::ConnectionReadOnly);
        ctx.report(&error);
        return Err(error);
    }
    Ok(())
}
