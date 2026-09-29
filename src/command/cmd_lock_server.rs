pub use crate::app::server_client::Client;
use crate::app::server_fn::{server_lock, server_lock_client, server_lock_session};
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::mux::resize::recalculate_sizes;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::{CMD_TARGET_CLIENT_USAGE, CMD_TARGET_SESSION_USAGE, CmdEntryFlags};
pub static cmd_lock_server_entry: CommandEntry = CommandEntry {
    name: c"lock-server",
    alias: Some(c"lock"),
    args: ArgumentParseSpec {
        template: c"",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_lock_server_exec,
};
pub static cmd_lock_session_entry: CommandEntry = CommandEntry {
    name: c"lock-session",
    alias: Some(c"locks"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_SESSION_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_lock_server_exec,
};
pub static cmd_lock_client_entry: CommandEntry = CommandEntry {
    name: c"lock-client",
    alias: Some(c"lockc"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_CLIENT_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::CLIENT_T_FLAG),
    exec: cmd_lock_server_exec,
};
unsafe fn cmd_lock_server_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let target = ctx.target();
    let mut tc: *mut Client = ctx.target_client();
    if ptr::eq(command.entry(), &cmd_lock_server_entry) {
        server_lock();
    } else if ptr::eq(command.entry(), &cmd_lock_session_entry) {
        server_lock_session(target.session());
    } else {
        server_lock_client(tc);
    }
    recalculate_sizes();
    Ok(CmdFlow::Normal)
}
