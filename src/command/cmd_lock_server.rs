pub use crate::app::server_client::client;
use crate::app::server_fn::{server_lock, server_lock_client, server_lock_session};
use crate::command::cmd::cmd_get_entry;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_get_target, cmdq_get_target_client};
use crate::mux::resize::recalculate_sizes;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::{CMD_TARGET_CLIENT_USAGE, CMD_TARGET_SESSION_USAGE, CmdEntryFlags, legacy_exec};
pub static cmd_lock_server_entry: cmd_entry = cmd_entry {
    name: c"lock-server",
    alias: Some(c"lock"),
    args: args_parse {
        template: c"",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: legacy_exec!(cmd_lock_server_exec),
};
pub static cmd_lock_session_entry: cmd_entry = cmd_entry {
    name: c"lock-session",
    alias: Some(c"locks"),
    args: args_parse {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_SESSION_USAGE,
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: legacy_exec!(cmd_lock_server_exec),
};
pub static cmd_lock_client_entry: cmd_entry = cmd_entry {
    name: c"lock-client",
    alias: Some(c"lockc"),
    args: args_parse {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_CLIENT_USAGE,
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::CLIENT_T_FLAG),
    exec: legacy_exec!(cmd_lock_server_exec),
};
unsafe extern "C" fn cmd_lock_server_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    if cmd_get_entry(self_0) == &raw const cmd_lock_server_entry {
        server_lock();
    } else if cmd_get_entry(self_0) == &raw const cmd_lock_session_entry {
        server_lock_session((*target).s);
    } else {
        server_lock_client(tc);
    }
    recalculate_sizes();
    return cmd_retval::CMD_RETURN_NORMAL;
}
