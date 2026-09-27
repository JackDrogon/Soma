use crate::app::tmux::global_environ;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::environment::Environment;
use crate::format::format_single_from_target_bytes;
use bstr::ByteSlice;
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
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut env: *mut Environment = ptr::null_mut();
    let name = arguments
        .string(0)
        .expect("set-environment requires a variable name");
    let mut retval: CmdResult = Ok(CmdFlow::Normal);
    if name.is_empty() {
        cmdq_error_fmt(item, |message| message.bytes(b"empty variable name"));
        return Err(CmdError);
    }
    if name.contains(&b'=') {
        cmdq_error_fmt(item, |message| message.bytes(b"variable name contains ="));
        return Err(CmdError);
    }
    let mut value = arguments.string(1);
    let expanded = if arguments.flag_count(b'F') != 0 {
        match value {
            Some(value) => Some(format_single_from_target_bytes(io.core_handle(), item, value)),
            None => None,
        }
    } else {
        None
    };
    if let Some(expanded) = expanded.as_ref() {
        value = Some(expanded.as_bstr());
    }
    '_out: {
        if arguments.flag_count(b'g') != 0 {
            env = global_environ;
        } else if target
            .session()
            .is_null()
        {
            if let Some(target_name) = arguments.get(b't') {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"no such session: ");
                    message.bytes(target_name);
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
        let environment = &mut *env;
        if arguments.flag_count(b'u') != 0 {
            if value.is_some() {
                cmdq_error_fmt(item, |message| message.bytes(b"can't specify a value with -u"));
                retval = Err(CmdError);
            } else {
                environment.unset_bytes(name);
            }
        } else if arguments.flag_count(b'r') != 0 {
            if value.is_some() {
                cmdq_error_fmt(item, |message| message.bytes(b"can't specify a value with -r"));
                retval = Err(CmdError);
            } else {
                environment.clear_bytes(name);
            }
        } else if value.is_none() {
            cmdq_error_fmt(item, |message| message.bytes(b"no value specified"));
            retval = Err(CmdError);
        } else {
            environment.set_bytes(name, value.expect("the value was checked"), arguments.flag_count(b'h') != 0);
        }
    }
    return retval;
}
