use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use std::ptr;

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::arguments::ArgValue;
use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_parse::{cmd_parse_from_arguments, cmd_parse_from_string};
use crate::command::cmd_queue::cmdq_error_fmt;
use crate::config::key_bindings::key_bindings_add;
pub use crate::config::key_string::Key;
use crate::platform::bytes::build_c_string_or_fatal;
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
fn cmd_bind_key_args_parse(
    _args: *mut Args,
    _idx: u32,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING
}
unsafe fn cmd_bind_key_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let note = arguments.get(b'N');
    let count = arguments.count();
    let key_name = arguments
        .string(0)
        .expect("bind-key requires a key");
    let key = Key::from_name(key_name).unwrap_or(Key::UNKNOWN);
    if key == Key::NONE || key == Key::UNKNOWN {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"unknown key: ");
            message.bytes(key_name);
        });
        return Err(CmdError);
    }
    let table_name: &[u8] = if let Some(table_name) = arguments.get(b'T') {
        table_name.as_ref()
    } else if arguments.flag_count(b'n') != 0 {
        b"root"
    } else {
        b"prefix"
    };
    let repeat = arguments.flag_count(b'r') != 0;
    let command_list = if count == 1 {
        ptr::null_mut()
    } else if count == 2
        && let Some(ArgValue::Commands {
            list,
            ..
        }) = arguments.value(1)
    {
        // The binding shares the block's list with this command.
        std::rc::Rc::into_raw(std::rc::Rc::clone(list)).cast_mut()
    } else {
        let parsed = if count == 2 {
            let command = arguments
                .string(1)
                .expect("second argument exists");
            cmd_parse_from_string(
                build_c_string_or_fatal(|value| value.bytes(command)).as_ptr(),
                ptr::null_mut(),
            )
        } else {
            cmd_parse_from_arguments(&arguments.values()[1..], ptr::null_mut())
        };
        match parsed {
            Ok(list) => std::rc::Rc::into_raw(list).cast_mut(),
            Err(error) => {
                let error_message = error.message();
                cmdq_error_fmt(item, |message| message.bytes(error_message.to_bytes()));
                return Err(CmdError);
            }
        }
    };
    let table_name = build_c_string_or_fatal(|value| value.bytes(table_name));
    let note = note.map(|note| build_c_string_or_fatal(|value| value.bytes(note)));
    let note = note
        .as_ref()
        .map_or(ptr::null(), |note| note.as_ptr());
    key_bindings_add(table_name.as_ptr(), key, note, repeat, command_list);
    Ok(CmdFlow::Normal)
}
