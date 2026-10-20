use super::queues::CommandQueues;
use crate::command::CommandBorrow;
use crate::command::configuration::{finish_startup, take_startup_wait};
use crate::command::interaction::key_dispatch::server_client_key_callback;
use crate::command::table::CmdResult;
use crate::config::key_bindings::save_binding_defaults;
use crate::config::options::OptionOwner;
use crate::control::{ControlGuard, write_control_parse_error};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::Error;
use crate::kernel::key::Key;
use crate::kernel::queue_item::{QueueFlow, QueueItemId};
use crate::queue::Continuation;
use crate::queue::QueueItemKind;
use crate::server::ServerIo;
use crate::server::server_client_command_done;
use crate::ui::prompt::history_view::PromptHistoryView;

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

/// Executes taken work outside the item borrow, preserving the original callback result.
pub(super) fn dispatch(
    command: CommandBorrow<'_>,
    id: QueueItemId,
    work: Continuation,
    io: &mut ServerIo<'_>,
) -> CmdResult {
    let queues = CommandQueues::new(command);
    match work {
        Continuation::DefaultClientCommand => return CommandQueues::default_client_command(id, command),
        Continuation::RejectReadOnly => return CommandQueues::read_only(id, command),
        Continuation::ClientCommandDone => {
            let client = queues
                .item(id)
                .client_key()
                .expect("command completion missing client");
            server_client_command_done(command.server(), client);
        }
        Continuation::DispatchKey {
            event,
        } => return server_client_key_callback(command, id, event),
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
        Continuation::StatusPromptAccept {
            client,
        } => {
            crate::command::prompt::dispatch::status_key(command, client, Key::from_char('y'), None);
        }
        Continuation::TreePromptAccept {
            token,
        } => {
            let tree = command
                .tree_continuations()
                .take(token);
            crate::command::interaction::mode::list::prompt_accept(
                tree,
                command,
                queues
                    .item(id)
                    .client_key(),
            );
        }
        Continuation::TreeRefresh {
            token,
        } => {
            let tree = command
                .tree_continuations()
                .take(token);
            tree.refresh_if_live(command.ui());
        }
        Continuation::EmptyCommand => {}
        Continuation::ReportError {
            error,
        } => queues
            .item(id)
            .report(&error),
        Continuation::SourceFileDone {
            token,
        } => {
            return crate::command::flow::source_file::complete_continuation(command, id, token);
        }
        Continuation::StartCopyJob {
            token,
        } => command
            .copy_jobs()
            .start(command, token, io),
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

/// Keeps startup causes, wait release and history loading at their original ordered boundary.
fn startup_done(command: CommandBorrow<'_>) {
    // Step 1: publish completion and show causes before releasing the startup wait.
    if !finish_startup(command) {
        return;
    }
    let clients = command.clients();
    if let Some(item) = take_startup_wait(clients.config()) {
        clients
            .queue()
            .continue_item(item);
    }
    // Step 2: history loads only after cause display and wait continuation.
    let options = clients
        .options()
        .at(OptionOwner::Global);
    let history_file = options.string(b"history-file");
    PromptHistoryView::new(
        command
            .ui()
            .history(),
    )
    .load(
        &history_file,
        || {
            clients
                .home()
                .get()
        },
        || options.number(b"prompt-history-limit") as usize,
    );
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

/// Releases an unexecuted continuation at the same boundary as its former closure capture.
pub(super) fn cancel(command: CommandBorrow<'_>, work: Continuation) {
    match work {
        Continuation::TreePromptAccept {
            token,
        }
        | Continuation::TreeRefresh {
            token,
        } => {
            drop(
                command
                    .tree_continuations()
                    .take(token),
            );
        }
        Continuation::SourceFileDone {
            token,
        } => command
            .source_files()
            .cancel(command, token),
        Continuation::StartCopyJob {
            token,
        } => command
            .copy_jobs()
            .cancel(token, command),
        _ => {}
    }
}
