use super::ServerBorrow;
use crate::format::scrollbar_style::pane_scrollbar_style;
use crate::kernel::model_key::{PaneKey, WindowKey};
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
    let style = pane_scrollbar_style(server.formats(), new_pane.key());
    let resources = server
        .ui()
        .screen_resources();
    panes.finish_pane(new_pane, style, resources)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::test_support as S;

    mod lifecycle {
        mod placement {
            use crate::mux::spawn::SpawnFlags;
            use crate::server::test_support as S;

            /// Given three panes, when placement flags choose a neighbor or edge, then pane order follows that rule.
            #[test]
            fn placement_flags_choose_neighbor_or_window_edge() {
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
                    let third = crate::server::pane_create::add_pane(
                        fixture.borrow(),
                        window,
                        None,
                        0,
                        SpawnFlags::FULLSIZE,
                    );
                    let panes = [left, right, third];

                    // When
                    let added =
                        crate::server::pane_create::add_pane(fixture.borrow(), window, Some(panes[1]), 0, flags);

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
                // Given
                let fixture = S::ServerFixture::new();
                let (window, tiled, right) = S::split_window(fixture.borrow(), 80, 24);
                let modal = crate::server::pane_create::add_pane(
                    fixture.borrow(),
                    window,
                    Some(tiled),
                    0,
                    SpawnFlags::FLOATING,
                );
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
                let added = crate::server::pane_create::add_pane(
                    fixture.borrow(),
                    window,
                    Some(tiled),
                    0,
                    SpawnFlags::FLOATING,
                );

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

    mod ui_fixture {
        use crate::config::test_support::install_non_command_defaults;
        use crate::control::ControlStore;
        use crate::kernel::geometry::Size;
        use crate::kernel::model_key::{PaneKey, SessionKey, WindowKey};
        use crate::mux::spawn::SpawnFlags;
        use crate::mux::test_support::{dump_layout, model_registry, pane, session_init, window};
        use crate::queue::WaitState;
        use crate::server::ServerBorrow;
        use crate::server::server_state::ServerState;
        use crate::ui::mode::copy::WINDOW_VIEW_MODE;
        use crate::ui::mode::copy::mode::window_copy_view_init;
        use crate::ui::mode::descriptor::ModeInitArgs;
        use crate::ui::test_support::UiFixture;

        /// A ui fixture with every non-command default and a formatted scrollbar style, so expansion matters.
        fn fixture() -> UiFixture {
            let fixture = UiFixture::new();
            let globals = fixture
                .borrow()
                .mux()
                .globals();
            install_non_command_defaults(globals);
            globals
                .global_window_options()
                .borrow_mut()
                .set_string(b"pane-scrollbars-style", b"width=#{?#{==:a,a},4,2},pad=3", false);
            fixture
        }

        /// Puts the pane in view mode through the server's mode entry, the same Given on both paths.
        fn enter_view_mode(server: ServerBorrow<'_>, key: PaneKey) {
            let args = ModeInitArgs {
                item: None,
                target: None,
                arguments: None,
            };
            assert!(crate::server::pane_mode::enter(
                server,
                key,
                None,
                &WINDOW_VIEW_MODE,
                window_copy_view_init,
                args,
                false
            ));
        }

        /// Everything both paths commit below the server: model records, deadline orders, the expanded scrollbar
        /// style, ui companions, the layout and the visible (mode) screen's size.
        fn facts(
            fixture: &UiFixture,
            keys: (WindowKey, PaneKey, SessionKey),
        ) -> impl PartialEq + std::fmt::Debug {
            let (window_key, pane_key, session_key) = keys;
            let ui = fixture.borrow();
            let mux = ui.mux();
            let links = ui
                .formats()
                .style_links();
            let records = mux.with_registry(|registry| {
                let owner = registry
                    .window(window_key)
                    .unwrap();
                let model = registry
                    .pane(pane_key)
                    .unwrap();
                let session = registry
                    .session(session_key)
                    .unwrap();
                (
                    (
                        owner.id(),
                        owner.size(),
                        window::name_deadline_order(owner),
                        window::silence_deadline_order(owner),
                    ),
                    (
                        model.id(),
                        model.size(),
                        model.position(),
                        pane::scrollbar_deadline_order(model),
                        model
                            .scrollbar_style()
                            .to_bytes(links),
                    ),
                    (
                        session.id(),
                        session
                            .name()
                            .to_owned(),
                        session.status_lines(),
                        session.status_at(),
                        model_registry::session_pins(registry, session_key),
                    ),
                )
            });
            let companions = (
                ui.with_window_ui(window_key, |_| ())
                    .is_some(),
                ui.with_pane_ui(pane_key, |_| ())
                    .is_some(),
            );
            let screen = fixture
                .visible_screens()
                .read(pane_key, |screen| {
                    let grid = screen.grid();
                    (grid.width(), grid.height())
                });
            (keys, records, companions, dump_layout(mux, window_key, false, false), screen)
        }

        /// Given equal fixtures, when one builds a window, pane, layout and session and resizes the pane in a mode
        /// through the server use cases and the other through the ui fixture's steps, then every committed fact
        /// below the server is equal.
        #[test]
        fn fixture_steps_commit_what_the_server_use_cases_commit() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let (controls, wait, state) = (ControlStore::new(), WaitState::new(), ServerState::new());
            let size = Size {
                width: 30,
                height: 8,
            };
            let served = fixture();
            let stepped = fixture();

            // When
            let server = ServerBorrow::new(served.borrow(), &controls, &wait, &state);
            let window = crate::server::window_lifecycle::create_window(server, 40, 12, 0, 0);
            let pane = super::super::add_pane(server, window, None, 0, SpawnFlags::empty());
            crate::server::layout_fix::init(server, window, pane);
            let session = crate::server::session_lifecycle::create_session(server, session_init());
            enter_view_mode(server, pane);
            crate::server::layout_fix::resize_pane(server, pane, size);
            let served_keys = (window, pane, session);

            let window = stepped.window(Size {
                width: 40,
                height: 12,
            });
            let pane = stepped.add_pane(window, None, SpawnFlags::empty());
            stepped.init_layout(window, pane);
            let session = stepped.create_session(session_init());
            enter_view_mode(ServerBorrow::new(stepped.borrow(), &controls, &wait, &state), pane);
            stepped.resize_pane(pane, size);

            // Then
            assert_eq!(facts(&stepped, (window, pane, session)), facts(&served, served_keys));
        }
    }
}
