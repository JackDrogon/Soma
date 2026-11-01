use soma_client::file::client_file::ClientFileEvent;
use soma_command::command_borrow::CommandBorrow;
use soma_command::pending::file_operation::FileOperation;
use soma_command::queue::queues::CommandQueues;

use crate::buffer::load::on_file_load;
use crate::buffer::save::on_file_save;
use crate::flow::source_file::on_file_source;

/// Runs the owning command's original callback for a client file event; pane input never comes here.
pub(crate) fn dispatch(
    operation: &mut FileOperation,
    command: CommandBorrow<'_>,
    event: ClientFileEvent<'_>,
) -> usize {
    let clients = command.clients();
    match operation {
        FileOperation::LoadBuffer {
            completion,
        } => on_file_load(command, completion, event),
        FileOperation::SaveBuffer {
            item,
        } => on_file_save(CommandQueues::new(command).item(*item), clients.queue(), event),
        FileOperation::SourceFile {
            pending,
        } => on_file_source(command, pending, event),
        FileOperation::PaneInput {
            ..
        } => unreachable!("pane input runs in the queue core"),
    }
}
