use crate::app::tmux::global_environ;
use crate::command::arguments::Args;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target, cmdq_print_fmt};
use crate::environment::{Environment, EnvironmentEntryView};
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
fn cmd_show_environment_escape(value: &[u8]) -> Vec<u8> {
    let mut escaped = Vec::with_capacity(value.len() * 2);
    for &byte in value {
        if matches!(byte, b'$' | b'`' | b'"' | b'\\') {
            escaped.push(b'\\');
        }
        escaped.push(byte);
    }
    escaped
}
unsafe fn cmd_show_environment_print(arguments: &Args, item: *mut cmdq_item, entry: EnvironmentEntryView) {
    if (arguments.flag_count(b'h') != 0) != entry.is_hidden() {
        return;
    }
    match (arguments.flag_count(b's') != 0, entry.value_bytes()) {
        (false, Some(value)) => {
            cmdq_print_fmt(item, |message| {
                message.bytes(entry.name_bytes());
                message.bytes(b"=");
                message.bytes(&value);
            });
        }
        (false, None) => {
            cmdq_print_fmt(item, |message| {
                message.bytes(b"-");
                message.bytes(entry.name_bytes());
            });
        }
        (true, Some(value)) => {
            let escaped = cmd_show_environment_escape(&value);
            cmdq_print_fmt(item, |message| {
                message.bytes(entry.name_bytes());
                message.bytes(b"=\"");
                message.bytes(&escaped);
                message.bytes(b"\"; export ");
                message.bytes(entry.name_bytes());
                message.bytes(b";");
            });
        }
        (true, None) => {
            cmdq_print_fmt(item, |message| {
                message.bytes(b"unset ");
                message.bytes(entry.name_bytes());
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
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut env: *mut Environment = ptr::null_mut();
    let target_flag = arguments.get(b't');
    let name = arguments.string(0);
    if let Some(target_flag) = target_flag {
        if target
            .session()
            .is_null()
        {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"no such session: ");
                message.bytes(target_flag);
            });
            return Err(CmdError);
        }
    }
    if arguments.flag_count(b'g') != 0 {
        env = global_environ;
    } else {
        if target
            .session()
            .is_null()
        {
            if let Some(target_flag) = target_flag {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"no such session: ");
                    message.bytes(target_flag);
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
    // SAFETY: the selected environment remains live throughout synchronous printing.
    let environment = &*env;
    if let Some(name) = name {
        let Some(entry) = environment.find_bytes(name) else {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"unknown variable: ");
                message.bytes(name);
            });
            return Err(CmdError);
        };
        cmd_show_environment_print(arguments, item, entry);
        return Ok(CmdFlow::Normal);
    }
    for entry in environment.entries_bytes() {
        cmd_show_environment_print(arguments, item, entry);
    }
    Ok(CmdFlow::Normal)
}
