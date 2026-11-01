//! Continuations whose owners are interaction controllers, run for the queue through the `Executor` the
//! composition root installs.

use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::executor::CmdResult;
use soma_command::queue::queues::CommandQueues;
use soma_kernel::key::key::Key;
use soma_kernel::queue_item::{QueueFlow, QueueItemId};
use soma_queue::continuation::Continuation;
use soma_server::server_io::ServerIo;

use crate::key_dispatch::server_client_key_callback;
use crate::mode::list;
use crate::prompt::dispatch as prompt_dispatch;

/// Executes owner work the queue took from storage, outside the item borrow, preserving the original callback
/// result. The queue runs its own continuations before delegating, so they never reach this match.
pub fn dispatch(
    command: CommandBorrow<'_>,
    id: QueueItemId,
    work: Continuation,
    _: &mut ServerIo<'_>,
) -> CmdResult {
    match work {
        Continuation::DispatchKey {
            event,
        } => return server_client_key_callback(command, id, event),
        Continuation::StatusPromptAccept {
            client,
        } => {
            prompt_dispatch::status_key(command, client, Key::from_char('y'), None);
        }
        Continuation::TreePromptAccept {
            token,
        } => {
            let tree = command
                .tree_continuations()
                .take(token);
            list::input::prompt_accept(
                tree,
                command,
                CommandQueues::new(command)
                    .item(id)
                    .client_key(),
            );
        }
        _ => unreachable!("the queue runs its own continuations"),
    }
    Ok(QueueFlow::Normal)
}
