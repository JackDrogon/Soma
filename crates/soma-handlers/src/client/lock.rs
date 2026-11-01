use std::ptr;

use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::queue::queues::CommandQueues;
use soma_kernel::queue_item::QueueFlow;
use soma_language::catalogue::client::{CMD_LOCK_SERVER_ENTRY, CMD_LOCK_SESSION_ENTRY};
use soma_language::command::Command;
use soma_server::server_actions::ServerActions;
use soma_server::window_resizes::WindowResizes;

pub(crate) const CMD_LOCK_SERVER_EXEC: CmdExec = cmd_lock_server_exec;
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
