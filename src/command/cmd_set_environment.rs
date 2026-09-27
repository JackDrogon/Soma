use crate::app::tmux::global_environ;
use crate::command::arguments::{Args, args_count, args_get, args_has, args_string};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::environment::{self as environment, Environment};
use crate::format::format_single_from_target;
use crate::platform::libc_bindings::{free, strchr};
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
pub static cmd_set_environment_entry: cmd_entry = cmd_entry {
    name: c"set-environment",
    alias: Some(c"setenv"),
    args: args_parse {
        template: c"Fhgrt:u",
        lower: 1,
        upper: 2,
        cb: None,
    },
    usage: c"[-Fhgru] [-t target-session] variable [value]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_set_environment_exec,
};
unsafe fn cmd_set_environment_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut env: *mut Environment = ptr::null_mut();
    let mut name: *const ::core::ffi::c_char = args_string(args, 0 as u32);
    let mut value: *const ::core::ffi::c_char = ptr::null();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut retval: CmdResult = Ok(CmdFlow::Normal);
    if *name as i32 == '\0' as i32 {
        cmdq_error_fmt(item, |message| message.bytes(b"empty variable name"));
        return Err(CmdError);
    }
    if !(strchr(name, '=' as i32) as *const ::core::ffi::c_char).is_null() {
        cmdq_error_fmt(item, |message| message.bytes(b"variable name contains ="));
        return Err(CmdError);
    }
    if args_count(args) < 2 as u32 {
        value = ptr::null();
    } else {
        value = args_string(args, 1 as u32);
    }
    if !value.is_null() && args_has(args, b'F') != 0 {
        expanded = format_single_from_target(io.core_handle(), item, value);
        value = expanded;
    }
    '_out: {
        if args_has(args, 'g' as u8) != 0 {
            env = global_environ;
        } else if target
            .session()
            .is_null()
        {
            let tflag = args_get(args, b't');
            if !tflag.is_null() {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"no such session: ");
                    message.c_str(tflag);
                });
            } else {
                cmdq_error_fmt(item, |message| message.bytes(b"no current session"));
            }
            retval = Err(CmdError);
            break '_out;
        } else {
            env = (*target.session())
                .environ
                .as_mut();
        }
        if args_has(args, 'u' as u8) != 0 {
            if !value.is_null() {
                cmdq_error_fmt(item, |message| message.bytes(b"can't specify a value with -u"));
                retval = Err(CmdError);
            } else {
                environment::remove(env, name);
            }
        } else if args_has(args, 'r' as u8) != 0 {
            if !value.is_null() {
                cmdq_error_fmt(item, |message| message.bytes(b"can't specify a value with -r"));
                retval = Err(CmdError);
            } else {
                environment::clear_value(env, name);
            }
        } else if value.is_null() {
            cmdq_error_fmt(item, |message| message.bytes(b"no value specified"));
            retval = Err(CmdError);
        } else if args_has(args, 'h' as u8) != 0 {
            environment::set_value(env, name, value, true);
        } else {
            environment::set_value(env, name, value, false);
        }
    }
    free(expanded as *mut ::core::ffi::c_void);
    return retval;
}
