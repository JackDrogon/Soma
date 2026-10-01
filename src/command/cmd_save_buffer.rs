use crate::app::file::{ClientFileEvent, ClientFiles, write_file_error};
use crate::app::paste::{paste_get, paste_get_top};
use crate::command::command_queues::CommandQueues;
use bstr::BString;
use nix::fcntl::OFlag;
use std::ptr;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::format::format_single_from_target;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd::{CMD_BUFFER_USAGE, CmdEntryFlags};
pub static cmd_save_buffer_entry: CommandEntry = CommandEntry {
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
pub static cmd_show_buffer_entry: CommandEntry = CommandEntry {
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
        None => match paste_get_top(core) {
            Some(buffer) => buffer,
            None => {
                ctx.error_fmt(|message| message.bytes(b"no buffers"));
                return Err(CmdError);
            }
        },
        Some(buffer_name) => match paste_get(core, buffer_name) {
            Some(buffer) => buffer,
            None => {
                ctx.error_fmt(|message| {
                    message.bytes(b"no buffer ");
                    message.bytes(buffer_name);
                });
                return Err(CmdError);
            }
        },
    };
    let buffer_data = buffer.data();
    let path = if ptr::eq(command.entry(), &cmd_show_buffer_entry) {
        let print_to_queue = core.with_registry(|registry| {
            let key = client.expect("show-buffer requires a client");
            let client = registry
                .client(key)
                .expect("queued client disappeared");
            registry
                .client_session(key)
                .is_some()
                || client
                    .flags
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
        OFlag::O_APPEND
    } else {
        OFlag::O_TRUNC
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
            if let Err(error) = result {
                queues
                    .item(item)
                    .error_fmt(|message| write_file_error(message, error, path));
            }
            queues.continue_item(item);
            0
        })),
    );
    Ok(CmdFlow::Wait)
}
