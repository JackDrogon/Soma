use super::ServerBorrow;
use crate::config::options::OptionOwner;
use crate::config::scrollbar_style::{PANE_SCROLLBARS_STYLE, scrollbar_style_source};
use crate::format::scrollbar_style::expand_scrollbar_style;
use crate::kernel::model_key::{PaneKey, WindowKey};
use crate::kernel::style::Style;
use crate::mux::spawn::SpawnFlags;
use crate::mux::window::Panes;

/// Port of `window_add_pane()`: creates a pinned pane in a live window and commits its
/// index/stacking placement; absent `other` anchors on the active pane. As in
/// `window_pane_create()`, the scrollbar style is expanded after the pane and its option chain
/// exist and before its palette and screens are initialized. Spawns no PTY and assigns no layout cell.
pub fn add_pane(
    server: ServerBorrow<'_>,
    window: WindowKey,
    other: Option<PaneKey>,
    history_limit: u32,
    flags: SpawnFlags,
) -> PaneKey {
    // Step 1: register model and companions before any presentation expansion.
    let panes = Panes::new(server.mux());
    let new_pane = panes.register_pane(window, other, history_limit, flags);
    server
        .ui()
        .panes()
        .register(new_pane.key());
    // Step 2: expand at the original sampling point, then initialize and order the pane.
    let style = pane_scrollbar_style(server, new_pane.key());
    let resources = server
        .ui()
        .screen_resources();
    panes.finish_pane(new_pane, style, resources)
}

/// Expands a live pane's inherited `pane-scrollbars-style`: default then value, each parsed in
/// its own fresh format tree, with failed-value hyperlinks registered in the style store.
pub(crate) fn pane_scrollbar_style(server: ServerBorrow<'_>, pane: PaneKey) -> Style {
    let formats = server.formats();
    let source = formats
        .options(OptionOwner::Pane(pane))
        .with_entry(PANE_SCROLLBARS_STYLE, |entry| scrollbar_style_source(entry, formats.characters()));
    expand_scrollbar_style(source, formats, formats.style_links())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Given a formatted scrollbar style, when a pane is added, then it holds the expanded style.
    #[test]
    fn added_pane_holds_expanded_scrollbar_style() {
        // Given
        let core = crate::app::core::test_support::test_core();
        let (window, _, right) = crate::mux::test_support::split_window(&core, 80, 24);
        let globals = core
            .mux_borrow()
            .globals();
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"pane-scrollbars-style", b"width=#{?#{==:a,a},4,2},pad=3", false);

        // When
        let pane = add_pane(core.server_borrow(), window, Some(right), 0, SpawnFlags::empty());

        // Then
        let created = core
            .mux_borrow()
            .with_registry(|registry| {
                let style = registry
                    .pane(pane)
                    .unwrap()
                    .scrollbar_style();
                (style.width, style.pad)
            });
        assert_eq!(created, (Some(4), Some(3)));
        let expanded = pane_scrollbar_style(core.server_borrow(), pane);
        assert_eq!((expanded.width, expanded.pad), created);
    }
}
