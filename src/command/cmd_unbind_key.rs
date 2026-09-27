use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::arguments::{args_get, args_has, args_string};
use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_queue::cmdq_error_fmt;
use crate::config::key_bindings::{key_bindings_get_table, key_bindings_remove, key_bindings_remove_table};
pub use crate::config::key_string::Key;
use crate::config::key_string::parse_key;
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
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let mut tablename: *const ::core::ffi::c_char = ptr::null();
    let mut keystr: *const ::core::ffi::c_char = args_string(args, 0 as u32);
    let quiet = args_has(args, b'q') != 0;
    if args_has(args, b'a') != 0 {
        if !keystr.is_null() {
            if !quiet {
                cmdq_error_fmt(item, |message| message.bytes(b"key given with -a"));
            }
            return Err(CmdError);
        }
        tablename = args_get(args, 'T' as u8);
        if tablename.is_null() {
            if args_has(args, 'n' as u8) != 0 {
                tablename = b"root\0".as_ptr() as *const ::core::ffi::c_char;
            } else {
                tablename = b"prefix\0".as_ptr() as *const ::core::ffi::c_char;
            }
        }
        if key_bindings_get_table(tablename, false).is_null() {
            if !quiet {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"table ");
                    message.c_str(tablename);
                    message.bytes(b" doesn't exist");
                });
            }
            return Err(CmdError);
        }
        key_bindings_remove_table(tablename);
        return Ok(CmdFlow::Normal);
    }
    if keystr.is_null() {
        if !quiet {
            cmdq_error_fmt(item, |message| message.bytes(b"missing key"));
        }
        return Err(CmdError);
    }
    let key = parse_key(::core::ffi::CStr::from_ptr(keystr).to_bytes()).unwrap_or(Key::UNKNOWN);
    if key == Key::NONE || key == Key::UNKNOWN {
        if !quiet {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"unknown key: ");
                message.c_str(keystr);
            });
        }
        return Err(CmdError);
    }
    if args_has(args, 'T' as u8) != 0 {
        tablename = args_get(args, 'T' as u8);
        if key_bindings_get_table(tablename, false).is_null() {
            if !quiet {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"table ");
                    message.c_str(tablename);
                    message.bytes(b" doesn't exist");
                });
            }
            return Err(CmdError);
        }
    } else if args_has(args, 'n' as u8) != 0 {
        tablename = b"root\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        tablename = b"prefix\0".as_ptr() as *const ::core::ffi::c_char;
    }
    key_bindings_remove(tablename, key);
    Ok(CmdFlow::Normal)
}
