use crate::app::core::CoreHandle;
use crate::app::file::file_write;
use crate::app::paste::{paste_buffer, paste_buffer_data, paste_get_name, paste_get_top};
pub use crate::app::server_client::client;
use crate::platform::libc_bindings::{free, strerror};
use std::ptr;

use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_has, args_string};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_continue, cmdq_error_fmt, cmdq_get_client, cmdq_print_data};
use crate::format::format_single_from_target;
use crate::platform::xmalloc::xstrdup;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::cmd::{CMD_BUFFER_USAGE, CmdEntryFlags};
pub use crate::platform::libc_bindings::{O_APPEND, O_TRUNC};
pub const CLIENT_CONTROL: i32 = 0x2000 as i32;
pub static cmd_save_buffer_entry: cmd_entry = cmd_entry {
    name: c"save-buffer",
    alias: Some(c"saveb"),
    args: args_parse {
        template: c"ab:",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-a] [-b buffer-name] path",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_save_buffer_exec,
};
pub static cmd_show_buffer_entry: cmd_entry = cmd_entry {
    name: c"show-buffer",
    alias: Some(c"showb"),
    args: args_parse {
        template: c"b:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_BUFFER_USAGE,
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_save_buffer_exec,
};
unsafe fn cmd_save_buffer_done(
    _core: CoreHandle,
    _c: *mut client,
    mut path: *const ::core::ffi::c_char,
    mut error: i32,
    mut closed: i32,
    _buffer: &[u8],
    item: *mut cmdq_item,
) -> usize {
    if closed == 0 {
        return 0;
    }
    if error != 0 as i32 {
        cmdq_error_fmt(item, |message| {
            message.c_str(strerror(error));
            message.bytes(b": ");
            message.c_str(path);
        });
    }
    cmdq_continue(item);
    0
}
unsafe fn cmd_save_buffer_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let mut c: *mut client = cmdq_get_client(item);
    let mut pb: *mut paste_buffer = ptr::null_mut();
    let mut flags: i32 = 0;
    let mut bufname: *const ::core::ffi::c_char = args_get(args, 'b' as u8);
    let mut bufdata: *const ::core::ffi::c_char = ptr::null();
    let mut bufsize: usize = 0;
    let mut path: *mut ::core::ffi::c_char = ptr::null_mut();
    if bufname.is_null() {
        pb = paste_get_top(ptr::null_mut());
        if pb.is_null() {
            cmdq_error_fmt(item, |message| message.bytes(b"no buffers"));
            return Err(CmdError);
        }
    } else {
        pb = paste_get_name(bufname);
        if pb.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"no buffer ");
                message.c_str(bufname);
            });
            return Err(CmdError);
        }
    }
    bufdata = paste_buffer_data(pb, &raw mut bufsize);
    if ptr::eq(command.entry(), &cmd_show_buffer_entry) {
        if !(*c)
            .session
            .is_null()
            || (*c).flags & CLIENT_CONTROL as u64 != 0
        {
            let bytes = if bufsize == 0 {
                &[]
            } else {
                ::core::slice::from_raw_parts(bufdata.cast::<u8>(), bufsize)
            };
            cmdq_print_data(item, bytes);
            return Ok(CmdFlow::Normal);
        }
        path = xstrdup(b"-\0".as_ptr() as *const ::core::ffi::c_char);
    } else {
        path = format_single_from_target(io.core_handle(), item, args_string(args, 0 as u32));
    }
    if args_has(args, b'a') != 0 {
        flags = O_APPEND;
    } else {
        flags = O_TRUNC;
    }
    file_write(
        io.core_handle(),
        cmdq_get_client(item),
        path,
        flags,
        bufdata as *const ::core::ffi::c_void,
        bufsize,
        Some(Box::new(move |core, c, path, error, closed, buffer| {
            cmd_save_buffer_done(core, c, path, error, closed, buffer, item)
        })),
    );
    free(path as *mut ::core::ffi::c_void);
    Ok(CmdFlow::Wait)
}
