use crate::command::cmd::{CmdFlow, CmdResult, Command};
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd::CmdEntryFlags;
pub use crate::platform::libc_bindings::SIGTERM;
use crate::platform::libc_bindings::{getpid, kill};
pub static cmd_kill_server_entry: CommandEntry = CommandEntry {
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
pub static cmd_start_server_entry: CommandEntry = CommandEntry {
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
unsafe fn cmd_kill_server_exec(
    command: &Command,
    _ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    if ptr::eq(command.entry(), &cmd_kill_server_entry) {
        kill(getpid(), SIGTERM);
    }
    Ok(CmdFlow::Normal)
}
