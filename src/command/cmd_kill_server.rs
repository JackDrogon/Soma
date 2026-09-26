pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;
use crate::command::cmd::cmd_get_entry;

use crate::command::cmd::{CmdEntryFlags, legacy_exec};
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
    exec: legacy_exec!(cmd_kill_server_exec),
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
    exec: legacy_exec!(cmd_kill_server_exec),
};
unsafe extern "C" fn cmd_kill_server_exec(
    mut self_0: *mut cmd,
    _item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    if cmd_get_entry(self_0) == &raw const cmd_kill_server_entry {
        kill(getpid(), SIGTERM);
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
