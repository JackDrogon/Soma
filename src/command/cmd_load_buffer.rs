use crate::app::core::CoreHandle;
use crate::app::file::file_read;
pub use crate::app::server_client::client;
use crate::app::server_client::server_client_unref;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_get_client, cmdq_get_target_client};
use crate::format::format_single_from_target_bytes;
use crate::terminal::tty::tty_set_selection;
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::app::paste::paste_set;
use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_queue::{cmdq_continue, cmdq_error_fmt};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::{free, strerror};
use crate::platform::xmalloc::xmalloc;
use bstr::BString;
pub const CLIENT_DEAD: i32 = 0x200 as i32;
pub static cmd_load_buffer_entry: cmd_entry = cmd_entry {
    name: c"load-buffer",
    alias: Some(c"loadb"),
    args: args_parse {
        template: c"b:t:w",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-b buffer-name] [-t target-client] path",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_T_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL),
    exec: cmd_load_buffer_exec,
};
unsafe fn cmd_load_buffer_done(
    _core: CoreHandle,
    _c: *mut client,
    mut path: *const ::core::ffi::c_char,
    mut error: i32,
    mut closed: i32,
    buffer: &[u8],
    tc: *mut client,
    item: *mut cmdq_item,
    name: Option<&[u8]>,
) -> usize {
    let bsize = buffer.len();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    if closed == 0 {
        return 0;
    }
    if error != 0 as i32 {
        cmdq_error_fmt(item, |message| {
            message.c_str(strerror(error));
            message.bytes(b": ");
            message.c_str(path);
        });
    } else if bsize != 0 as usize {
        let copy = xmalloc(bsize);
        ptr::copy_nonoverlapping(buffer.as_ptr(), copy.cast::<u8>(), bsize);
        let paste_result = match name {
            Some(name) => paste_set(
                copy as *mut ::core::ffi::c_char,
                bsize,
                build_c_string_or_fatal(|value| value.bytes(name)).as_ptr(),
                &raw mut cause,
            ),
            None => paste_set(copy as *mut ::core::ffi::c_char, bsize, ptr::null(), &raw mut cause),
        };
        if paste_result != 0 as i32 {
            cmdq_error_fmt(item, |message| message.c_str(cause));
            free(cause as *mut ::core::ffi::c_void);
            free(copy);
        } else if !tc.is_null()
            && !(*tc)
                .session
                .is_null()
            && !(*tc).flags & CLIENT_DEAD as u64 != 0
        {
            tty_set_selection(
                &raw mut (*tc).tty,
                b"\0".as_ptr() as *const ::core::ffi::c_char,
                copy as *const ::core::ffi::c_char,
                bsize,
            );
        }
        if !tc.is_null() {
            server_client_unref(tc);
        }
    }
    cmdq_continue(item);
    0
}
unsafe fn cmd_load_buffer_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let buffer_name = arguments
        .get(b'b')
        .map(BString::from);
    let target_client = cmdq_get_target_client(item);
    let callback_client = if arguments.flag_count(b'w') != 0 && !target_client.is_null() {
        let client = &mut *target_client;
        client.references += 1;
        target_client
    } else {
        ptr::null_mut()
    };
    let path_format = arguments
        .string(0)
        .expect("load-buffer requires a path");
    let path = format_single_from_target_bytes(io.core_handle(), item, path_format);
    file_read(
        io.core_handle(),
        cmdq_get_client(item),
        build_c_string_or_fatal(|value| value.bytes(&path)).as_ptr(),
        Some(Box::new(move |core, c, path, error, closed, buffer| {
            let name = buffer_name
                .as_ref()
                .map(BString::as_ref);
            cmd_load_buffer_done(core, c, path, error, closed, buffer, callback_client, item, name)
        })),
    );
    Ok(CmdFlow::Wait)
}
