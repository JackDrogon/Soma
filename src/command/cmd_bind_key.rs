use crate::command::arguments::Args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::arguments::{
    ArgValue, args_count, args_get, args_has, args_string, args_value, args_values, cmd_list,
};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdEntryFlags, legacy_exec};
use crate::command::cmd_parse::{cmd_parse_from_arguments, cmd_parse_from_string, cmd_parse_input};
use crate::command::cmd_queue::cmdq_error_fmt;
use crate::config::key_bindings::key_bindings_add;
pub use crate::config::key_string::Key;
use crate::config::key_string::parse_key;
pub use crate::platform::libc_bindings::{u_char, u_int};
pub static cmd_bind_key_entry: cmd_entry = cmd_entry {
    name: c"bind-key",
    alias: Some(c"bind"),
    args: args_parse {
        template: c"nrN:T:",
        lower: 1,
        upper: -1,
        cb: Some(cmd_bind_key_args_parse),
    },
    usage: c"[-nr] [-T key-table] [-N note] key [command [argument ...]]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: legacy_exec!(cmd_bind_key_exec),
};
unsafe fn cmd_bind_key_args_parse(
    _args: *mut Args,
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
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut key = Key::default();
    let mut tablename: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut note: *const ::core::ffi::c_char = args_get(args, 'N' as u_char);
    let mut repeat = false;
    let mut count: u_int = args_count(args);
    key =
        parse_key(::core::ffi::CStr::from_ptr(args_string(args, 0 as u_int)).to_bytes()).unwrap_or(Key::UNKNOWN);
    if key == Key::NONE || key == Key::UNKNOWN {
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
    repeat = args_has(args, 'r' as u_char) != 0;
    if count == 1 as u_int {
        key_bindings_add(tablename, key, note, repeat, ::core::ptr::null_mut::<cmd_list>());
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if count == 2 as u_int
        && let Some(ArgValue::Commands {
            list,
            ..
        }) = args_value(args, 1 as u_int)
    {
        // The binding shares the block's list with this command.
        key_bindings_add(
            tablename,
            key,
            note,
            repeat,
            std::rc::Rc::into_raw(std::rc::Rc::clone(list)).cast_mut(),
        );
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    let parsed = if count == 2 as u_int {
        cmd_parse_from_string(args_string(args, 1 as u_int), ::core::ptr::null_mut::<cmd_parse_input>())
    } else {
        cmd_parse_from_arguments(&args_values(args)[1..], ::core::ptr::null_mut::<cmd_parse_input>())
    };
    let list = match parsed {
        Ok(list) => list,
        Err(error) => {
            cmdq_error_fmt(item, |message| {
                message.bytes(
                    error
                        .message()
                        .to_bytes(),
                )
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };
    key_bindings_add(tablename, key, note, repeat, std::rc::Rc::into_raw(list).cast_mut());
    return cmd_retval::CMD_RETURN_NORMAL;
}
