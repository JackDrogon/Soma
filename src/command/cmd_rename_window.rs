use crate::app::server_actions::ServerActions;
use crate::app::tmux::check_name;
use crate::format::format_single_from_target;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::mux::window::window_set_name;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static cmd_rename_window_entry: CommandEntry = CommandEntry {
    name: c"rename-window",
    alias: Some(c"renamew"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-t target-window] new-name",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_rename_window_exec,
};
fn cmd_rename_window_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let window_key = target
        .window_key()
        .expect("rename window key");
    let name = format_single_from_target(
        ctx.core(),
        ctx.item_id(),
        arguments
            .string(0)
            .expect("rename-window requires a name"),
    );
    if !check_name(&name) {
        ctx.error_fmt(|message| {
            message.bytes(b"invalid window name: ");
            message.bytes(&name);
        });
        return Err(CmdError);
    }
    window_set_name(ctx.core(), window_key, &name, false);
    ctx.core()
        .with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("renamed window is registered");
            window
                .options
                .set_number(b"automatic-rename", 0);
        });
    ServerActions::new(ctx.core()).redraw_window_borders(window_key);
    ServerActions::new(ctx.core()).status_window(window_key);
    Ok(CmdFlow::Normal)
}
