use crate::app::core::CoreHandle;
use crate::app::file::file_read;
pub use crate::app::server_client::client;
use crate::app::server_client::server_client_unref;
use crate::command::arguments::Args;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_get_client, cmdq_get_target_client};
use crate::format::format_single_from_target;
use crate::terminal::tty::tty_set_selection;
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::app::paste::paste_set;
use crate::command::arguments::{args_get, args_has, args_string};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_queue::{cmdq_continue, cmdq_error_fmt};
use crate::platform::libc_bindings::{free, strerror};
use crate::platform::xmalloc::{xcalloc, xmalloc, xstrdup};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_load_buffer_data {
    pub client: *mut client,
    pub item: *mut cmdq_item,
    pub name: *mut ::core::ffi::c_char,
}
use crate::command::cmd::CmdEntryFlags;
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
    cdata: *mut cmd_load_buffer_data,
) -> usize {
    let mut tc: *mut client = (*cdata).client;
    let mut item: *mut cmdq_item = (*cdata).item;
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
        if paste_set(copy as *mut ::core::ffi::c_char, bsize, (*cdata).name, &raw mut cause) != 0 as i32 {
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
    free((*cdata).name as *mut ::core::ffi::c_void);
    free(cdata as *mut ::core::ffi::c_void);
    0
}
unsafe fn cmd_load_buffer_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let mut tc: *mut client = cmdq_get_target_client(item);
    let cdata = xcalloc(1, size_of::<cmd_load_buffer_data>()) as *mut cmd_load_buffer_data;
    let mut bufname: *const ::core::ffi::c_char = args_get(args, 'b' as u8);
    (*cdata).item = item;
    if !bufname.is_null() {
        (*cdata).name = xstrdup(bufname);
    }
    if args_has(args, 'w' as u8) != 0 && !tc.is_null() {
        (*cdata).client = tc;
        let client = &mut *(*cdata).client;
        client.references += 1;
    }
    let path = format_single_from_target(io.core_handle(), item, args_string(args, 0));
    file_read(
        io.core_handle(),
        cmdq_get_client(item),
        path,
        Some(Box::new(move |core, c, path, error, closed, buffer| {
            cmd_load_buffer_done(core, c, path, error, closed, buffer, cdata)
        })),
    );
    free(path as *mut ::core::ffi::c_void);
    Ok(CmdFlow::Wait)
}
