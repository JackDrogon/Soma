pub use crate::app::paste::paste_buffer;
use crate::app::paste::{
    paste_buffer_data, paste_free, paste_get_name, paste_get_top, paste_rename, paste_set,
};
pub use crate::app::server_client::client;
pub use crate::command::arguments::args;
use crate::command::arguments::{args_count, args_get, args_has, args_string};
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target_client};
use crate::platform::libc_bindings::{free, memcpy, strlen};
use crate::platform::xmalloc::{xmalloc, xrealloc, xstrdup};
use crate::terminal::tty::tty_set_selection;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::{size_t, u_char, u_int};
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CMD_CLIENT_TFLAG: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CMD_CLIENT_CANFAIL: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const CMD_BUFFER_USAGE: [::core::ffi::c_char; 17] = unsafe {
    ::core::mem::transmute::<[u8; 17], [::core::ffi::c_char; 17]>(*b"[-b buffer-name]\0")
};
#[unsafe(no_mangle)]
pub static mut cmd_set_buffer_entry: cmd_entry = cmd_entry {
    name: b"set-buffer\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"setb\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"ab:t:n:w\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-aw] [-b buffer-name] [-n new-buffer-name] [-t target-client] [data]\0".as_ptr()
        as *const ::core::ffi::c_char,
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
        cmd_set_buffer_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_delete_buffer_entry: cmd_entry = cmd_entry {
    name: b"delete-buffer\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"deleteb\0".as_ptr() as *const ::core::ffi::c_char,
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
        cmd_set_buffer_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_set_buffer_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut bufname: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut bufdata: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut olddata: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut bufsize: size_t = 0 as size_t;
    let mut newsize: size_t = 0;
    if !args_get(args, 'b' as u_char).is_null() {
        bufname = xstrdup(args_get(args, 'b' as u_char));
        pb = paste_get_name(bufname);
    }
    '_fail: {
        if cmd_get_entry(self_0) == &raw const cmd_delete_buffer_entry {
            if pb.is_null() {
                if !bufname.is_null() {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"unknown buffer: ");
                        message.c_str(bufname);
                    });
                    break '_fail;
                } else {
                    pb = paste_get_top(&raw mut bufname);
                }
            }
            if pb.is_null() {
                cmdq_error_fmt(item, |message| message.bytes(b"no buffer"));
            } else {
                paste_free(pb);
                free(bufname as *mut ::core::ffi::c_void);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
        } else if args_has(args, 'n' as u_char) != 0 {
            if pb.is_null() {
                if !bufname.is_null() {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"unknown buffer: ");
                        message.c_str(bufname);
                    });
                    break '_fail;
                } else {
                    pb = paste_get_top(&raw mut bufname);
                }
            }
            if pb.is_null() {
                cmdq_error_fmt(item, |message| message.bytes(b"no buffer"));
            } else if paste_rename(bufname, args_get(args, 'n' as u_char), &raw mut cause)
                != 0 as ::core::ffi::c_int
            {
                cmdq_error_fmt(item, |message| message.c_str(cause));
            } else {
                free(bufname as *mut ::core::ffi::c_void);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
        } else if args_count(args) != 1 as u_int {
            cmdq_error_fmt(item, |message| message.bytes(b"no data specified"));
        } else {
            newsize = strlen(args_string(args, 0 as u_int));
            if newsize == 0 as size_t {
                free(bufname as *mut ::core::ffi::c_void);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
            if args_has(args, 'a' as u_char) != 0 && !pb.is_null() {
                olddata = paste_buffer_data(pb, &raw mut bufsize);
                bufdata = xmalloc(bufsize) as *mut ::core::ffi::c_char;
                memcpy(
                    bufdata as *mut ::core::ffi::c_void,
                    olddata as *const ::core::ffi::c_void,
                    bufsize,
                );
            }
            bufdata = xrealloc(
                bufdata as *mut ::core::ffi::c_void,
                bufsize.wrapping_add(newsize),
            ) as *mut ::core::ffi::c_char;
            memcpy(
                bufdata.offset(bufsize as isize) as *mut ::core::ffi::c_void,
                args_string(args, 0 as u_int) as *const ::core::ffi::c_void,
                newsize,
            );
            bufsize = bufsize.wrapping_add(newsize);
            if paste_set(bufdata, bufsize, bufname, &raw mut cause) != 0 as ::core::ffi::c_int {
                cmdq_error_fmt(item, |message| message.c_str(cause));
            } else {
                if args_has(args, 'w' as u_char) != 0 && !tc.is_null() {
                    tty_set_selection(
                        &raw mut (*tc).tty,
                        b"\0".as_ptr() as *const ::core::ffi::c_char,
                        bufdata,
                        bufsize,
                    );
                }
                free(bufname as *mut ::core::ffi::c_void);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
        }
    }
    free(bufdata as *mut ::core::ffi::c_void);
    free(bufname as *mut ::core::ffi::c_void);
    free(cause as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_ERROR;
}
