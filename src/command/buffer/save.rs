use crate::client::file::{ClientFileEvent, ClientFiles};
use crate::command::file_operations::FileOperation;
use crate::command::queue::CmdCtx;
use crate::command::queue::QueueItemHandle;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{ClientError, Error, PasteBufferLookup, ServerError};
use crate::queue::QueueStore;
use bstr::BString;
use rustix::fs::OFlags;
use std::ptr;

use crate::command::table::{CmdExec, CmdResult};
use crate::format::format_single_from_target;
use crate::kernel::queue_item::QueueFlow;
use crate::language::Command;
use crate::language::catalogue::buffer::CMD_SHOW_BUFFER_ENTRY;

pub(in crate::command) const CMD_SAVE_BUFFER_EXEC: CmdExec = cmd_save_buffer_exec;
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
    let flags = if arguments.flag_count(b'a') != 0 {
        OFlags::APPEND
    } else {
        OFlags::TRUNC
    };
    let item = ctx.item_id();
    let operation = FileOperation::SaveBuffer {
        item,
    };
    let admission = ClientFiles::new(command_pack.clients()).write(client, path, flags, buffer_data, true);
    operation.admit(command_pack, client, admission);
    Ok(QueueFlow::Wait)
}

/// Reports a save failure before resuming the waiting item; nonterminal events do nothing.
pub(in crate::command) fn on_file_save(
    item: QueueItemHandle<'_>,
    queue: &QueueStore,
    event: ClientFileEvent<'_>,
) -> usize {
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

#[cfg(test)]
mod tests {
    use crate::kernel::error::Message;

    mod errors {
        use super::*;
        use crate::command::queue::cmdq_next;
        use crate::config::test_support::finish_loading;
        use crate::queue::cmdq_get_command;

        /// Given a missing output directory, when save completion fails, then its error and queue continuation survive.
        #[test]
        fn failed_saves_report_and_continue() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                crate::command::test_support::initialize_options(&owner);
                let root = owner.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let core = root.as_ref();
                finish_loading(core, &mut driver.io_context());
                let server = core.server_borrow();
                server
                    .buffer_use_case()
                    .set(b"payload".to_vec(), Some(b"saved"))
                    .unwrap();
                let list = crate::command::parser::parse(
                    core.command_borrow(),
                    b"save-buffer -b saved /nonexistent-soma-save-errors/output; set-buffer -b continued done",
                    None,
                )
                .unwrap_or_else(|error| panic!("{:?}", error.message()));
                core.client_borrow()
                    .admission()
                    .append(None, cmdq_get_command(list, None));
                // When
                cmdq_next(core.command_borrow(), None, &mut driver.io_context());
                let mut remaining = 16;
                driver.dispatch_file_work(&mut remaining);
                cmdq_next(core.command_borrow(), None, &mut driver.io_context());
                // Then
                let messages = core
                    .ui_borrow()
                    .message_log()
                    .newest_first();
                assert!(
                    messages
                        .iter()
                        .any(|message| message
                            .text
                            .as_slice()
                            == b"message: No such file or directory: /nonexistent-soma-save-errors/output")
                );
                let buffers = core
                    .format_borrow()
                    .buffers();
                assert_eq!(
                    buffers
                        .get(b"saved")
                        .unwrap()
                        .data(),
                    b"payload"
                );
                assert_eq!(
                    buffers
                        .get(b"continued")
                        .unwrap()
                        .data(),
                    b"done"
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}
