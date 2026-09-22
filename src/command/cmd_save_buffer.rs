use crate::app::core::CoreHandle;
use crate::app::file::file_write;
use crate::app::paste::{paste_buffer, paste_buffer_data, paste_get_name, paste_get_top};
pub use crate::app::server_client::client;
use crate::platform::libc_bindings::{free, strerror};

pub use crate::command::arguments::args;
use crate::command::arguments::{args_get, args_has, args_string};
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_continue, cmdq_error_fmt, cmdq_get_client, cmdq_print_data};
use crate::format::format_single_from_target;
use crate::platform::xmalloc::xstrdup;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::{O_APPEND, O_TRUNC, size_t, u_char, u_int, uint64_t};
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CMD_BUFFER_USAGE: [::core::ffi::c_char; 17] = unsafe {
    ::core::mem::transmute::<[u8; 17], [::core::ffi::c_char; 17]>(*b"[-b buffer-name]\0")
};
#[unsafe(no_mangle)]
pub static mut cmd_save_buffer_entry: cmd_entry = cmd_entry {
    name: b"save-buffer\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"saveb\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"ab:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 1 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-a] [-b buffer-name] path\0".as_ptr() as *const ::core::ffi::c_char,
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
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_save_buffer_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_show_buffer_entry: cmd_entry = cmd_entry {
    name: b"show-buffer\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"showb\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"b:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: CMD_BUFFER_USAGE.as_ptr(),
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
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_save_buffer_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe fn cmd_save_buffer_done(
    _core: CoreHandle,
    _c: *mut client,
    mut path: *const ::core::ffi::c_char,
    mut error: ::core::ffi::c_int,
    mut closed: ::core::ffi::c_int,
    _buffer: &[u8],
    mut data: *mut ::core::ffi::c_void,
) -> usize {
    let mut item: *mut cmdq_item = data as *mut cmdq_item;
    if closed == 0 {
        return 0;
    }
    if error != 0 as ::core::ffi::c_int {
        cmdq_error_fmt(item, |message| {
            message.c_str(strerror(error));
            message.bytes(b": ");
            message.c_str(path);
        });
    }
    cmdq_continue(item);
    0
}
unsafe extern "C" fn cmd_save_buffer_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut c: *mut client = cmdq_get_client(item);
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut flags: ::core::ffi::c_int = 0;
    let mut bufname: *const ::core::ffi::c_char = args_get(args, 'b' as u_char);
    let mut bufdata: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut bufsize: size_t = 0;
    let mut path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if bufname.is_null() {
        pb = paste_get_top(::core::ptr::null_mut::<*mut ::core::ffi::c_char>());
        if pb.is_null() {
            cmdq_error_fmt(item, |message| message.bytes(b"no buffers"));
            return cmd_retval::CMD_RETURN_ERROR;
        }
    } else {
        pb = paste_get_name(bufname);
        if pb.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"no buffer ");
                message.c_str(bufname);
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    bufdata = paste_buffer_data(pb, &raw mut bufsize);
    if cmd_get_entry(self_0) == &raw const cmd_show_buffer_entry {
        if !(*c).session.is_null() || (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
            let bytes = if bufsize == 0 {
                &[]
            } else {
                ::core::slice::from_raw_parts(bufdata.cast::<u8>(), bufsize)
            };
            cmdq_print_data(item, bytes);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        path = xstrdup(b"-\0".as_ptr() as *const ::core::ffi::c_char);
    } else {
        path = format_single_from_target(io.core_handle(), item, args_string(args, 0 as u_int));
    }
    if args_has(args, 'a' as u_char) != 0 {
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
        Some(cmd_save_buffer_done),
        item as *mut ::core::ffi::c_void,
    );
    free(path as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_WAIT;
}
