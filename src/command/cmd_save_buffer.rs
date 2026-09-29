use crate::app::core::CoreHandle;
use crate::app::file::{ClientFileEvent, file_write};
use crate::app::paste::{paste_get, paste_get_top};
pub use crate::app::server_client::Client;
use crate::platform::libc_bindings::strerror;
use bstr::{BStr, BString};
use nix::errno::Errno;
use nix::fcntl::OFlag;
use std::ptr;

use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::QueueItemId;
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
unsafe fn cmd_save_buffer_done(
    core: CoreHandle,
    _c: *mut Client,
    path: &BStr,
    result: Result<&[u8], Errno>,
    item: QueueItemId,
) -> usize {
    if let Err(error) = result {
        core.state()
            .queue_item(item)
            .error_fmt(|message| {
                message.c_str(strerror(error as i32));
                message.bytes(b": ");
                message.bytes(path);
            });
    }
    core.state()
        .continue_item(item);
    0
}
unsafe fn cmd_save_buffer_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let core = ctx.core();
    let mut c: *mut Client = ctx.client();
    let flags;
    let buffer_name = arguments.get(b'b');
    let buffer = if buffer_name.is_none() {
        match paste_get_top(core) {
            Some(buffer) => buffer,
            None => {
                ctx.error_fmt(|message| message.bytes(b"no buffers"));
                return Err(CmdError);
            }
        }
    } else {
        let buffer_name = buffer_name.expect("present buffer flag must have a value");
        match paste_get(core, buffer_name) {
            Some(buffer) => buffer,
            None => {
                ctx.error_fmt(|message| {
                    message.bytes(b"no buffer ");
                    message.bytes(buffer_name);
                });
                return Err(CmdError);
            }
        }
    };
    let buffer_data = buffer.data();
    let path = if ptr::eq(command.entry(), &cmd_show_buffer_entry) {
        if !(*c)
            .session()
            .is_null()
            || (*c)
                .flags
                .intersects(crate::app::server_client::ClientFlags::CONTROL)
        {
            ctx.print_data(buffer_data);
            return Ok(CmdFlow::Normal);
        }
        BString::from("-")
    } else {
        format_single_from_target(
            ctx.core_handle(),
            ctx.item_id(),
            arguments
                .string(0)
                .expect("save-buffer requires a path"),
        )
    };
    if arguments.flag_count(b'a') != 0 {
        flags = OFlag::O_APPEND;
    } else {
        flags = OFlag::O_TRUNC;
    }
    let item = ctx.item_id();
    file_write(
        ctx.core_handle(),
        ctx.client(),
        &path,
        flags,
        buffer_data,
        Some(Box::new(move |core, client, event| {
            let ClientFileEvent::Done {
                path,
                result,
            } = event
            else {
                return 0;
            };
            cmd_save_buffer_done(core, client, path, result, item)
        })),
    );
    Ok(CmdFlow::Wait)
}
