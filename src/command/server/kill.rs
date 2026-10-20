use crate::command::queue::CmdCtx;
use crate::command::table::{CmdExec, CmdResult};
use crate::kernel::queue_item::QueueFlow;
use crate::language::Command;
use crate::language::catalogue::server::CMD_KILL_SERVER_ENTRY;
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use std::ptr;

pub(in crate::command) const CMD_KILL_SERVER_EXEC: CmdExec = cmd_kill_server_exec;
/// Executes `kill-server` and `start-server`, port of `cmd_kill_server_exec()` in `cmd-kill-server.c`.
/// With no flags/targets, kill-server signals this process with SIGTERM; start-server is a no-op once
/// dispatch reaches the running server. The signal-send result does not change command flow.
fn cmd_kill_server_exec(command: &Command, _ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    if ptr::eq(command.entry(), &CMD_KILL_SERVER_ENTRY) {
        let _ = kill(Pid::this(), Signal::SIGTERM);
    }
    Ok(QueueFlow::Normal)
}
