//! Custom layout application in the order of tmux's `layout-custom.c::layout_parse()`.

use soma_kernel::error::Result;
use soma_kernel::geometry::Size;
use soma_kernel::model_key::WindowKey;
use soma_mux::layout::custom::{
    CustomLayout, apply_candidate_history, apply_candidate_z_order, candidate_active_pane,
    commit_candidate_root, validate_candidate,
};
use soma_mux::layout::layout_tree::layout_print_tree;
use soma_text::c_string::c_string_bytes;

use super::server_borrow::ServerBorrow;
use crate::layout_fix::{fix_panes, layout_changed};
use crate::window_resizes::WindowResizes;
use crate::{pane_selection, window_resizes};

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
        window_resizes::resize_window(server, window_key, size, None, None);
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
        pane_selection::set_active_pane(server, window, pane, true);
    }
    // Step 3: replace the history after selection, because selection itself may update the old history.
    apply_candidate_history(mux, window, candidate.cells_mut());
}

#[cfg(test)]
mod tests {
    use soma_events::event_registry::SinkKind;
    use soma_events::events::Events;
    use soma_events::payload::notification::Notification;
    use soma_mux::layout::custom;
    use soma_mux::window::flags::PaneFlags;
    use soma_mux::window::windows::Windows;

    use crate::event_dispatch::SinkExecutor;
    use crate::server_borrow::ServerBorrow;
    use crate::{event_dispatch, test_fixtures as S};

    fn observe_layout(server: ServerBorrow<'_>, notification: &Notification) {
        let window = notification
            .data()
            .window_key(b"window")
            .unwrap();
        let mux = server.mux();
        let expected = {
            let registry = mux
                .mux()
                .registry()
                .try_borrow_mut()
                .expect("custom layout effects must run without a model borrow");
            let owner = registry
                .window(window)
                .unwrap();
            let panes = owner.panes();
            let expected_active = panes[usize::from(notification.name() == b"window-pane-changed")];
            assert_eq!(owner.active_key(), Some(expected_active));
            let left = registry
                .pane(panes[0])
                .unwrap()
                .id()
                .get();
            let right = registry
                .pane(panes[1])
                .unwrap()
                .id()
                .get();
            format!("81x24,0,0{{40x24,0,0,{left},40x24,41,0,{right}}}")
        };
        // The public dump reads each leaf's pane binding, not just the pane's forward layout-cell key.
        let layout = custom::layout_dump(mux.mux(), 0, window, false, true).unwrap();
        assert!(layout.ends_with(expected.as_bytes()));
        S::record_tag(server, b"layout");
    }

    #[test]
    fn custom_layout_effect_callbacks_can_borrow_committed_models() {
        use crate::custom_layout;

        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe_layout,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        let fixture = S::ServerFixture::with_sinks(&SINKS);
        S::install_non_command_defaults(
            fixture
                .borrow()
                .mux()
                .globals(),
        );
        let (window, _, _) = S::split_window(fixture.borrow(), 81, 24);
        let legacy = custom::layout_dump(
            fixture
                .borrow()
                .mux()
                .mux(),
            0,
            window,
            false,
            true,
        )
        .unwrap();
        let modern = br#"{"V":2,"L":{"t":"h","w":81,"h":24,"x":0,"y":0,"c":[{"t":"p","w":40,"h":24,"x":0,"y":0,"i":0},{"t":"p","w":40,"h":24,"x":41,"y":0,"i":1,"a":true}]}}"#;

        for (index, (input, event)) in [
            (legacy.as_slice(), b"window-layout-changed".as_slice()),
            (modern.as_slice(), b"window-pane-changed".as_slice()),
        ]
        .into_iter()
        .enumerate()
        {
            let sink = Events::new(
                fixture
                    .borrow()
                    .events()
                    .dispatch(),
            )
            .add_sink(event, SinkKind::HookEvent);

            custom_layout::apply_custom_layout(fixture.borrow(), window, input).unwrap();

            assert_eq!(S::tags(fixture.borrow()).len(), index + 1);
            Events::new(
                fixture
                    .borrow()
                    .events()
                    .dispatch(),
            )
            .remove_sink(sink);
        }
    }

    #[test]
    fn zoomed_dumps_keep_saved_floating_z_indexes() {
        use soma_config::options;
        use soma_mux::layout::custom;

        use crate::{custom_layout, pane_create, pane_selection, window_zoom};
        let input = br#"{"V":2,"L":{"t":"h","w":81,"h":24,"x":0,"y":0,"c":[{"t":"p","w":40,"h":24,"x":0,"y":0,"a":true,"i":0},{"t":"p","w":40,"h":24,"x":41,"y":0,"i":1},{"t":"p","w":20,"h":6,"x":2,"y":3,"i":2,"z":1},{"t":"p","w":30,"h":8,"x":4,"y":5,"i":3,"z":0}]}}"#;
        for over_zoom in [[false, false], [true, true], [true, false]] {
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let globals = mux.globals();
            let server = fixture.borrow();
            let focus = options::option_def::OptionDef::find(b"focus-events").unwrap();
            globals
                .global_options()
                .borrow_mut()
                .set_default(focus, None);
            globals
                .global_session_options()
                .borrow_mut()
                .set_default(options::option_def::OptionDef::find(b"status").unwrap(), None);
            let (window, left, right) = S::split_window(fixture.borrow(), 81, 24);
            let first = pane_create::add_pane(server, window, Some(right), 0, Default::default());
            let second = pane_create::add_pane(server, window, Some(first), 0, Default::default());
            custom_layout::apply_custom_layout(server, window, input).unwrap();
            mux.with_registry_mut(|registry| {
                for (key, over_zoom) in [first, second]
                    .into_iter()
                    .zip(over_zoom)
                {
                    if over_zoom {
                        registry
                            .pane_mut(key)
                            .unwrap()
                            .insert_flags(PaneFlags::FLOATOVERZOOM);
                    }
                }
            });
            for zoomed in [left, first, second] {
                Windows::new(mux).redraw_active_switch(window, zoomed);
                pane_selection::set_active_pane(server, window, zoomed, true);
                let before = custom::layout_dump(
                    fixture
                        .borrow()
                        .mux()
                        .mux(),
                    0,
                    window,
                    true,
                    false,
                )
                .unwrap();
                let legacy = custom::layout_dump(
                    fixture
                        .borrow()
                        .mux()
                        .mux(),
                    0,
                    window,
                    true,
                    true,
                )
                .unwrap();
                assert!(window_zoom::zoom(server, zoomed));
                assert_eq!(
                    custom::layout_dump(
                        fixture
                            .borrow()
                            .mux()
                            .mux(),
                        0,
                        window,
                        true,
                        false
                    ),
                    Some(before.clone()),
                    "{over_zoom:?}, {zoomed:?}"
                );
                assert_eq!(
                    custom::layout_dump(
                        fixture
                            .borrow()
                            .mux()
                            .mux(),
                        0,
                        window,
                        true,
                        true
                    ),
                    Some(legacy)
                );
                assert_ne!(
                    custom::layout_dump(
                        fixture
                            .borrow()
                            .mux()
                            .mux(),
                        0,
                        window,
                        false,
                        false
                    ),
                    Some(before.clone())
                );
                mux.with_registry(|registry| {
                    assert!(
                        registry
                            .pane(zoomed)
                            .unwrap()
                            .flags()
                            .contains(PaneFlags::ZOOMED)
                    )
                });
                assert!(window_zoom::unzoom(server, window, false));
                assert_eq!(
                    custom::layout_dump(
                        fixture
                            .borrow()
                            .mux()
                            .mux(),
                        0,
                        window,
                        true,
                        false
                    ),
                    Some(before)
                );
            }
        }
    }

    mod round_trips {
        use super::*;
        use crate::test_fixtures::PaneFixture;

        /// Given tiled and floating panes, when a layout is applied twice, then stacking and history stay exact.
        #[test]
        fn reapplying_floating_layout_preserves_stacking_and_history() {
            use crate::{custom_layout, pane_create};
            // Given
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let first = fixture.pane();
            let window = server
                .mux()
                .with_registry(|registry| {
                    registry
                        .pane(first)
                        .unwrap()
                        .window_key()
                        .unwrap()
                });
            let second = pane_create::add_pane(server, window, Some(first), 0, Default::default());
            let third = pane_create::add_pane(server, window, Some(second), 0, Default::default());
            let input = br#"{"V":2,"L":{"t":"v","w":20,"h":5,"x":0,"y":0,"c":[{"t":"p","w":20,"h":5,"x":0,"y":0,"a":true,"i":0},{"t":"p","w":8,"h":3,"x":1,"y":1,"i":1,"z":0,"l":1},{"t":"p","w":8,"h":3,"x":2,"y":1,"i":2,"z":1,"l":0}]}}"#;

            for _ in 0..2 {
                // When
                custom_layout::apply_custom_layout(server, window, input).unwrap();

                // Then
                server
                    .mux()
                    .with_registry(|registry| {
                        let state = registry
                            .window(window)
                            .unwrap();
                        assert_eq!(state.panes(), [first, second, third]);
                        assert_eq!(state.z_order(), [second, third, first]);
                        assert_eq!(state.last_panes(), [third, second]);
                        assert_eq!(state.active_key(), Some(first));
                        for key in [second, third] {
                            assert!(
                                registry
                                    .pane(key)
                                    .unwrap()
                                    .flags()
                                    .contains(PaneFlags::VISITED),
                                "layout history lost visited pane {key:?}"
                            );
                        }
                    });
            }
        }
    }

    mod resize_notices {
        /// C `layout_fix_panes()` notifies inside its loop: each `pane-resized` follows that pane's mode
        /// resize, sees later panes at their old size, and every notice precedes `window-layout-changed`.
        #[test]
        fn pane_resized_fires_per_pane_in_stored_order_before_layout_changed() {
            use std::str;

            use soma_emulator::screen::screen::Screen;
            use soma_events::event_registry::SinkKind;
            use soma_events::events::Events;
            use soma_events::payload::notification::Notification;
            use soma_kernel::model_key::PaneKey;
            use soma_ui::mode::clock::clock_mode::{ClockMode, WINDOW_CLOCK_MODE};
            use soma_ui::mode::descriptor::ModeInitArgs;
            use soma_ui::mode::modes::Modes;

            use crate::event_dispatch::{self, SinkExecutor};
            use crate::server_borrow::ServerBorrow;
            use crate::{custom_layout, pane_create, pane_mode, test_fixtures as S};

            fn observe(server: ServerBorrow<'_>, panes: &[PaneKey], mode_pane: PaneKey) -> (Vec<u32>, u32) {
                let widths = server
                    .mux()
                    .with_registry(|registry| {
                        panes
                            .iter()
                            .map(|&key| {
                                registry
                                    .pane(key)
                                    .unwrap()
                                    .size()
                                    .width
                            })
                            .collect()
                    });
                let mode_width = Modes::new(server.ui())
                    .with_current(mode_pane, |context| {
                        context
                            .state::<ClockMode>()
                            .borrow_mut()
                            .screen_mut()
                            .grid()
                            .width()
                    })
                    .unwrap();
                (widths, mode_width)
            }
            fn record(server: ServerBorrow<'_>, notification: &Notification) {
                let window = notification
                    .data()
                    .window_key(b"window")
                    .unwrap();
                let panes = server
                    .mux()
                    .with_registry(|registry| {
                        registry
                            .window(window)
                            .unwrap()
                            .panes()
                            .to_vec()
                    });
                let (widths, mode_width) = observe(server, &panes, panes[1]);
                let index = notification
                    .data()
                    .pane_key(b"pane")
                    .map(|pane| {
                        panes
                            .iter()
                            .position(|key| *key == pane)
                            .unwrap()
                    });
                let name = str::from_utf8(notification.name()).unwrap();
                S::record_tag(server, format!("{name}:{index:?}:{widths:?}:{mode_width}").as_bytes());
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                record,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            // Given
            let fixture = S::ServerFixture::with_sinks(&SINKS);
            let server = fixture.borrow();
            S::install_non_command_defaults(
                server
                    .mux()
                    .globals(),
            );
            let (window, left, right) = S::split_window(server, 81, 24);
            let third = pane_create::add_pane(server, window, Some(right), 0, Default::default());
            let panes = server
                .mux()
                .with_registry(|registry| {
                    registry
                        .window(window)
                        .unwrap()
                        .panes()
                        .to_vec()
                });
            assert_eq!(panes, [left, right, third]);
            assert!(pane_mode::enter(
                server,
                right,
                None,
                &WINDOW_CLOCK_MODE,
                |context, _| {
                    let order = server
                        .mux()
                        .deadlines()
                        .new_deadline_order();
                    let mut screen = Screen::default();
                    screen.init(
                        server
                            .ui()
                            .screen_resources(),
                        40,
                        24,
                        0,
                    );
                    context.install_state(
                        ClockMode::new(
                            Some(Box::new(screen)),
                            0,
                            order,
                            context
                                .id()
                                .deadline_owner(),
                        ),
                        false,
                    );
                    true
                },
                ModeInitArgs {
                    item: None,
                    target: None,
                    arguments: None
                },
                false
            ));
            let (before, mode_width) = observe(server, &panes, right);
            for event in [b"pane-resized".as_slice(), b"window-layout-changed"] {
                Events::new(
                    server
                        .events()
                        .dispatch(),
                )
                .add_sink(event, SinkKind::HookEvent);
            }
            // The legacy layout path emits window-layout-changed; v2 uses its context notifications instead.
            let input = b"82fb,81x24,0,0{26x24,0,0,27x24,27,0,26x24,55,0}";

            // When
            custom_layout::apply_custom_layout(server, window, input).unwrap();

            // Then
            assert_eq!(before[..2], [40, 40]);
            assert_ne!(before[2], 26);
            let expected = [
                format!("pane-resized:Some(0):{:?}:{mode_width}", vec![26, 40, before[2]]),
                format!("pane-resized:Some(1):{:?}:27", vec![26, 27, before[2]]),
                "pane-resized:Some(2):[26, 27, 26]:27".to_owned(),
                "window-layout-changed:None:[26, 27, 26]:27".to_owned(),
            ]
            .map(String::into_bytes);
            assert_eq!(S::tags(server), expected);
        }
    }
}
