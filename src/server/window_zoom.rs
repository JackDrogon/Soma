//! Zoom use cases of tmux's `window.c`: entering and leaving a window's temporary zoom layout, and pushing or
//! popping a zoom around operations that need the shared layout. Each runs mux data steps, then layout
//! repair and the zoom and layout notices in the original order.

use super::ServerBorrow;
use crate::events::payload::window_notifications::{
    prepare_window_layout_changed, prepare_window_unzoomed, prepare_window_zoomed,
};
use crate::kernel::model_key::{PaneKey, WindowKey};
use crate::mux::layout::layout_invalidate_scene;
use crate::mux::window::Windows;
use crate::server::{layout_fix, pane_selection};

/// Zooms a pane: saves the shared layout, gives the pane the whole window and keeps floats over the zoom.
/// Port of `window_zoom()`: returns false if the window is already zoomed or has one pane. The pane is
/// selected first unless an active float stays above the zoom; `window-zoomed` then `window-layout-changed`
/// follow the committed zoom, before the scene is invalidated.
/// # Panics
/// The pane must be registered with a layout cell in its live window.
pub fn zoom(server: ServerBorrow<'_>, pane: PaneKey) -> bool {
    let mux = server.mux();
    // Step 1: select the target unless an active floating overlay must retain focus.
    let windows = Windows::new(mux);
    let Some((window, select)) = windows.zoom_target(pane) else {
        return false;
    };
    if select {
        pane_selection::set_active_pane(server, window, pane, true);
    }

    // Step 2: preserve the shared layout, install the target, then reassign each retained float in pane order.
    let panes = windows.save_zoom_layout(window, pane);
    layout_fix::init(server, window, pane);
    for &overlay in &panes {
        if let Some(cell) = windows.create_zoom_overlay_cell(window, pane, overlay) {
            layout_fix::assign_pane(server, window, cell, overlay, false);
        }
    }
    windows.lower_floating_zoom_target(window, pane);

    // Step 3: publish the committed zoom before invalidating the scene.
    windows.set_zoomed(window, true);
    crate::server::event_dispatch::fire(server, prepare_window_zoomed(mux, window));
    crate::server::event_dispatch::fire(server, prepare_window_layout_changed(mux, window));
    layout_invalidate_scene(mux, window);
    true
}

/// Leaves a window's zoom: keeps overlay edits, restores the shared layout and float stacking, and fixes panes.
/// Port of `window_unzoom()`: returns false if the window is not zoomed. With `notify`, `window-unzoomed`
/// then `window-layout-changed` follow the restoration; the scene is invalidated last.
/// # Panics
/// The window and its ordered panes must be registered.
pub fn unzoom(server: ServerBorrow<'_>, window: WindowKey, notify: bool) -> bool {
    let mux = server.mux();
    // Step 1: retain overlay edits before discarding the temporary zoom layout.
    let windows = Windows::new(mux);
    if !windows.is_zoomed(window) {
        return false;
    }
    let (panes, zoomed) = windows.save_zoom_overlay_geometry(window);

    // Step 2: consume the saved layout, restore stacking, then repair pane geometry.
    windows.set_zoomed(window, false);
    windows.restore_zoom_layout(window, &panes);
    if let Some(zoomed) = zoomed {
        windows.restore_floating_zoom_stacking(window, zoomed);
    }
    layout_fix::fix_panes(server, window, None);

    // Step 3: notify only after restoration, with scene invalidation last.
    if notify {
        crate::server::event_dispatch::fire(server, prepare_window_unzoomed(mux, window));
        crate::server::event_dispatch::fire(server, prepare_window_layout_changed(mux, window));
    }
    layout_invalidate_scene(mux, window);
    true
}

/// Records whether to restore the zoom later, then unzooms. Port of `window_push_zoom()`: the current target
/// is kept only when `flag` is set and `always` or the current zoom permits it. Returns whether it unzoomed.
/// # Panics
/// The window must be live.
pub fn push_zoom(server: ServerBorrow<'_>, window: WindowKey, always: bool, flag: bool) -> bool {
    // Step 1: record the target before unzoom consumes the temporary layout.
    Windows::new(server.mux()).record_zoom_target(window, always, flag);
    // Step 2: restored pane sizes and notices are visible before returning to the operation.
    unzoom(server, window, true)
}

/// Restores a zoom recorded by [`push_zoom`], preferring a selected non-overlay pane that is still present.
/// Port of `window_pop_zoom()`: returns false without recorded intent, a remaining target or a successful zoom.
/// # Panics
/// The window must be live.
pub fn pop_zoom(server: ServerBorrow<'_>, window: WindowKey) -> bool {
    match Windows::new(server.mux()).take_zoom_target(window) {
        Some(target) => zoom(server, target),
        None => false,
    }
}

/// Pushes a zoom around a split or new pane, between parsing the request and allocating its cell.
/// Port of the zoom policy shared by `layout_get_tiled_cell()` and `layout_get_floating_cell()`: a pane
/// kept above the zoom (an active float over it, or a new float over it) records the zoom for restoration;
/// otherwise the zoom is undone and restored afterwards only if `zoom_requested` (`-Z`).
/// `float_over_zoom` is the floating-cell rule's extra condition; tiled cells pass false.
/// # Panics
/// The window must be live.
pub fn push_zoom_for_split(
    server: ServerBorrow<'_>,
    window: WindowKey,
    float_over_zoom: bool,
    zoom_requested: bool,
) {
    if float_over_zoom || Windows::new(server.mux()).active_pane_is_over_zoom(window) {
        push_zoom(server, window, false, true);
    } else {
        push_zoom(server, window, true, zoom_requested);
    }
}
