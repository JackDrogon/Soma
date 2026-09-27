use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use std::ptr;

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::arguments::{
    ArgValue, args_count, args_get, args_has, args_string, args_value, args_values,
};
use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_parse::{cmd_parse_from_arguments, cmd_parse_from_string};
use crate::command::cmd_queue::cmdq_error_fmt;
use crate::config::key_bindings::key_bindings_add;
pub use crate::config::key_string::Key;
use crate::config::key_string::parse_key;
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
    exec: cmd_bind_key_exec,
};
unsafe fn cmd_bind_key_args_parse(
    _args: *mut Args,
    _idx: u32,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
}
unsafe fn cmd_bind_key_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let note = args_get(args, b'N');
    let count = args_count(args);
    let key_name = ::core::ffi::CStr::from_ptr(args_string(args, 0));
    let key = parse_key(key_name.to_bytes()).unwrap_or(Key::UNKNOWN);
    if key == Key::NONE || key == Key::UNKNOWN {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"unknown key: ");
            message.c_str(args_string(args, 0 as u32));
        });
        return Err(CmdError);
    }
    let tablename = if args_has(args, b'T') != 0 {
        args_get(args, b'T')
    } else if args_has(args, 'n' as u8) != 0 {
        c"root".as_ptr()
    } else {
        c"prefix".as_ptr()
    };
    let repeat = args_has(args, b'r') != 0;
    if count == 1 as u32 {
        key_bindings_add(tablename, key, note, repeat, ptr::null_mut());
        return Ok(CmdFlow::Normal);
    }
    if count == 2 as u32
        && let Some(ArgValue::Commands {
            list,
            ..
        }) = args_value(args, 1 as u32)
    {
        // The binding shares the block's list with this command.
        key_bindings_add(
            tablename,
            key,
            note,
            repeat,
            std::rc::Rc::into_raw(std::rc::Rc::clone(list)).cast_mut(),
        );
        return Ok(CmdFlow::Normal);
    }
    let parsed = if count == 2 {
        cmd_parse_from_string(args_string(args, 1 as u32), ptr::null_mut())
    } else {
        cmd_parse_from_arguments(&args_values(args)[1..], ptr::null_mut())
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
            return Err(CmdError);
        }
    };
    key_bindings_add(tablename, key, note, repeat, std::rc::Rc::into_raw(list).cast_mut());
    Ok(CmdFlow::Normal)
}
