use crate::app::core::CoreHandle;
use crate::app::file::{ClientFileEvent, file_read};
pub use crate::app::server_client::Client;
use crate::app::server_client::server_client_unref;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::QueueItemId;
use crate::format::format_single_from_target;
use crate::terminal::tty::tty_set_selection;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::app::paste::paste_set_bytes;
use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::cmd_get_args;
use crate::platform::libc_bindings::strerror;
use bstr::{BStr, BString};
use nix::errno::Errno;

pub static cmd_load_buffer_entry: CommandEntry = CommandEntry {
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
unsafe fn cmd_load_buffer_done(
    core: CoreHandle,
    _c: *mut Client,
    path: &BStr,
    result: Result<&[u8], Errno>,
    tc: *mut Client,
    item: QueueItemId,
    name: Option<&[u8]>,
) -> usize {
    if let Err(error) = result {
        core.state()
            .queue_item(item)
            .error_fmt(|message| {
                message.c_str(strerror(error as i32));
                message.bytes(b": ");
                message.bytes(path);
            });
    } else if let Ok(buffer) = result
        && !buffer.is_empty()
    {
        if let Err(error) = paste_set_bytes(core.state(), buffer.to_vec(), name) {
            let cause = error.message();
            core.state()
                .queue_item(item)
                .error_fmt(|message| message.bytes(&cause));
        } else if !tc.is_null()
            && !(*tc)
                .session()
                .is_null()
            && !(*tc)
                .flags
                .intersects(crate::app::server_client::ClientFlags::DEAD)
        {
            tty_set_selection(
                &raw mut (*tc).tty,
                c"".as_ptr(),
                buffer
                    .as_ptr()
                    .cast(),
                buffer.len(),
            );
        }
        if !tc.is_null() {
            server_client_unref(tc);
        }
    }
    core.state()
        .continue_item(item);
    0
}
unsafe fn cmd_load_buffer_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let buffer_name = arguments
        .get(b'b')
        .map(BString::from);
    let target_client = ctx.target_client();
    let callback_client = if arguments.flag_count(b'w') != 0 && !target_client.is_null() {
        let client = &mut *target_client;
        crate::app::server_client::server_client_add_ref(client);
        target_client
    } else {
        ptr::null_mut()
    };
    let path_format = arguments
        .string(0)
        .expect("load-buffer requires a path");
    let item = ctx.item_id();
    let path = format_single_from_target(ctx.core_handle(), item, path_format);
    file_read(
        ctx.core_handle(),
        ctx.client(),
        &path,
        Some(Box::new(move |core, client, event| {
            let ClientFileEvent::Done {
                path,
                result,
            } = event
            else {
                return 0;
            };
            let name = buffer_name
                .as_ref()
                .map(BString::as_ref);
            cmd_load_buffer_done(core, client, path, result, callback_client, item, name)
        })),
    );
    Ok(CmdFlow::Wait)
}
