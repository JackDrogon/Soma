use soma_format::scrollbar_style::pane_scrollbar_style;
use soma_kernel::model_key::{PaneKey, WindowKey};
use soma_mux::spawn::flags::SpawnFlags;
use soma_mux::window::panes::Panes;

use super::server_borrow::ServerBorrow;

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
    let style = pane_scrollbar_style(server.formats(), new_pane.key());
    let resources = server
        .ui()
        .screen_resources();
    panes.finish_pane(new_pane, style, resources)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures as S;

    mod lifecycle {
        mod placement {
            use soma_mux::spawn::flags::SpawnFlags;

            use crate::test_fixtures as S;

            /// Given three panes, when placement flags choose a neighbor or edge, then pane order follows that rule.
            #[test]
            fn placement_flags_choose_neighbor_or_window_edge() {
                use crate::pane_create;
                // Given
                for (flags, expected_index) in [
                    (SpawnFlags::empty(), 2),
                    (SpawnFlags::BEFORE, 1),
                    (SpawnFlags::FULLSIZE, 3),
                    (SpawnFlags::FULLSIZE | SpawnFlags::BEFORE, 0),
                    (SpawnFlags::FLOATING, 3),
                    (SpawnFlags::FLOATING | SpawnFlags::BEFORE, 1),
                ] {
                    let fixture = S::ServerFixture::new();
                    let (window, left, right) = S::split_window(fixture.borrow(), 80, 24);
                    let third = pane_create::add_pane(fixture.borrow(), window, None, 0, SpawnFlags::FULLSIZE);
                    let panes = [left, right, third];

                    // When
                    let added = pane_create::add_pane(fixture.borrow(), window, Some(panes[1]), 0, flags);

                    // Then
                    fixture
                        .borrow()
                        .mux()
                        .with_registry(|registry| {
                            let window = registry
                                .window(window)
                                .unwrap();
                            let mut expected = panes.to_vec();
                            expected.insert(expected_index, added);
                            assert_eq!(window.panes(), expected, "flags {flags:?}");
                            let z_index = usize::from(!flags.contains(SpawnFlags::FLOATING)) * 3;
                            assert_eq!(window.z_order()[z_index], added, "flags {flags:?}");
                        });
                }
            }

            /// Given a modal pane, when another floating pane is added, then it stacks immediately below the modal.
            #[test]
            fn floating_panes_stack_below_the_modal_pane() {
                use crate::pane_create;
                // Given
                let fixture = S::ServerFixture::new();
                let (window, tiled, right) = S::split_window(fixture.borrow(), 80, 24);
                let modal =
                    pane_create::add_pane(fixture.borrow(), window, Some(tiled), 0, SpawnFlags::FLOATING);
                fixture
                    .borrow()
                    .mux()
                    .with_registry_mut(|registry| {
                        registry
                            .window_mut(window)
                            .unwrap()
                            .begin_modal(modal)
                    });

                // When
                let added =
                    pane_create::add_pane(fixture.borrow(), window, Some(tiled), 0, SpawnFlags::FLOATING);

                // Then
                fixture
                    .borrow()
                    .mux()
                    .with_registry(|registry| {
                        let window = registry
                            .window(window)
                            .unwrap();
                        assert_eq!(window.panes(), [tiled, right, modal, added]);
                        assert_eq!(window.z_order(), [modal, added, tiled, right]);
                    });
            }
        }
    }

    /// Given a formatted scrollbar style, when a pane is added, then it holds the expanded style.
    #[test]
    fn added_pane_holds_expanded_scrollbar_style() {
        // Given
        let fixture = S::ServerFixture::new();
        let (window, _, right) = S::split_window(fixture.borrow(), 80, 24);
        let globals = fixture
            .borrow()
            .mux()
            .globals();
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"pane-scrollbars-style", b"width=#{?#{==:a,a},4,2},pad=3", false);

        // When
        let pane = add_pane(fixture.borrow(), window, Some(right), 0, SpawnFlags::empty());

        // Then
        let created = fixture
            .borrow()
            .mux()
            .with_registry(|registry| {
                let style = registry
                    .pane(pane)
                    .unwrap()
                    .scrollbar_style();
                (style.width, style.pad)
            });
        assert_eq!(created, (Some(4), Some(3)));
        let expanded = pane_scrollbar_style(
            fixture
                .borrow()
                .formats(),
            pane,
        );
        assert_eq!((expanded.width, expanded.pad), created);
    }
}
