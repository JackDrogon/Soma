pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;

use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_queue::cmdq_error_fmt;
use crate::config::key_bindings::{KeyTable, key_bindings_remove, key_bindings_remove_table};
pub use crate::config::key_string::Key;
use crate::platform::bytes::build_c_string_or_fatal;
pub static cmd_unbind_key_entry: cmd_entry = cmd_entry {
    name: c"unbind-key",
    alias: Some(c"unbind"),
    args: args_parse {
        template: c"anqT:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-anq] [-T key-table] key",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_unbind_key_exec,
};
unsafe fn cmd_unbind_key_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let key_name = arguments.string(0);
    let quiet = arguments.flag_count(b'q') != 0;
    if arguments.flag_count(b'a') != 0 {
        if key_name.is_some() {
            if !quiet {
                cmdq_error_fmt(item, |message| message.bytes(b"key given with -a"));
            }
            return Err(CmdError);
        }
        let table_name: &[u8] = match arguments.get(b'T') {
            Some(table_name) => table_name.as_ref(),
            None if arguments.flag_count(b'n') != 0 => b"root",
            None => b"prefix",
        };
        if KeyTable::lookup(table_name, false).is_null() {
            if !quiet {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"table ");
                    message.bytes(table_name);
                    message.bytes(b" doesn't exist");
                });
            }
            return Err(CmdError);
        }
        key_bindings_remove_table(build_c_string_or_fatal(|value| value.bytes(table_name)).as_ptr());
        return Ok(CmdFlow::Normal);
    }
    let Some(key_name) = key_name else {
        if !quiet {
            cmdq_error_fmt(item, |message| message.bytes(b"missing key"));
        }
        return Err(CmdError);
    };
    let key = Key::from_name(key_name).unwrap_or(Key::UNKNOWN);
    if key == Key::NONE || key == Key::UNKNOWN {
        if !quiet {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"unknown key: ");
                message.bytes(key_name);
            });
        }
        return Err(CmdError);
    }
    let table_name: &[u8] = if let Some(table_name) = arguments.get(b'T') {
        if KeyTable::lookup(table_name, false).is_null() {
            if !quiet {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"table ");
                    message.bytes(table_name);
                    message.bytes(b" doesn't exist");
                });
            }
            return Err(CmdError);
        }
        table_name.as_ref()
    } else if arguments.flag_count(b'n') != 0 {
        b"root"
    } else {
        b"prefix"
    };
    key_bindings_remove(build_c_string_or_fatal(|value| value.bytes(table_name)).as_ptr(), key);
    Ok(CmdFlow::Normal)
}
