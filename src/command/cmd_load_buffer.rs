use crate::app::core::CoreState;
use crate::app::file::{ClientFileEvent, ClientFiles, write_file_error};
use crate::app::server_client::ClientView;
use crate::app::server_client::{ClientFlags, dispatch_client_tty_output};
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::QueueItemId;
use crate::command::command_queues::CommandQueues;
use crate::format::format_single_from_target;
use crate::mux::model::ClientKey;
use crate::terminal::tty::TtyOutputCommand;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::app::paste::paste_set_bytes;
use crate::command::cmd::CmdEntryFlags;
use bstr::{BStr, BString};
use std::io;

pub static CMD_LOAD_BUFFER_ENTRY: CommandEntry = CommandEntry {
    name: c"load-buffer",
    alias: Some(c"loadb"),
    args: ArgumentParseSpec {
        template: c"b:t:w",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-b buffer-name] [-t target-client] path",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_T_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL),
    exec: cmd_load_buffer_exec,
};
/// Captured file-read completion state; only the optional selection client is pinned separately.
struct LoadBufferCompletion {
    client: Option<ClientKey>,
    item: QueueItemId,
    name: Option<BString>,
}

impl LoadBufferCompletion {
    fn complete(&self, core: &CoreState, path: &BStr, result: io::Result<&[u8]>) -> usize {
        let item = self.item;
        if let Err(error) = result {
            CommandQueues::new(core)
                .item(item)
                .error_fmt(|message| write_file_error(message, &error, path));
        } else if let Ok(buffer) = result
            && !buffer.is_empty()
        {
            let name = self
                .name
                .as_ref()
                .map(BString::as_ref);
            if let Err(error) = paste_set_bytes(core, buffer.to_vec(), name) {
                let cause = error.message();
                CommandQueues::new(core)
                    .item(item)
                    .error_fmt(|message| message.bytes(&cause));
            } else if let Some(client) = self.client {
                let attached = core.with_registry(|registry| {
                    let client = registry
                        .client(client)
                        .expect("selection client is pinned");
                    client
                        .session_key()
                        .is_some()
                        && !client
                            .flags()
                            .contains(ClientFlags::DEAD)
                });
                if attached {
                    dispatch_client_tty_output(core, client, TtyOutputCommand::Selection(b"", buffer));
                }
            }
            if let Some(client) = self.client {
                ClientView::new(core, client).release();
            }
        }
        CommandQueues::new(core).continue_item(item);
        0
    }
}
fn cmd_load_buffer_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let buffer_name = arguments
        .get(b'b')
        .map(BString::from);
    let callback_client = if arguments.flag_count(b'w') != 0 {
        ctx.target_client_key()
    } else {
        None
    };
    if let Some(client) = callback_client {
        ctx.core()
            .with_registry_mut(|registry| registry.pin_client(client))
            .unwrap_or_else(|_| crate::fatalx!("failed to pin selection client"));
    }
    let path_format = arguments
        .string(0)
        .expect("load-buffer requires a path");
    let item = ctx.item_id();
    let completion = LoadBufferCompletion {
        client: callback_client,
        item,
        name: buffer_name,
    };
    let path = format_single_from_target(ctx.core(), item, path_format);
    ClientFiles::new(ctx.core()).read(
        ctx.client_key(),
        &path,
        Some(Box::new(move |core, _client, event| {
            let ClientFileEvent::Done {
                path,
                result,
            } = event
            else {
                return 0;
            };
            completion.complete(core, path, result)
        })),
    );
    Ok(CmdFlow::Wait)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod completion {
        use super::*;

        /// Given a failed read with a raw-byte path, when completed, then the error is recorded and no buffer appears.
        #[test]
        fn failed_reads_keep_the_path_and_do_not_create_a_buffer() {
            crate::app::driver::run_role(|| async {
                // Given
                let core = crate::app::core::test_support::test_core();
                let root = core.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(core).unwrap();
                let core = root.as_ref();
                crate::config::cfg::test_support::finish_loading(&mut driver.io_context());
                core.global_options()
                    .borrow_mut()
                    .set_default(core, crate::config::options::OptionDef::find(b"message-limit").unwrap());
                let item = CommandQueues::new(core).append(
                    None,
                    crate::command::cmd_queue::QueueItemBatch::callback(b"load-buffer", |_, _| {
                        Ok(CmdFlow::Normal)
                    }),
                );
                let completion = LoadBufferCompletion {
                    client: None,
                    item,
                    name: Some(BString::from(b"failed")),
                };

                // When
                assert_eq!(
                    completion.complete(
                        core,
                        BStr::new(b"file-\xfe"),
                        Err(io::Error::from(rustix::io::Errno::NOENT))
                    ),
                    0
                );

                // Then
                assert!(crate::app::paste::paste_get(core, b"failed").is_none(), "failed read created a buffer");
                let messages = crate::app::server_actions::ServerActions::new(core).messages_newest_first();
                assert_eq!(
                    messages[0]
                        .text
                        .as_slice(),
                    b"message: No such file or directory: file-\xfe"
                );
                crate::command::cmd_queue::cmdq_next(None, &mut driver.io_context());
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given an empty or raw-byte file, when reading completes, then only nonempty data creates a buffer.
        #[test]
        fn empty_files_do_not_create_buffers_and_non_utf8_bytes_survive() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let item = CommandQueues::new(&core).append(
                None,
                crate::command::cmd_queue::QueueItemBatch::callback(b"load-buffer", |_, _| Ok(CmdFlow::Normal)),
            );

            // When / Then
            let completion = LoadBufferCompletion {
                client: None,
                item,
                name: Some(BString::from(b"raw")),
            };
            for bytes in [b"".as_slice(), b"value-\xff"] {
                assert_eq!(completion.complete(&core, BStr::new(b"file-\xfe"), Ok(bytes)), 0);
                let buffer = crate::app::paste::paste_get(&core, b"raw");
                if bytes.is_empty() {
                    assert!(buffer.is_none(), "empty file created a buffer");
                } else {
                    assert_eq!(
                        buffer
                            .unwrap()
                            .data(),
                        bytes,
                        "file bytes changed"
                    );
                }
            }
            crate::command::cmd_queue::test_support::drain_global_queue(core);
        }
    }
}
