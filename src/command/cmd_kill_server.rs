use crate::command::cmd::{CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::cmd::CmdEntryFlags;
pub use crate::platform::libc_bindings::SIGTERM;
use crate::platform::libc_bindings::{getpid, kill};
pub static cmd_kill_server_entry: cmd_entry = cmd_entry {
    name: c"kill-server",
    alias: None,
    args: args_parse {
        template: c"",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::empty(),
    exec: cmd_kill_server_exec,
};
pub static cmd_start_server_entry: cmd_entry = cmd_entry {
    name: c"start-server",
    alias: Some(c"start"),
    args: args_parse {
        template: c"",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::START_SERVER,
    exec: cmd_kill_server_exec,
};
unsafe fn cmd_kill_server_exec(
    command: &Command,
    _item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    if ptr::eq(command.entry(), &cmd_kill_server_entry) {
        kill(getpid(), SIGTERM);
    }
    Ok(CmdFlow::Normal)
}
