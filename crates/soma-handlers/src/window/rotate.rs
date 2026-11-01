use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_kernel::geometry::{Point, Size};
use soma_kernel::model_key::{LayoutNodeKey, PaneKey, WindowKey};
use soma_kernel::queue_item::QueueFlow;
use soma_kernel::target::FindFlags;
use soma_language::command::Command;
use soma_server::layout_fix::resize_pane;
use soma_server::server_actions::ServerActions;
use soma_server::{pane_selection, window_zoom};

pub(crate) const CMD_ROTATE_WINDOW_EXEC: CmdExec = cmd_rotate_window_exec;
/// Executes `rotate-window`, port of `cmd_rotate_window_exec()` in `cmd-rotate-window.c`.
/// Rotates pane order/geometry in `-t` downward (`-D`) or upward (default/`-U`), with `-Z` zoom handling.
/// Commits each pane's cell/position before resize, follows the active selection, updates the queue
/// target, restores zoom, and invalidates/redraws the scene.
fn cmd_rotate_window_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    // Step 1: expose the layout and rotate pane order before capturing the old geometry.
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let target = ctx.target();
    let window_key = target
        .window_key()
        .expect("resolved target has a window");
    let down = arguments.flag_count(b'D') != 0;
    let mux = command_pack.mux();
    let server = command_pack.server();
    window_zoom::push_zoom(server, window_key, false, arguments.flag_count(b'Z') != 0);
    let panes = mux.with_registry_mut(|registry| {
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
    // Step 2: transfer neighbor geometry, finishing each pane's resize before touching the next.
    let geometry = mux.with_registry(|registry| {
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
    rotate_pane_geometry(ctx, window_key, &panes, &geometry);
    // Step 3: follow active selection and update the queue target before restoring zoom and redrawing.
    let active = mux.with_registry(|registry| {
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
    pane_selection::set_active_pane(server, window_key, active, true);
    let mut current = ctx.current_target();
    mux.with_registry(|registry| {
        current.fill_from_winlink_pane(
            registry,
            target
                .winlink_key()
                .expect("rotate link key"),
            active,
            FindFlags::empty(),
        )
    });
    ctx.set_current_target(current);
    window_zoom::pop_zoom(server, window_key);
    mux.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("rotated window is registered");
        window.bump_redraw_scene_generation();
    });
    ServerActions::new(server).redraw_window(window_key);
    Ok(QueueFlow::Normal)
}

/// Transfers the saved neighbor geometry from `cmd_rotate_window_exec()` in the supplied traversal order.
/// Each pane's layout identity/position changes before its resize; no model borrow crosses resize effects.
/// # Panics
/// Every pane and the target window must remain registered, with geometry captured for each input pane.
fn rotate_pane_geometry(
    ctx: &CmdCtx<'_, '_>,
    window_key: WindowKey,
    panes: &[PaneKey],
    geometry: &[(Option<LayoutNodeKey>, Point<i32>, Size)],
) {
    let command = ctx.command_borrow();
    // Each pane takes its neighbor's old position; the saved first position closes the rotation.
    for (index, &pane_key) in panes
        .iter()
        .enumerate()
    {
        let (cell, offset, size) = geometry[(index + 1) % geometry.len()];
        command
            .mux()
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("rotated pane is registered");
                pane.set_layout_cell(cell);
                pane.set_position(offset);
                if let Some(cell) = cell {
                    let window = registry
                        .window_mut(window_key)
                        .expect("target window is registered");
                    window
                        .layout_mut()
                        .set_pane(cell, Some(pane_key));
                }
            });
        resize_pane(command.server(), pane_key, size);
    }
}
