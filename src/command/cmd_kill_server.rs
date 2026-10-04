use crate::command::cmd::{CmdFlow, CmdResult, Command};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd::CmdEntryFlags;
pub static CMD_KILL_SERVER_ENTRY: CommandEntry = CommandEntry {
    name: c"kill-server",
    alias: None,
    args: ArgumentParseSpec {
        template: c"",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::empty(),
    exec: cmd_kill_server_exec,
};
pub static CMD_START_SERVER_ENTRY: CommandEntry = CommandEntry {
    name: c"start-server",
    alias: Some(c"start"),
    args: ArgumentParseSpec {
        template: c"",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::START_SERVER,
    exec: cmd_kill_server_exec,
};
fn cmd_kill_server_exec(command: &Command, _ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    if ptr::eq(command.entry(), &CMD_KILL_SERVER_ENTRY) {
        let _ = kill(Pid::this(), Signal::SIGTERM);
    }
    Ok(CmdFlow::Normal)
}
