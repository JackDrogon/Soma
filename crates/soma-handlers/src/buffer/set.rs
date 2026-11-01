use std::ptr;

use bstr::BString;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_kernel::error::{CommandError, Error, PasteBufferLookup, ServerError};
use soma_kernel::queue_item::QueueFlow;
use soma_language::catalogue::buffer::CMD_DELETE_BUFFER_ENTRY;
use soma_language::command::Command;
use soma_tty::client_tty::tty_command_context::TtyOutputCommand;

pub(crate) const CMD_SET_BUFFER_EXEC: CmdExec = cmd_set_buffer_exec;
/// Executes `set-buffer` and `delete-buffer`, port of `cmd_set_buffer_exec()` in `cmd-set-buffer.c`.
/// Deletes or renames (`-n`) the selected `-b`/newest buffer, or stores data with optional `-a` append
/// and `-w` selection output to `-t`. Reports missing data/buffers and buffer naming errors.
/// # Panics
/// Panics only if the rename branch is entered without its parsed new name.
/// # Errors
/// Reports missing data/buffers, rename refusals or rejected replacement names before clipboard output.
fn cmd_set_buffer_exec(cmd: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = cmd.args();
    let command = ctx.command_borrow();
    let formats = command.formats();
    let buffers = formats.buffers();
    let buffer_use_case = command
        .server()
        .buffer_use_case();
    let target_client = ctx.target_client_key();
    let requested_name = arguments.get(b'b');
    let named_buffer = requested_name.and_then(|name| buffers.get(name));

    // Step 1: delete and rename resolve the same existing buffer before considering replacement data.
    let deleting = ptr::eq(cmd.entry(), &CMD_DELETE_BUFFER_ENTRY);
    let new_name = arguments.get(b'n');
    if deleting || new_name.is_some() {
        let buffer = if requested_name.is_some() {
            named_buffer.clone()
        } else {
            buffers.get_top()
        };
        let Some(buffer) = buffer else {
            let error = Error::from(ServerError::PasteBufferMissing {
                lookup: match requested_name {
                    Some(name) => PasteBufferLookup::Unknown(BString::from(name)),
                    None => PasteBufferLookup::Top,
                },
            });
            ctx.report(&error);
            return Err(error);
        };
        if deleting {
            buffer_use_case.free(buffer.name(), buffer.order());
            return Ok(QueueFlow::Normal);
        }
        if let Err(error) = buffer_use_case.rename(buffer.name(), new_name.expect("rename branch has a name")) {
            ctx.report(&error);
            return Err(error);
        }
        return Ok(QueueFlow::Normal);
    }

    // Step 2: own appended bytes and the optional selection copy before replacing the buffer.
    let Some(data) = arguments.string(0) else {
        let error = Error::from(CommandError::ArgumentsDataMissing);
        ctx.report(&error);
        return Err(error);
    };
    if data.is_empty() {
        return Ok(QueueFlow::Normal);
    }
    let mut new_data = Vec::new();
    if arguments.flag_count(b'a') != 0
        && let Some(buffer) = named_buffer
    {
        new_data.extend_from_slice(buffer.data());
    }
    new_data.extend_from_slice(data);
    let selection = if arguments.flag_count(b'w') != 0 {
        target_client.map(|client| (client, new_data.clone()))
    } else {
        None
    };
    let requested_name: Option<&[u8]> = requested_name.map(|name| name.as_ref());
    if let Err(error) = buffer_use_case.set(new_data, requested_name) {
        ctx.report(&error);
        return Err(error);
    }
    if let Some((client, selection)) = selection {
        // Step 3: publish clipboard selection only after storage accepted the replacement.
        command
            .clients()
            .output()
            .send(client, TtyOutputCommand::Selection(b"", &selection));
    }
    Ok(QueueFlow::Normal)
}

#[cfg(test)]
mod tests {
    mod errors {
        use std::rc::Rc;

        use soma_command::queue::queues::cmdq_next;
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::error::Message;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_state::{QueueState, QueueStateFlags};
        use soma_test_harness::local_runtime::run_local as run_role;

        use crate::test_fixtures::IoFixture;

        /// Given rejected names, when buffer commands run, then control replies retain the original error bytes.
        #[test]
        fn command_messages_keep_bytes() {
            use soma_command::parser;
            use soma_config::options;

            use crate::test_fixtures;
            use crate::test_fixtures::root::control;
            run_role(|| async {
                let core = test_fixtures::test_core();
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(options::option_def::OptionDef::find(b"message-limit").unwrap(), None);
                let server = core.server_borrow();
                server
                    .buffer_use_case()
                    .set(b"original".to_vec(), Some(b"named"))
                    .unwrap();
                let client = control::queued_client(&core);
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(ClientFlags::CONTROL | ClientFlags::UTF8, ClientFlags::empty());
                    });
                let root = core.shared_state();
                let mut driver = IoFixture::start(core).unwrap();
                for (command, expected) in [
                    (b"set-buffer -b '' data".as_slice(), b"empty buffer name".as_slice()),
                    (b"set-buffer -b raw-\\377 data", b"invalid buffer name: raw-\xff"),
                    (b"set-buffer -b named -n ''", b"new name is empty"),
                    (b"set-buffer -b named -n raw-\\376", b"invalid buffer name: raw-\xfe"),
                ] {
                    let commands = parser::entry::parse(root.command_borrow(), command, None)
                        .unwrap_or_else(|error| panic!("buffer command: {:?}", error.message()));
                    let state = Rc::new(
                        root.mux_borrow()
                            .with_registry(|_registry| QueueState::new(None, None, QueueStateFlags::NO_HOOKS)),
                    );
                    root.client_borrow()
                        .admission()
                        .append(Some(client), cmdq_get_command(commands, Some(state)));

                    cmdq_next(root.command_borrow(), Some(client), &mut driver.io_context());

                    let replies = control::replies(&root, client);
                    assert!(
                        replies
                            .iter()
                            .any(|line| line == expected),
                        "{command:?}: {replies:?}"
                    );
                    let formats = root.format_borrow();
                    let buffer = formats
                        .buffers()
                        .get(b"named")
                        .unwrap();
                    assert_eq!(buffer.data(), b"original");
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}
