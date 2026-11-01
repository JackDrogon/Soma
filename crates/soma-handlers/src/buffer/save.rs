use std::ptr;

use bstr::BString;
use soma_client::file::client_file::ClientFileEvent;
use soma_client::file::client_files::{ClientFiles, FileWriteMode};
use soma_command::pending::file_operation::FileOperation;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::queue::queue_item_handle::QueueItemHandle;
use soma_format::expander::format_single_from_target;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::error::{ClientError, Error, PasteBufferLookup, ServerError};
use soma_kernel::queue_item::QueueFlow;
use soma_language::catalogue::buffer::CMD_SHOW_BUFFER_ENTRY;
use soma_language::command::Command;
use soma_queue::queue_store::QueueStore;

pub(crate) const CMD_SAVE_BUFFER_EXEC: CmdExec = cmd_save_buffer_exec;
/// Executes `save-buffer` and `show-buffer`, port of `cmd_save_buffer_exec()` in `cmd-save-buffer.c`.
/// Selects `-b` or the newest buffer, prints to attached/control clients or writes the expanded path
/// (`-a` appends). Missing buffers fail immediately; file writes wait and report errors on completion.
/// # Panics
/// Panics if show-buffer lacks its invoking client or save-buffer lacks its validated path.
/// # Errors
/// Reports a missing buffer synchronously; write errors are reported before asynchronous queue continuation.
fn cmd_save_buffer_exec(cmd: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = cmd.args();
    let command = ctx.command_borrow();
    let formats = command.formats();
    let client = ctx.client_key();
    // Step 1: resolve the buffer before expanding a path or starting client file work.
    let buffer_name = arguments.get(b'b');
    let buffer = match buffer_name {
        None => formats
            .buffers()
            .get_top(),
        Some(name) => formats
            .buffers()
            .get(name),
    };
    let Some(buffer) = buffer else {
        let error = Error::from(ServerError::PasteBufferMissing {
            lookup: match buffer_name {
                None => PasteBufferLookup::All,
                Some(name) => PasteBufferLookup::Named(BString::from(name)),
            },
        });
        ctx.report(&error);
        return Err(error);
    };
    let buffer_data = buffer.data();
    // Step 2: attached show-buffer prints directly; other paths use the file completion protocol.
    let path = if ptr::eq(cmd.entry(), &CMD_SHOW_BUFFER_ENTRY) {
        let print_to_queue = command
            .clients()
            .with_registry_and_clients(|models, clients| {
                let key = client.expect("show-buffer requires a client");
                let client = clients
                    .client(key)
                    .expect("queued client disappeared");
                clients
                    .client_session(models, key)
                    .is_some()
                    || client
                        .flags()
                        .intersects(ClientFlags::CONTROL)
            });
        if print_to_queue {
            ctx.print_data(buffer_data);
            return Ok(QueueFlow::Normal);
        }
        BString::from("-")
    } else {
        format_single_from_target(
            command.formats(),
            ctx.item_id(),
            arguments
                .string(0)
                .expect("save-buffer requires a path"),
        )
    };
    // Step 3: retain queue identity in the completion callback before returning Wait.
    write_buffer_data(cmd, ctx, &path, buffer_data)
}

/// Starts the file-write section of `cmd_save_buffer_exec()` with an already resolved buffer and path.
/// The file service owns the data it needs after this call; completion reports failure before continuing the queue.
/// # Errors
/// No synchronous error is returned; file failures are reported by the retained completion callback.
fn write_buffer_data(command: &Command, ctx: &CmdCtx<'_, '_>, path: &[u8], buffer_data: &[u8]) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let client = ctx.client_key();
    let mode = if arguments.flag_count(b'a') != 0 {
        FileWriteMode::Append
    } else {
        FileWriteMode::Truncate
    };
    let item = ctx.item_id();
    let operation = FileOperation::SaveBuffer {
        item,
    };
    let admission = ClientFiles::new(command_pack.clients()).write(client, path, mode, buffer_data, true);
    operation.admit(command_pack, client, admission);
    Ok(QueueFlow::Wait)
}

/// Reports a save failure before resuming the waiting item; nonterminal events do nothing.
pub(crate) fn on_file_save(item: QueueItemHandle<'_>, queue: &QueueStore, event: ClientFileEvent<'_>) -> usize {
    let ClientFileEvent::Done {
        path,
        result,
    } = event
    else {
        return 0;
    };
    if let Err(source) = result {
        let error = Error::from(ClientError::FileIo {
            path: BString::from(path),
            source,
        });
        item.report(&error);
    }
    queue.continue_item(item.item_id());
    0
}
