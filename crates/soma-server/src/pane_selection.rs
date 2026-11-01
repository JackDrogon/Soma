//! Active-pane use cases of tmux's `window.c`: selecting a window's active pane, and repairing the selection
//! when a pane is lost or removed. Each runs mux data steps, then focus, viewport, redraw and notices in the
//! original order.

use soma_config::options::option_owner::OptionOwner;
use soma_events::payload::window_notifications::window_fire_pane_changed;
use soma_kernel::model_key::{PaneKey, WindowKey};
use soma_mux::layout::layout_tree::layout_invalidate_scene;
use soma_mux::window::windows::Windows;

use super::server_borrow::ServerBorrow;
use crate::server_actions::ServerActions;
use crate::{event_dispatch, pane_focus, terminal_viewport, window_lifecycle, window_zoom};

/// Makes a pane its window's active pane, unzooming first when the zoom hides it.
/// Port of `window_set_active_pane()`: returns false for an unchanged or modal-blocked selection. Otherwise
/// commits history and the active pane, updates focus (with `focus-events`), client viewports and redraw,
/// then optionally fires `window-pane-changed`, and returns true.
/// # Panics
/// The window and pane must be registered and related.
pub fn set_active_pane(server: ServerBorrow<'_>, window: WindowKey, pane: PaneKey, notify: bool) -> bool {
    let mux = server.mux();
    let formats = server.formats();
    let windows = Windows::new(mux);
    // Step 1: admit the selection; a pane hidden by zoom is unzoomed before anything is committed.
    let Some(hidden) = windows.admit_active_pane(window, pane) else {
        return false;
    };
    if hidden {
        window_zoom::unzoom(server, window, true);
    }

    // Step 2: commit history and the new active pane.
    let previous = windows.commit_active_pane(window, pane);

    // Step 3: focus moves from the old pane to the new one before viewports, redraw and the notice.
    if formats
        .options(OptionOwner::Global)
        .number(b"focus-events")
        != 0
    {
        pane_focus::update_pane_focus(server, previous);
        pane_focus::update_pane_focus(server, Some(pane));
    }
    terminal_viewport::update_window(server, window);
    let actions = ServerActions::new(server);
    if hidden {
        actions.redraw_window(window);
    } else {
        actions.redraw_window_borders(window);
        actions.status_window(window);
    }
    if notify {
        event_dispatch::fire(server, window_fire_pane_changed(mux, window, pane, previous));
    }
    true
}

/// Repairs a window's selection after it lost a pane, announcing and focusing any replacement active pane
/// before invalidating the scene. Port of `window_lost_pane()`; `previous` and `next` are the pane's
/// neighbours in window order, sampled before it left.
/// # Panics
/// The window and pane must be registered and related.
pub fn lose_pane(
    server: ServerBorrow<'_>,
    window: WindowKey,
    pane: PaneKey,
    previous: Option<PaneKey>,
    next: Option<PaneKey>,
) {
    // Step 1: repair history and the active pane before observers can see the replacement.
    if let Some(active) = Windows::new(server.mux()).commit_lost_pane(window, pane, previous, next) {
        // Step 2: announce the replacement before updating its focus, as window_lost_pane() does.
        event_dispatch::fire(server, window_fire_pane_changed(server.mux(), window, active, Some(pane)));
        pane_focus::update_window_focus(server, Some(window));
    }
    // Step 3: invalidate even when no replacement was selected.
    layout_invalidate_scene(server.mux(), window);
}

/// Removes a pane from its window: repairs the selection, removes it from the window's order, then starts
/// the pane's deferred teardown. Port of `window_remove_pane()`.
/// # Panics
/// The pane must be a registered member of the live window.
pub fn remove_pane(server: ServerBorrow<'_>, window: WindowKey, pane: PaneKey) {
    let windows = Windows::new(server.mux());
    // Step 1: sample neighbours while the pane is still ordered in the window.
    let (previous, next) = windows.ordered_neighbours(pane);
    // Step 2: publish the replacement before removing membership.
    lose_pane(server, window, pane, previous, next);
    windows.remove_pane_order(window, pane);
    // Step 3: teardown runs after membership and scene changes.
    window_lifecycle::destroy_pane(server, pane);
}
