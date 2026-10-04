use crate::app::server_actions::ServerActions;
use crate::app::server_client::{ClientFlags, ClientView};
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::error::{ClientError, Error};
pub use crate::process::proc::MessageType;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::{CMD_TARGET_CLIENT_USAGE, CmdEntryFlags};

pub static CMD_DETACH_CLIENT_ENTRY: CommandEntry = CommandEntry {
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
pub static CMD_SUSPEND_CLIENT_ENTRY: CommandEntry = CommandEntry {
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
    if ptr::eq(command.entry(), &CMD_SUSPEND_CLIENT_ENTRY) {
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
            .flags()
            .contains(ClientFlags::READ_ONLY)
    });
    if read_only
        && (arguments.flag_count(b's') != 0
            || arguments.flag_count(b'a') != 0
            || ctx.client_key() != Some(target))
    {
        let error = Error::from(ClientError::ConnectionReadOnly);
        ctx.report(&error);
        return Err(error);
    }
    let message_type = if arguments.flag_count(b'P') != 0 {
        MessageType::MSG_DETACHKILL
    } else {
        MessageType::MSG_DETACH
    };
    let detach = |client| {
        if let Some(shell_command) = arguments.get(b'E') {
            ClientView::new(core, client).exec(shell_command);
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
