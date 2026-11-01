//! Zoom use cases of tmux's `window.c`: entering and leaving a window's temporary zoom layout, and pushing or
//! popping a zoom around operations that need the shared layout. Each runs mux data steps, then layout
//! repair and the zoom and layout notices in the original order.

use soma_events::payload::window_notifications::{
    prepare_window_layout_changed, prepare_window_unzoomed, prepare_window_zoomed,
};
use soma_kernel::model_key::{PaneKey, WindowKey};
use soma_mux::layout::layout_tree::layout_invalidate_scene;
use soma_mux::window::windows::Windows;

use super::server_borrow::ServerBorrow;
use crate::{event_dispatch, layout_fix, pane_selection};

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
    event_dispatch::fire(server, prepare_window_zoomed(mux, window));
    event_dispatch::fire(server, prepare_window_layout_changed(mux, window));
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
        event_dispatch::fire(server, prepare_window_unzoomed(mux, window));
        event_dispatch::fire(server, prepare_window_layout_changed(mux, window));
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

#[cfg(test)]
mod tests {
    mod zoom_effects {
        use std::str;

        use soma_config::options::option_owner::OptionOwner;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_mux::window::flags::{PaneFlags, WindowFlags};

        use crate::event_dispatch::SinkExecutor;
        use crate::server_borrow::ServerBorrow;
        use crate::{event_dispatch, test_fixtures as S};

        fn observed_names(server: ServerBorrow<'_>) -> Vec<Vec<u8>> {
            let trace = server
                .formats()
                .options(OptionOwner::Global)
                .string(b"@trace");
            trace
                .split(|byte| *byte == b'\n')
                .filter(|name| !name.is_empty())
                .map(<[u8]>::to_vec)
                .collect()
        }

        fn clear_observations(server: ServerBorrow<'_>) {
            let globals = server
                .mux()
                .globals();
            let mut options = globals
                .global_options()
                .borrow_mut();
            options.set_string(b"@trace", b"", false);
            options.set_string(b"@zoomed", b"", false);
        }

        fn observed_generation(server: ServerBorrow<'_>) -> u64 {
            let value = server
                .formats()
                .options(OptionOwner::Global)
                .string(b"@generation");
            let text = str::from_utf8(&value).unwrap();
            text.parse()
                .unwrap()
        }

        fn observe(server: ServerBorrow<'_>, notification: &Notification) {
            let key = notification
                .data()
                .window_key(b"window")
                .unwrap();
            let mux = server.mux();
            let (zoomed, generation) = mux.with_registry(|registry| {
                let window = registry
                    .window(key)
                    .unwrap();
                (
                    window
                        .flags()
                        .contains(WindowFlags::ZOOMED),
                    window.redraw_scene_generation(),
                )
            });
            let mut options = mux
                .globals()
                .global_options()
                .borrow_mut();
            options.set_string(b"@trace", notification.name(), true);
            options.set_string(b"@trace", b"\n", true);
            options.set_string(b"@zoomed", if zoomed { b"1" } else { b"0" }, true);
            options.set_string(b"@generation", generation.to_string(), false);
        }

        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );

        /// Zoom commits precede notifications; invalidation follows them, even for a floating target.
        #[test]
        fn zoom_restores_floating_stacking_and_publishes_committed_state_in_order() {
            use crate::window_zoom;
            for floating_target in [false, true] {
                for overlay_active in [false, true] {
                    let fixture = S::ServerFixture::with_sinks(&SINKS);
                    let server = fixture.borrow();
                    let mux = server.mux();
                    S::install_non_command_defaults(mux.globals());
                    let (window, left, right) = S::split_window(server, 81, 24);
                    let target = if floating_target {
                        S::add_float(server, window, right)
                    } else {
                        right
                    };
                    let overlay = S::add_float(server, window, target);
                    mux.with_registry_mut(|registry| {
                        registry
                            .window_mut(window)
                            .unwrap()
                            .set_active(Some(if overlay_active { overlay } else { left }));
                    });
                    clear_observations(server);
                    for name in [
                        b"window-pane-changed".as_slice(),
                        b"window-zoomed",
                        b"window-unzoomed",
                        b"window-layout-changed",
                    ] {
                        Events::new(
                            server
                                .events()
                                .dispatch(),
                        )
                        .add_sink(name, SinkKind::HookEvent);
                    }
                    assert!(window_zoom::zoom(server, target));
                    assert!(!window_zoom::zoom(server, target));
                    let expected = if overlay_active {
                        vec![b"window-zoomed".as_slice(), b"window-layout-changed"]
                    } else {
                        vec![b"window-pane-changed".as_slice(), b"window-zoomed", b"window-layout-changed"]
                    };
                    assert_eq!(observed_names(server), expected);
                    let options = server
                        .formats()
                        .options(OptionOwner::Global);
                    let zoom_generation = observed_generation(server);
                    mux.with_registry(|registry| {
                        let owner = registry
                            .window(window)
                            .unwrap();
                        assert_eq!(owner.active_key(), Some(if overlay_active { overlay } else { target }));
                        assert_eq!(owner.redraw_scene_generation(), zoom_generation + 1);
                        assert!(
                            registry
                                .pane(overlay)
                                .unwrap()
                                .layout_cell()
                                .is_some()
                        );
                        if floating_target {
                            assert_eq!(
                                owner
                                    .z_order_keys()
                                    .last(),
                                Some(target)
                            );
                        }
                    });
                    clear_observations(server);
                    assert!(window_zoom::unzoom(server, window, true));
                    assert!(!window_zoom::unzoom(server, window, true));
                    assert_eq!(
                        observed_names(server),
                        [b"window-unzoomed".as_slice(), b"window-layout-changed"]
                    );
                    assert!(
                        options
                            .string(b"@zoomed")
                            .iter()
                            .all(|value| *value == b'0')
                    );
                    let generation = observed_generation(server);
                    mux.with_registry(|registry| {
                        let owner = registry
                            .window(window)
                            .unwrap();
                        assert_eq!(owner.redraw_scene_generation(), generation + 1);
                        assert!(
                            owner
                                .saved_layout_root()
                                .is_none()
                        );
                        for pane in owner.pane_keys() {
                            let pane = registry
                                .pane(pane)
                                .unwrap();
                            assert!(
                                pane.saved_layout_cell()
                                    .is_none()
                            );
                            assert!(
                                !pane
                                    .flags()
                                    .contains(PaneFlags::ZOOMED)
                            );
                        }
                        if floating_target {
                            let floats: Vec<_> = owner
                                .z_order_keys()
                                .take(2)
                                .collect();
                            assert_eq!(
                                floats,
                                if overlay_active {
                                    vec![overlay, target]
                                } else {
                                    vec![target, overlay]
                                }
                            );
                        }
                    });
                    assert!(window_zoom::zoom(server, target));
                    clear_observations(server);
                    assert!(window_zoom::unzoom(server, window, false));
                    assert!(observed_names(server).is_empty());
                }
            }
        }
    }
}
