use std::ptr;

use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_id::queue_item::QueueFlow;
use soma_language::catalogue::server::CMD_KILL_SERVER_ENTRY;
use soma_language::command::Command;
use soma_proc::self_signals;

pub(crate) const CMD_KILL_SERVER_EXEC: CmdExec = cmd_kill_server_exec;
/// Executes `kill-server` and `start-server`, port of `cmd_kill_server_exec()` in `cmd-kill-server.c`.
/// With no flags/targets, kill-server signals this process with SIGTERM; start-server is a no-op once
/// dispatch reaches the running server. The signal-send result does not change command flow.
fn cmd_kill_server_exec(command: &Command, _ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    if ptr::eq(command.entry(), &CMD_KILL_SERVER_ENTRY) {
        let _ = self_signals::terminate_self();
    }
    Ok(QueueFlow::Normal)
}
