use soma_client::client_flags::ClientFlags;
use soma_config::key_bindings::key_bindings::save_binding_defaults;
use soma_control::control_guard::ControlGuard;
use soma_control::transport::control_transport::write_control_parse_error;
use soma_error::error::Error;
use soma_id::queue_item::{QueueFlow, QueueItemId};
use soma_queue::continuation::Continuation;
use soma_queue::queue_item::QueueItemKind;
use soma_server::client_requests::server_client_command_done;
use soma_server::server_io::ServerIo;

use super::executor::CmdResult;
use super::queues::CommandQueues;
use crate::command_borrow::CommandBorrow;
use crate::configuration::startup::startup_done;

/// Takes once-only work out of storage before any effect or owner release can reenter it.
/// Wait retains the item, not the work: continuation dispatch is never replayed.
pub(super) fn take(command: CommandBorrow<'_>, id: QueueItemId) -> Continuation {
    command
        .clients()
        .queue()
        .with_item_mut(id, |item| match item.kind_mut() {
            QueueItemKind::Continuation(work) => work
                .take()
                .expect("pending continuation runs once"),
            QueueItemKind::Command {
                ..
            } => unreachable!(),
        })
}

/// Executes taken work outside the item borrow, preserving the original callback result. The queue's own work runs
/// here; work owned by a command or by interaction goes to the executor bound in `CommandBorrow`.
pub(super) fn dispatch(
    command: CommandBorrow<'_>,
    id: QueueItemId,
    work: Continuation,
    io: &mut ServerIo<'_>,
) -> CmdResult {
    let queues = CommandQueues::new(command);
    match work {
        Continuation::Task {
            task,
        } => {
            return command
                .command_state()
                .tasks()
                .start_queued(command, io, task);
        }
        Continuation::DefaultClientCommand => return CommandQueues::default_client_command(id, command),
        Continuation::RejectReadOnly => return CommandQueues::read_only(id, command),
        Continuation::ClientCommandDone => {
            let client = queues
                .item(id)
                .client_key()
                .expect("command completion missing client");
            server_client_command_done(command.server(), client);
        }
        Continuation::StartupBarrier => return Ok(startup_barrier(command, id)),
        Continuation::StartupDone => startup_done(command),
        Continuation::SaveBindingDefaults => save_binding_defaults(
            command
                .clients()
                .bindings(),
        ),
        Continuation::ControlParseError {
            error,
        } => control_parse_error(command, id, &error),
        Continuation::EmptyCommand => {}
        Continuation::ReportError {
            error,
        } => queues
            .item(id)
            .report(&error),
        owner_work => {
            return command
                .executor()
                .continuation(command, id, owner_work, io);
        }
    }
    Ok(QueueFlow::Normal)
}

/// Dead clients drain rather than waiting for configuration they can no longer use.
fn startup_barrier(command: CommandBorrow<'_>, id: QueueItemId) -> QueueFlow {
    let clients = command.clients();
    let queues = CommandQueues::new(command);
    let client = queues
        .item(id)
        .client_key()
        .expect("startup barrier has a client");
    let dead = clients.with_clients(|clients| {
        let client = clients
            .client(client)
            .expect("queued client is pinned");
        client
            .flags()
            .contains(ClientFlags::DEAD)
    });
    if !dead
        && !clients
            .config()
            .is_finished()
    {
        return QueueFlow::Wait;
    }
    QueueFlow::Normal
}

/// Parse refusal is framed exactly once without invoking command completion or pruning a group.
fn control_parse_error(command: CommandBorrow<'_>, id: QueueItemId, error: &Error) {
    let clients = command.clients();
    let control = command
        .server()
        .control();
    let queues = CommandQueues::new(command);
    let client = queues
        .item(id)
        .client_key();
    let client = clients
        .with_clients(|clients| {
            client.filter(|key| {
                clients
                    .client(*key)
                    .is_some()
            })
        })
        .expect("control queue client is not registered");
    queues
        .item(id)
        .guard(ControlGuard::Begin, true);
    write_control_parse_error(clients.clients(), control.store(), client, error);
    queues
        .item(id)
        .guard(ControlGuard::Error, true);
}
