use crate::app::server_fn::{server_redraw_window_borders, server_status_window};
use crate::app::tmux::check_name;
use crate::format::format_single_from_target;
use crate::platform::bytes::build_c_string_or_fatal;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::mux::window::WinLink;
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
unsafe fn cmd_rename_window_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    let target = ctx.target();
    let mut wl: *mut WinLink = target.winlink();
    let name = format_single_from_target(
        ctx.core_handle(),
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
    let winlink = &*wl;
    let window_pointer = winlink.window();
    window_set_name(window_pointer, build_c_string_or_fatal(|output| output.bytes(&name)).as_ptr(), 0 as i32);
    let window = &*window_pointer;
    // SAFETY: the window owns its options for the duration of this command.
    let options = &mut *window.options();
    options.set_number(b"automatic-rename", 0);
    server_redraw_window_borders(window_pointer);
    server_status_window(window_pointer);
    Ok(CmdFlow::Normal)
}
