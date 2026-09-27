use crate::app::tmux::global_environ;
use crate::command::arguments::{Args, args_get, args_has, args_string};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target, cmdq_print_fmt};
use crate::environment::{self as environment, Environment, EnvironmentEntryView, EnvironmentValue};
use std::ffi::CStr;
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
pub static cmd_show_environment_entry: cmd_entry = cmd_entry {
    name: c"show-environment",
    alias: Some(c"showenv"),
    args: args_parse {
        template: c"hgst:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-hgs] [-t target-session] [variable]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_show_environment_exec,
};
fn cmd_show_environment_escape(value: &CStr) -> Vec<u8> {
    let mut escaped = Vec::with_capacity(
        value
            .to_bytes()
            .len()
            * 2,
    );
    for &byte in value.to_bytes() {
        if matches!(byte, b'$' | b'`' | b'"' | b'\\') {
            escaped.push(b'\\');
        }
        escaped.push(byte);
    }
    escaped
}
unsafe fn cmd_show_environment_print(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    envent: EnvironmentEntryView,
) {
    let mut args: *mut Args = cmd_get_args(self_0);
    if (args_has(args, 'h' as u8) != 0) != envent.is_hidden() {
        return;
    }
    match (args_has(args, 's' as u8) != 0, envent.value()) {
        (false, EnvironmentValue::Value(value)) => {
            cmdq_print_fmt(item, |message| {
                message.bytes(
                    envent
                        .name()
                        .to_bytes(),
                );
                message.bytes(b"=");
                message.bytes(value.to_bytes());
            });
        }
        (false, EnvironmentValue::Cleared) => {
            cmdq_print_fmt(item, |message| {
                message.bytes(b"-");
                message.bytes(
                    envent
                        .name()
                        .to_bytes(),
                );
            });
        }
        (true, EnvironmentValue::Value(value)) => {
            let escaped = cmd_show_environment_escape(value);
            cmdq_print_fmt(item, |message| {
                message.bytes(
                    envent
                        .name()
                        .to_bytes(),
                );
                message.bytes(b"=\"");
                message.bytes(&escaped);
                message.bytes(b"\"; export ");
                message.bytes(
                    envent
                        .name()
                        .to_bytes(),
                );
                message.bytes(b";");
            });
        }
        (true, EnvironmentValue::Cleared) => {
            cmdq_print_fmt(item, |message| {
                message.bytes(b"unset ");
                message.bytes(
                    envent
                        .name()
                        .to_bytes(),
                );
                message.bytes(b";");
            });
        }
    }
}
unsafe fn cmd_show_environment_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let self_0 = (command as *const Command).cast_mut();
    let args: *mut Args = cmd_get_args(self_0);
    let target = cmdq_get_target(item);
    let mut env: *mut Environment = ptr::null_mut();
    let mut tflag: *const ::core::ffi::c_char = ptr::null();
    let mut name: *const ::core::ffi::c_char = args_string(args, 0 as u32);
    tflag = args_get(args, b't');
    if !tflag.is_null() {
        if target
            .session()
            .is_null()
        {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"no such session: ");
                message.c_str(tflag);
            });
            return Err(CmdError);
        }
    }
    if args_has(args, 'g' as u8) != 0 {
        env = global_environ;
    } else {
        if target
            .session()
            .is_null()
        {
            tflag = args_get(args, b't');
            if !tflag.is_null() {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"no such session: ");
                    message.c_str(tflag);
                });
            } else {
                cmdq_error_fmt(item, |message| message.bytes(b"no current session"));
            }
            return Err(CmdError);
        }
        env = (*target.session())
            .environ
            .as_mut();
    }
    if !name.is_null() {
        let Some(envent) = environment::find_entry(env, name) else {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"unknown variable: ");
                message.c_str(name);
            });
            return Err(CmdError);
        };
        cmd_show_environment_print(self_0, item, envent);
        return Ok(CmdFlow::Normal);
    }
    for envent in environment::entries(env) {
        cmd_show_environment_print(self_0, item, envent);
    }
    Ok(CmdFlow::Normal)
}
