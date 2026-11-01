use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_format::expander::format_single_from_target;
use soma_kernel::error::{Error, MuxError};
use soma_kernel::name::check_name;
use soma_kernel::queue_item::QueueFlow;
use soma_language::command::Command;
use soma_server::server_actions::ServerActions;
use soma_server::window_name;

pub(crate) const CMD_RENAME_WINDOW_EXEC: CmdExec = cmd_rename_window_exec;
/// Executes `rename-window`, port of `cmd_rename_window_exec()` in `cmd-rename-window.c`.
/// Expands/validates the name for `-t`, applies it, disables automatic rename, and refreshes borders/status.
/// Invalid names are reported without renaming the window.
fn cmd_rename_window_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let target = ctx.target();
    let window_key = target
        .window_key()
        .expect("rename window key");
    let name = format_single_from_target(
        command_pack.formats(),
        ctx.item_id(),
        arguments
            .string(0)
            .expect("rename-window requires a name"),
    );
    if !check_name(&name) {
        let error = Error::from(MuxError::WindowNameInvalid {
            name,
        });
        ctx.report(&error);
        return Err(error);
    }
    window_name::set_window_name(command_pack.server(), window_key, &name, false);
    command_pack
        .mux()
        .with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("renamed window is registered");
            window
                .options_mut()
                .set_number(b"automatic-rename", 0);
        });
    ServerActions::new(command_pack.server()).redraw_window_borders(window_key);
    ServerActions::new(command_pack.server()).status_window(window_key);
    Ok(QueueFlow::Normal)
}
