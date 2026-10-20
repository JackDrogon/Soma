//! Custom layout application in the order of tmux's `layout-custom.c::layout_parse()`.

use super::ServerBorrow;
use crate::kernel::error::Result;
use crate::kernel::geometry::Size;
use crate::kernel::model_key::WindowKey;
use crate::mux::layout::custom::{
    CustomLayout, apply_candidate_history, apply_candidate_z_order, candidate_active_pane,
    commit_candidate_root, validate_candidate,
};
use crate::mux::layout::layout_print_tree;
use crate::platform::bytes::c_string_bytes;
use crate::server::layout_fix::{fix_panes, layout_changed};
use crate::server::window_resizes::WindowResizes;

/// Applies a custom layout's raw bytes and returns the unchanged select-layout error text on failure.
/// Port of `layout_parse()`; requires a live window and discards only the candidate if parsing or fitting fails.
/// A successful commit updates pane geometry/selection before size recalculation and the legacy notification.
pub fn apply_custom_layout(server: ServerBorrow<'_>, window: WindowKey, input: &[u8]) -> Result<()> {
    let mux = server
        .mux()
        .mux();
    // Step 1: construct an unbound candidate without changing the live layout.
    let mut candidate = {
        let mut registry = mux
            .registry()
            .borrow_mut();
        let window = registry
            .window_mut(window)
            .expect("layout window must be live");
        CustomLayout::parse(window.layout_mut(), c_string_bytes(input))?
    };
    // Step 2: apply the candidate, retaining responsibility for cleanup on any error.
    let result = apply_candidate(server, window, &mut candidate);
    if result.is_err() {
        let mut registry = mux
            .registry()
            .borrow_mut();
        let window = registry
            .window_mut(window)
            .expect("layout window must be live");
        candidate.discard(window.layout_mut());
    }
    result
}

/// Validates and commits a candidate into its live window, then updates pane metadata and notifies in tmux order.
/// Port of the commit phase of `layout_parse()`; pane-count/context/size failures precede root replacement.
/// Transfers root ownership, preserves v1 floating cells, and releases registry borrows before callbacks.
/// # Errors
/// Returns validation errors before resizing the window or replacing the applied root.
/// # Panics
/// The window and candidate tree must remain live, including across effect callbacks.
fn apply_candidate(server: ServerBorrow<'_>, window_key: WindowKey, candidate: &mut CustomLayout) -> Result<()> {
    let mux = server
        .mux()
        .mux();
    // Step 1: validate pane count and candidate geometry before replacing the live layout root.
    let (root, geometry) = validate_candidate(mux, window_key, candidate)?;
    if let Some(geometry) = geometry {
        let size = Size {
            width: geometry.sx,
            height: geometry.sy,
        };
        crate::server::window_resizes::resize_window(server, window_key, size, None, None);
    }
    let pane_keys = {
        let registry = mux.borrow_registry();
        registry
            .window_pane_keys(window_key)
            .expect("layout window must be live")
    };
    // Step 2: preserve v1 floating cells and commit root/pane bindings in one exclusive borrow.
    {
        let mut registry = mux
            .registry()
            .borrow_mut();
        commit_candidate_root(&mut registry, window_key, candidate, root, &pane_keys);
    }
    // Step 3: repair panes and publish notifications only after releasing the model borrow.
    fix_panes(server, window_key, None);
    if candidate.version() > 1 {
        apply_candidate_context(server, window_key, candidate);
    }
    WindowResizes::new(server).recalculate_all(false);
    {
        let registry = mux.borrow_registry();
        let window = registry
            .window(window_key)
            .expect("layout window must be live");
        layout_print_tree(Some(&registry), window.layout(), root, b"layout_parse", 0);
    }
    if candidate.version() == 1 {
        layout_changed(server, window_key);
    }
    Ok(())
}

/// Applies v2 floating z-order, active selection, then last-pane history to already assigned live leaves.
/// Port of `layout_parse_apply_ctx()`; stable metadata sorts preserve ties and callbacks occur outside borrows.
/// # Panics
/// Every candidate leaf must be assigned to a live pane in the window, including after the active callback.
fn apply_candidate_context(server: ServerBorrow<'_>, window: WindowKey, candidate: &mut CustomLayout) {
    let mux = server
        .mux()
        .mux();
    // Step 1: rebuild floating stacking order before the active-pane callback can observe the window.
    apply_candidate_z_order(mux, window, candidate.cells_mut());
    // Step 2: select the marked active pane outside model borrows, preserving the z-sort's tie order.
    if let Some(pane) = candidate_active_pane(mux, window, candidate) {
        crate::server::pane_selection::set_active_pane(server, window, pane, true);
    }
    // Step 3: replace the history after selection, because selection itself may update the old history.
    apply_candidate_history(mux, window, candidate.cells_mut());
}
