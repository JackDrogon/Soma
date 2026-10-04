use crate::app::file::{ClientFileEvent, ClientFiles};
use crate::app::paste::{paste_get, paste_get_top};
use crate::command::command_queues::CommandQueues;
use crate::error::{ClientError, Error, PasteBufferLookup, ServerError};
use bstr::BString;
use rustix::fs::OFlags;
use std::ptr;

use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::format::format_single_from_target;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd::{CMD_BUFFER_USAGE, CmdEntryFlags};
pub static CMD_SAVE_BUFFER_ENTRY: CommandEntry = CommandEntry {
    name: c"save-buffer",
    alias: Some(c"saveb"),
    args: ArgumentParseSpec {
        template: c"ab:",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-a] [-b buffer-name] path",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_save_buffer_exec,
};
pub static CMD_SHOW_BUFFER_ENTRY: CommandEntry = CommandEntry {
    name: c"show-buffer",
    alias: Some(c"showb"),
    args: ArgumentParseSpec {
        template: c"b:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_BUFFER_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_save_buffer_exec,
};
fn cmd_save_buffer_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let client = ctx.client_key();
    let buffer_name = arguments.get(b'b');
    let buffer = match buffer_name {
        None => paste_get_top(core),
        Some(name) => paste_get(core, name),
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
    let path = if ptr::eq(command.entry(), &CMD_SHOW_BUFFER_ENTRY) {
        let print_to_queue = core.with_registry(|registry| {
            let key = client.expect("show-buffer requires a client");
            let client = registry
                .client(key)
                .expect("queued client disappeared");
            registry
                .client_session(key)
                .is_some()
                || client
                    .flags()
                    .intersects(crate::app::server_client::ClientFlags::CONTROL)
        });
        if print_to_queue {
            ctx.print_data(buffer_data);
            return Ok(CmdFlow::Normal);
        }
        BString::from("-")
    } else {
        format_single_from_target(
            ctx.core(),
            ctx.item_id(),
            arguments
                .string(0)
                .expect("save-buffer requires a path"),
        )
    };
    let flags = if arguments.flag_count(b'a') != 0 {
        OFlags::APPEND
    } else {
        OFlags::TRUNC
    };
    let item = ctx.item_id();
    ClientFiles::new(ctx.core()).write(
        client,
        &path,
        flags,
        buffer_data,
        Some(Box::new(move |core, _client, event| {
            let ClientFileEvent::Done {
                path,
                result,
            } = event
            else {
                return 0;
            };
            let queues = CommandQueues::new(core);
            if let Err(source) = result {
                let error = Error::from(ClientError::FileIo {
                    path: BString::from(path),
                    source,
                });
                queues
                    .item(item)
                    .report(&error);
            }
            queues.continue_item(item);
            0
        })),
    );
    Ok(CmdFlow::Wait)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Message;

    mod errors {
        use super::*;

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
                crate::config::cfg::test_support::finish_loading(&mut driver.io_context());
                crate::app::paste::paste_set_bytes(core, b"payload".to_vec(), Some(b"saved")).unwrap();
                let list = crate::command::cmd::CmdList::parse(
                    core,
                    b"save-buffer -b saved /nonexistent-soma-save-errors/output; set-buffer -b continued done",
                    None,
                )
                .unwrap_or_else(|error| panic!("{:?}", error.message()));
                CommandQueues::new(core).append(None, crate::command::cmd_queue::cmdq_get_command(list, None));
                // When
                crate::command::cmd_queue::cmdq_next(None, &mut driver.io_context());
                let mut remaining = 16;
                crate::app::file::file_dispatch(&mut driver, &mut remaining);
                crate::command::cmd_queue::cmdq_next(None, &mut driver.io_context());
                // Then
                let messages = crate::app::server_actions::ServerActions::new(core).messages_newest_first();
                assert!(
                    messages
                        .iter()
                        .any(|message| message
                            .text
                            .as_slice()
                            == b"message: No such file or directory: /nonexistent-soma-save-errors/output")
                );
                assert_eq!(
                    paste_get(core, b"saved")
                        .unwrap()
                        .data(),
                    b"payload"
                );
                assert_eq!(
                    paste_get(core, b"continued")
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
