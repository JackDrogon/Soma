pub use crate::command::arguments::args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::command::arguments::{
    args_count, args_get, args_has, args_string, args_type, args_value, args_values, cmd_list,
};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_parse::{
    cmd_parse_from_arguments, cmd_parse_from_string, cmd_parse_input, cmd_parse_result,
    cmd_parse_status,
};
use crate::command::cmd_queue::cmdq_error_fmt;
use crate::config::key_bindings::key_bindings_add;
pub use crate::config::key_string::key_code;
use crate::config::key_string::key_code_special;
use crate::config::key_string::key_string_lookup_string;
use crate::platform::libc_bindings::free;
pub use crate::platform::libc_bindings::{u_char, u_int};
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_bind_key_entry: cmd_entry = cmd_entry {
    name: b"bind-key\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"bind\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"nrN:T:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 1 as ::core::ffi::c_int,
        upper: -1 as ::core::ffi::c_int,
        cb: Some(
            cmd_bind_key_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage: b"[-nr] [-T key-table] [-N note] key [command [argument ...]]\0".as_ptr()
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
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_bind_key_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_bind_key_args_parse(
    _args: *mut args,
    _idx: u_int,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
}
unsafe extern "C" fn cmd_bind_key_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut key: key_code = 0;
    let mut tablename: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut note: *const ::core::ffi::c_char = args_get(args, 'N' as u_char);
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    let mut repeat: ::core::ffi::c_int = 0;
    let mut value: *mut args_value = ::core::ptr::null_mut::<args_value>();
    let mut count: u_int = args_count(args);
    key = key_string_lookup_string(args_string(args, 0 as u_int));
    if key == key_code_special::KEYC_NONE.0 as key_code
        || key == key_code_special::KEYC_UNKNOWN.0 as key_code
    {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"unknown key: ");
            message.c_str(args_string(args, 0 as u_int));
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_has(args, 'T' as u_char) != 0 {
        tablename = args_get(args, 'T' as u_char);
    } else if args_has(args, 'n' as u_char) != 0 {
        tablename = b"root\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        tablename = b"prefix\0".as_ptr() as *const ::core::ffi::c_char;
    }
    repeat = args_has(args, 'r' as u_char);
    if count == 1 as u_int {
        key_bindings_add(
            tablename,
            key,
            note,
            repeat,
            ::core::ptr::null_mut::<cmd_list>(),
        );
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    value = args_value(args, 1 as u_int);
    if count == 2 as u_int && (*value).r#type.0 == args_type::ARGS_COMMANDS.0 {
        key_bindings_add(
            tablename,
            key,
            note,
            repeat,
            (*value).c2rust_unnamed.cmdlist,
        );
        (*(*value).c2rust_unnamed.cmdlist).references += 1;
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if count == 2 as u_int {
        pr = cmd_parse_from_string(
            args_string(args, 1 as u_int),
            ::core::ptr::null_mut::<cmd_parse_input>(),
        );
    } else {
        pr = cmd_parse_from_arguments(
            args_values(args).offset(1 as ::core::ffi::c_int as isize),
            count.wrapping_sub(1 as u_int),
            ::core::ptr::null_mut::<cmd_parse_input>(),
        );
    }
    match (*pr).status {
        cmd_parse_status::CMD_PARSE_ERROR => {
            cmdq_error_fmt(item, |message| message.c_str((*pr).error));
            free((*pr).error as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        cmd_parse_status::CMD_PARSE_SUCCESS | _ => {}
    }
    key_bindings_add(tablename, key, note, repeat, (*pr).cmdlist);
    return cmd_retval::CMD_RETURN_NORMAL;
}
