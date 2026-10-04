use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::mux::window::window_pane_resize;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static CMD_ROTATE_WINDOW_ENTRY: CommandEntry = CommandEntry {
    name: c"rotate-window",
    alias: Some(c"rotatew"),
    args: ArgumentParseSpec {
        template: c"Dt:UZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-DUZ] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_rotate_window_exec,
};
fn cmd_rotate_window_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let target = ctx.target();
    let window_key = target
        .window_key()
        .expect("resolved target has a window");
    let down = arguments.flag_count(b'D') != 0;
    core.windows()
        .push_zoom(window_key, false, arguments.flag_count(b'Z') != 0);
    let panes = core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("target window is registered");
        window.rotate_panes(down);
        let mut panes: Vec<_> = window
            .pane_keys()
            .collect();
        if !down {
            panes.reverse();
        }
        panes
    });
    let geometry = core.with_registry(|registry| {
        panes
            .iter()
            .map(|&key| {
                let pane = registry
                    .pane(key)
                    .expect("window pane is registered");
                (pane.layout_cell(), pane.position(), pane.size())
            })
            .collect::<Vec<_>>()
    });
    // Each pane takes its neighbor's old position; the saved first position closes the rotation.
    for (index, &pane_key) in panes
        .iter()
        .enumerate()
    {
        let (cell, offset, size) = geometry[(index + 1) % geometry.len()];
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("rotated pane is registered");
            pane.set_layout_cell(cell);
            pane.set_position(offset);
            if let Some(cell) = cell {
                registry
                    .window_mut(window_key)
                    .expect("target window is registered")
                    .layout_mut()
                    .set_pane(cell, Some(pane_key));
            }
        });
        window_pane_resize(core, pane_key, size);
    }
    let active = core.with_registry(|registry| {
        let window = registry
            .window(window_key)
            .expect("target window is registered");
        let active = window
            .active_key()
            .expect("rotated window has an active pane");
        match window.ordered_pane_neighbor(window.panes(), active, !down) {
            Some(key) => key,
            None if down => window
                .pane_keys()
                .next_back()
                .expect("window has a pane"),
            None => window
                .pane_keys()
                .next()
                .expect("window has a pane"),
        }
    });
    core.windows()
        .set_active_pane(window_key, active, true);
    let mut current = ctx.current_target();
    current.fill_from_winlink_pane(
        ctx.core(),
        target
            .winlink_key()
            .expect("rotate link key"),
        active,
        FindFlags::empty(),
    );
    ctx.set_current_target(current);
    core.windows()
        .pop_zoom(window_key);
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("rotated window is registered");
        window.bump_redraw_scene_generation();
    });
    crate::app::server_actions::ServerActions::new(core).redraw_window(window_key);
    Ok(CmdFlow::Normal)
}
