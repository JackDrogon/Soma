use crate::command::queue::CmdCtx;
use crate::command::queue::queues::CommandQueues;
use crate::command::table::{CmdExec, CmdResult};
use crate::kernel::queue_item::QueueFlow;
use crate::language::Command;
use crate::language::catalogue::client::{CMD_LOCK_SERVER_ENTRY, CMD_LOCK_SESSION_ENTRY};
use crate::server::ServerActions;
use crate::server::window_resizes::WindowResizes;
use std::ptr;

pub(in crate::command) const CMD_LOCK_SERVER_EXEC: CmdExec = cmd_lock_server_exec;
/// Executes `lock-server`, `lock-session`, and `lock-client`, port of `cmd_lock_server_exec()` in
/// `cmd-lock-server.c`. Locks all clients or the resolved `-t` session/client, then recalculates sizes.
fn cmd_lock_server_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let command_pack = ctx.command_borrow();
    let target = ctx.target();
    if ptr::eq(command.entry(), &CMD_LOCK_SERVER_ENTRY) {
        ServerActions::new(command_pack.server()).lock();
    } else if ptr::eq(command.entry(), &CMD_LOCK_SESSION_ENTRY) {
        ServerActions::new(command_pack.server()).lock_session(
            target
                .session_key()
                .expect("lock session key"),
        );
    } else {
        let queue_item = CommandQueues::new(command_pack).item(ctx.item_id());
        let (client, _) = queue_item.target_keys();
        ServerActions::new(command_pack.server()).lock_client(client.expect("lock client key"));
    }
    WindowResizes::new(command_pack.server()).recalculate_all(false);
    Ok(QueueFlow::Normal)
}
