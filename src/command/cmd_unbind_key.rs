pub use crate::command::arguments::args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::command::arguments::{args_get, args_has, args_string};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_queue::cmdq_error_fmt;
use crate::config::key_bindings::{
    key_bindings_get_table, key_bindings_remove, key_bindings_remove_table,
};
pub use crate::config::key_string::key_code;
use crate::config::key_string::{key_code_special, key_string_lookup_string};
pub use crate::platform::libc_bindings::{u_char, u_int};
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_unbind_key_entry: cmd_entry = cmd_entry {
    name: b"unbind-key\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"unbind\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"anqT:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-anq] [-T key-table] key\0".as_ptr() as *const ::core::ffi::c_char,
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
        cmd_unbind_key_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_unbind_key_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut key: key_code = 0;
    let mut tablename: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut keystr: *const ::core::ffi::c_char = args_string(args, 0 as u_int);
    let mut quiet: ::core::ffi::c_int = args_has(args, 'q' as u_char);
    if args_has(args, 'a' as u_char) != 0 {
        if !keystr.is_null() {
            if quiet == 0 {
                cmdq_error_fmt(item, |message| message.bytes(b"key given with -a"));
            }
            return cmd_retval::CMD_RETURN_ERROR;
        }
        tablename = args_get(args, 'T' as u_char);
        if tablename.is_null() {
            if args_has(args, 'n' as u_char) != 0 {
                tablename = b"root\0".as_ptr() as *const ::core::ffi::c_char;
            } else {
                tablename = b"prefix\0".as_ptr() as *const ::core::ffi::c_char;
            }
        }
        if key_bindings_get_table(tablename, 0 as ::core::ffi::c_int).is_null() {
            if quiet == 0 {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"table ");
                    message.c_str(tablename);
                    message.bytes(b" doesn't exist");
                });
            }
            return cmd_retval::CMD_RETURN_ERROR;
        }
        key_bindings_remove_table(tablename);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if keystr.is_null() {
        if quiet == 0 {
            cmdq_error_fmt(item, |message| message.bytes(b"missing key"));
        }
        return cmd_retval::CMD_RETURN_ERROR;
    }
    key = key_string_lookup_string(keystr);
    if key == key_code_special::KEYC_NONE.0 as key_code
        || key == key_code_special::KEYC_UNKNOWN.0 as key_code
    {
        if quiet == 0 {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"unknown key: ");
                message.c_str(keystr);
            });
        }
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_has(args, 'T' as u_char) != 0 {
        tablename = args_get(args, 'T' as u_char);
        if key_bindings_get_table(tablename, 0 as ::core::ffi::c_int).is_null() {
            if quiet == 0 {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"table ");
                    message.c_str(tablename);
                    message.bytes(b" doesn't exist");
                });
            }
            return cmd_retval::CMD_RETURN_ERROR;
        }
    } else if args_has(args, 'n' as u_char) != 0 {
        tablename = b"root\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        tablename = b"prefix\0".as_ptr() as *const ::core::ffi::c_char;
    }
    key_bindings_remove(tablename, key);
    return cmd_retval::CMD_RETURN_NORMAL;
}
