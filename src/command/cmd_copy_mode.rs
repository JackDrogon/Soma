use crate::command::cmd::{CmdFlow, CmdResult, Command};
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};
pub use crate::mux::window::WindowModeDescriptor;
use crate::ui::window_clock::WINDOW_CLOCK_MODE;
use crate::ui::window_copy::{
    WINDOW_COPY_MODE, window_copy_pagedown, window_copy_pageup, window_copy_scroll,
    window_copy_set_line_numbers, window_copy_start_drag,
};

const _: [&WindowModeDescriptor; 2] = [&WINDOW_CLOCK_MODE, &WINDOW_COPY_MODE];

use crate::command::cmd::{CMD_TARGET_PANE_USAGE, CmdEntryFlags};
pub static CMD_COPY_MODE_ENTRY: CommandEntry = CommandEntry {
    name: c"copy-mode",
    alias: None,
    args: ArgumentParseSpec {
        template: c"dekHMqSs:t:u",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-dekHMqSu] [-s src-pane] [-t target-pane]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::READ_ONLY),
    exec: cmd_copy_mode_exec,
};
pub static CMD_CLOCK_MODE_ENTRY: CommandEntry = CommandEntry {
    name: c"clock-mode",
    alias: None,
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_PANE_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_copy_mode_exec,
};
fn cmd_copy_mode_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let core = ctx.core();
    let arguments = command.args();
    let mut target = *ctx.target();
    if arguments.flag_count(b'q') != 0 {
        core.modes()
            .reset_all(
                target
                    .pane_key()
                    .expect("copy target has a pane"),
            );
        return Ok(CmdFlow::Normal);
    }
    let (key, mut mouse) = ctx.input_event();
    if arguments.flag_count(b'M') != 0 {
        if !target.fill_from_mouse(core, &mouse, FindFlags::empty()) {
            return Ok(CmdFlow::Normal);
        }
        let client_session = core.with_registry(|registry| {
            registry
                .client(ctx.client_key()?)
                .and_then(|client| client.session_key())
        });
        if client_session != target.session_key() {
            return Ok(CmdFlow::Normal);
        }
    }
    let pane = target
        .pane_key()
        .expect("copy target has a pane");
    if ptr::eq(command.entry(), &CMD_CLOCK_MODE_ENTRY) {
        core.modes()
            .set_pane(pane, None, &WINDOW_CLOCK_MODE, Some(ctx.item_id()), None, None);
        return Ok(CmdFlow::Normal);
    }
    let source = if arguments.flag_count(b's') != 0 {
        ctx.source()
            .pane_key()
    } else {
        Some(pane)
    };
    let line_numbers = !key.is_mouse();
    // Mode initialization gets its own mutable arguments, never an alias to the queued command.
    let mut mode_arguments = arguments.copy_with_template(core, &[]);
    let started = core
        .modes()
        .set_pane(pane, source, &WINDOW_COPY_MODE, Some(ctx.item_id()), None, Some(&mut mode_arguments));
    window_copy_set_line_numbers(core, pane, line_numbers);
    if started && arguments.flag_count(b'M') != 0 {
        window_copy_start_drag(core, ctx.client_key(), &mut mouse);
        ctx.set_mouse_event(mouse);
    }
    if arguments.flag_count(b'u') != 0 {
        window_copy_pageup(core, pane, 0);
    }
    if arguments.flag_count(b'd') != 0 {
        window_copy_pagedown(core, pane, 0, arguments.flag_count(b'e') as i32);
    }
    if arguments.flag_count(b'S') != 0 {
        let (slider, offset_y) = core.with_registry(|registry| {
            let client = registry
                .client(
                    ctx.client_key()
                        .expect("scrollbar command has a client"),
                )
                .expect("scrollbar client is live");
            (
                client
                    .tty()
                    .slider_grab(),
                client
                    .tty()
                    .viewport()
                    .area
                    .origin
                    .y,
            )
        });
        window_copy_scroll(core, pane, slider, mouse.y, offset_y, arguments.flag_count(b'e') != 0);
    }
    Ok(CmdFlow::Normal)
}
