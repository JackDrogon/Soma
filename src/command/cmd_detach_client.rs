use crate::app::server_actions::ServerActions;
use crate::app::server_client::{ClientFlags, server_client_exec};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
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
fn cmd_detach_client_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let core = ctx.core();
    let arguments = command.args();
    let target = ctx
        .target_client_key()
        .expect("detach target has a client");
    if ptr::eq(command.entry(), &cmd_suspend_client_entry) {
        ServerActions::new(core).suspend_client(target);
        return Ok(CmdFlow::Normal);
    }
    let read_only = core.with_registry(|registry| {
        registry
            .client(
                ctx.client_key()
                    .expect("detach command has a client"),
            )
            .expect("detach client is live")
            .flags
            .contains(ClientFlags::READ_ONLY)
    });
    if read_only
        && (arguments.flag_count(b's') != 0
            || arguments.flag_count(b'a') != 0
            || ctx.client_key() != Some(target))
    {
        ctx.error_fmt(|message| message.bytes(b"client is read-only"));
        return Err(CmdError);
    }
    let message_type = if arguments.flag_count(b'P') != 0 {
        MessageType::MSG_DETACHKILL
    } else {
        MessageType::MSG_DETACH
    };
    let detach = |client| {
        if let Some(shell_command) = arguments.get(b'E') {
            core.server_state()
                .with_process(|process| server_client_exec(core, client, process, shell_command));
        } else {
            ServerActions::new(core).detach_client(client, message_type);
        }
    };
    if arguments.flag_count(b's') != 0 {
        let Some(session) = ctx
            .source()
            .session_key()
        else {
            return Ok(CmdFlow::Normal);
        };
        let clients = core.with_registry(|registry| registry.client_keys());
        for client in clients {
            let matches = core.with_registry(|registry| {
                registry
                    .client(client)
                    .is_some_and(|client| client.session_key() == Some(session))
            });
            if matches {
                detach(client);
            }
        }
        return Ok(CmdFlow::Stop);
    }
    if arguments.flag_count(b'a') != 0 {
        let clients = core.with_registry(|registry| registry.client_keys());
        for client in clients {
            let attached = core.with_registry(|registry| {
                registry
                    .client(client)
                    .is_some_and(|client| {
                        client
                            .session_key()
                            .is_some()
                    })
            });
            if client != target && attached {
                detach(client);
            }
        }
        return Ok(CmdFlow::Normal);
    }
    detach(target);
    Ok(CmdFlow::Stop)
}
