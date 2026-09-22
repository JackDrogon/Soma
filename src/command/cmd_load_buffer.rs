use crate::app::core::CoreHandle;
use crate::app::file::file_read;
pub use crate::app::server_client::client;
use crate::app::server_client::server_client_unref;
pub use crate::command::arguments::args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_get_client, cmdq_get_target_client};
use crate::format::format_single_from_target;
use crate::terminal::tty::tty_set_selection;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::app::paste::paste_set;
use crate::command::arguments::{args_get, args_has, args_string};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_queue::{cmdq_continue, cmdq_error_fmt};
use crate::platform::libc_bindings::{free, memcpy, strerror};
pub use crate::platform::libc_bindings::{size_t, u_char, u_int, uint64_t};
use crate::platform::xmalloc::{xcalloc, xmalloc, xstrdup};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_load_buffer_data {
    pub client: *mut client,
    pub item: *mut cmdq_item,
    pub name: *mut ::core::ffi::c_char,
}
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CMD_CLIENT_TFLAG: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CMD_CLIENT_CANFAIL: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const CLIENT_DEAD: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_load_buffer_entry: cmd_entry = cmd_entry {
    name: b"load-buffer\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"loadb\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"b:t:w\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 1 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-b buffer-name] [-t target-client] path\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    flags: CMD_AFTERHOOK | CMD_CLIENT_TFLAG | CMD_CLIENT_CANFAIL,
    exec: Some(
        cmd_load_buffer_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe fn cmd_load_buffer_done(
    _core: CoreHandle,
    _c: *mut client,
    mut path: *const ::core::ffi::c_char,
    mut error: ::core::ffi::c_int,
    mut closed: ::core::ffi::c_int,
    buffer: &[u8],
    mut data: *mut ::core::ffi::c_void,
) -> usize {
    let mut cdata: *mut cmd_load_buffer_data = data as *mut cmd_load_buffer_data;
    let mut tc: *mut client = (*cdata).client;
    let mut item: *mut cmdq_item = (*cdata).item;
    let bdata = buffer.as_ptr().cast::<::core::ffi::c_void>();
    let bsize = buffer.len();
    let mut copy: *mut ::core::ffi::c_void = ::core::ptr::null_mut::<::core::ffi::c_void>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if closed == 0 {
        return 0;
    }
    if error != 0 as ::core::ffi::c_int {
        cmdq_error_fmt(item, |message| {
            message.c_str(strerror(error));
            message.bytes(b": ");
            message.c_str(path);
        });
    } else if bsize != 0 as size_t {
        copy = xmalloc(bsize);
        memcpy(copy, bdata, bsize);
        if paste_set(
            copy as *mut ::core::ffi::c_char,
            bsize,
            (*cdata).name,
            &raw mut cause,
        ) != 0 as ::core::ffi::c_int
        {
            cmdq_error_fmt(item, |message| message.c_str(cause));
            free(cause as *mut ::core::ffi::c_void);
            free(copy);
        } else if !tc.is_null()
            && !(*tc).session.is_null()
            && !(*tc).flags & CLIENT_DEAD as uint64_t != 0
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
unsafe extern "C" fn cmd_load_buffer_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut cdata: *mut cmd_load_buffer_data = ::core::ptr::null_mut::<cmd_load_buffer_data>();
    let mut bufname: *const ::core::ffi::c_char = args_get(args, 'b' as u_char);
    let mut path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    cdata = xcalloc(1 as size_t, ::core::mem::size_of::<cmd_load_buffer_data>())
        as *mut cmd_load_buffer_data;
    (*cdata).item = item;
    if !bufname.is_null() {
        (*cdata).name = xstrdup(bufname);
    }
    if args_has(args, 'w' as u_char) != 0 && !tc.is_null() {
        (*cdata).client = tc;
        (*(*cdata).client).references += 1;
    }
    path = format_single_from_target(io.core_handle(), item, args_string(args, 0 as u_int));
    file_read(
        io.core_handle(),
        cmdq_get_client(item),
        path,
        Some(cmd_load_buffer_done),
        cdata as *mut ::core::ffi::c_void,
    );
    free(path as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_WAIT;
}
