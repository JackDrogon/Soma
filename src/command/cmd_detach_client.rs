use crate::app::server::server_clients;
pub use crate::app::server_client::Client;
use crate::app::server_client::{server_client_detach, server_client_exec, server_client_suspend};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_get_args};
pub use crate::mux::session::Session;
pub use crate::process::proc::MessageType;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::{CMD_TARGET_CLIENT_USAGE, CmdEntryFlags};

pub static cmd_detach_client_entry: CommandEntry = CommandEntry {
    name: c"detach-client",
    alias: Some(c"detach"),
    args: ArgumentParseSpec {
        template: c"aE:s:t:P",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-aP] [-E shell-command] [-s target-session] [-t target-client]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Session,
        flags: FindFlags::CAN_FAIL,
    },
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::READ_ONLY.union(CmdEntryFlags::CLIENT_T_FLAG),
    exec: cmd_detach_client_exec,
};
pub static cmd_suspend_client_entry: CommandEntry = CommandEntry {
    name: c"suspend-client",
    alias: Some(c"suspendc"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_CLIENT_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::CLIENT_T_FLAG,
    exec: cmd_detach_client_exec,
};
unsafe fn cmd_detach_client_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let source = ctx.source();
    let mut c: *mut Client = ctx.client();
    let mut tc: *mut Client = ctx.target_client();
    let mut s: *mut Session = ptr::null_mut();
    let mut msgtype_0: MessageType = MessageType(0);
    let shell_command = arguments.get(b'E');
    if ptr::eq(command.entry(), &cmd_suspend_client_entry) {
        server_client_suspend(tc);
        return Ok(CmdFlow::Normal);
    }
    if (*c)
        .flags
        .intersects(crate::app::server_client::ClientFlags::READ_ONLY)
    {
        if arguments.flag_count(b's') != 0 || arguments.flag_count(b'a') != 0 || c != tc {
            ctx.error_fmt(|message| message.bytes(b"client is read-only"));
            return Err(CmdError);
        }
    }
    if arguments.flag_count(b'P') != 0 {
        msgtype_0 = MessageType::MSG_DETACHKILL;
    } else {
        msgtype_0 = MessageType::MSG_DETACH;
    }
    let detach = |client| {
        if let Some(shell_command) = shell_command {
            server_client_exec(client, shell_command);
        } else {
            server_client_detach(client, msgtype_0);
        }
    };
    if arguments.flag_count(b's') != 0 {
        s = source.session();
        if s.is_null() {
            return Ok(CmdFlow::Normal);
        }
        for r#loop in server_clients!(snapshot) {
            if (*r#loop).session() == s {
                detach(r#loop);
            }
        }
        return Ok(CmdFlow::Stop);
    }
    if arguments.flag_count(b'a') != 0 {
        for r#loop in server_clients!(snapshot) {
            if !(*r#loop)
                .session()
                .is_null()
                && r#loop != tc
            {
                detach(r#loop);
            }
        }
        return Ok(CmdFlow::Normal);
    }
    detach(tc);
    Ok(CmdFlow::Stop)
}
