use crate::app::server::clients as server_clients;
pub use crate::app::server_client::client;
use crate::app::server_client::{server_client_detach, server_client_exec, server_client_suspend};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_get_args};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_get_source, cmdq_get_target_client};
pub use crate::mux::session::session;
pub use crate::process::proc::msgtype;
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::{CMD_TARGET_CLIENT_USAGE, CmdEntryFlags};
use crate::platform::bytes::build_c_string_or_fatal;
pub const CLIENT_READONLY: i32 = 0x800 as i32;
pub static cmd_detach_client_entry: cmd_entry = cmd_entry {
    name: c"detach-client",
    alias: Some(c"detach"),
    args: args_parse {
        template: c"aE:s:t:P",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-aP] [-E shell-command] [-s target-session] [-t target-client]",
    source: cmd_entry_flag {
        flag: Some(b's'),
        r#type: TargetKind::Session,
        flags: FindFlags::CAN_FAIL,
    },
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::READ_ONLY.union(CmdEntryFlags::CLIENT_T_FLAG),
    exec: cmd_detach_client_exec,
};
pub static cmd_suspend_client_entry: cmd_entry = cmd_entry {
    name: c"suspend-client",
    alias: Some(c"suspendc"),
    args: args_parse {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_CLIENT_USAGE,
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::CLIENT_T_FLAG,
    exec: cmd_detach_client_exec,
};
unsafe fn cmd_detach_client_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let source = cmdq_get_source(item);
    let mut c: *mut client = cmdq_get_client(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut r#loop: *mut client = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    let mut msgtype_0: msgtype = msgtype(0);
    let shell_command = arguments.get(b'E');
    if ptr::eq(command.entry(), &cmd_suspend_client_entry) {
        server_client_suspend(tc);
        return Ok(CmdFlow::Normal);
    }
    if (*c).flags & CLIENT_READONLY as u64 != 0 {
        if arguments.flag_count(b's') != 0 || arguments.flag_count(b'a') != 0 || c != tc {
            cmdq_error_fmt(item, |message| message.bytes(b"client is read-only"));
            return Err(CmdError);
        }
    }
    if arguments.flag_count(b'P') != 0 {
        msgtype_0 = msgtype::MSG_DETACHKILL;
    } else {
        msgtype_0 = msgtype::MSG_DETACH;
    }
    let detach = |client| {
        if let Some(shell_command) = shell_command {
            server_client_exec(client, build_c_string_or_fatal(|output| output.bytes(shell_command)).as_ptr());
        } else {
            server_client_detach(client, msgtype_0);
        }
    };
    if arguments.flag_count(b's') != 0 {
        s = source.session();
        if s.is_null() {
            return Ok(CmdFlow::Normal);
        }
        r#loop = server_clients.tqh_first;
        while !r#loop.is_null() {
            if (*r#loop).session == s {
                detach(r#loop);
            }
            r#loop = (*r#loop)
                .entry
                .tqe_next;
        }
        return Ok(CmdFlow::Stop);
    }
    if arguments.flag_count(b'a') != 0 {
        r#loop = server_clients.tqh_first;
        while !r#loop.is_null() {
            if !(*r#loop)
                .session
                .is_null()
                && r#loop != tc
            {
                detach(r#loop);
            }
            r#loop = (*r#loop)
                .entry
                .tqe_next;
        }
        return Ok(CmdFlow::Normal);
    }
    detach(tc);
    Ok(CmdFlow::Stop)
}
