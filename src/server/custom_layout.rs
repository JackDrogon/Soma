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
use crate::server::layout_fix::{fix_panes, layout_changed};
use crate::server::window_resizes::WindowResizes;
use crate::text::c_string_bytes;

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

#[cfg(test)]
mod tests {
    use crate::events::Events;
    use crate::mux::window::{PaneFlags, Windows};
    use crate::server::test_support as S;
    use crate::server::test_support::probe;

    #[test]
    fn custom_layout_effect_callbacks_can_borrow_committed_models() {
        use std::cell::Cell;
        use std::rc::Rc;

        let fixture = S::ServerFixture::new();
        crate::config::test_support::install_non_command_defaults(
            fixture
                .borrow()
                .mux()
                .globals(),
        );
        let (window, left, right) = S::split_window(fixture.borrow(), 81, 24);
        let legacy =
            crate::mux::test_support::custom::layout_wrap_body(b"81x24,0,0{40x24,0,0,40x24,41,0}", true);
        let modern = br#"{"V":2,"L":{"t":"h","w":81,"h":24,"x":0,"y":0,"c":[{"t":"p","w":40,"h":24,"x":0,"y":0,"i":0},{"t":"p","w":40,"h":24,"x":41,"y":0,"i":1,"a":true}]}}"#;

        for (input, event, active) in [
            (legacy.as_slice(), b"window-layout-changed".as_slice(), left),
            (modern.as_slice(), b"window-pane-changed".as_slice(), right),
        ] {
            let calls = Rc::new(Cell::new(0));
            let observed = Rc::clone(&calls);
            let sink = Events::new(
                fixture
                    .borrow()
                    .events()
                    .dispatch(),
            )
            .add_sink(
                event,
                probe::sink(move |context| {
                    let mux = context
                        .server()
                        .mux();
                    let state = mux.mux();
                    let registry = state
                        .registry()
                        .try_borrow_mut()
                        .expect("custom layout effects must run without a model borrow");
                    let owner = registry
                        .window(window)
                        .unwrap();
                    assert_eq!(owner.active_key(), Some(active));
                    for pane in [left, right] {
                        let cell = registry
                            .pane(pane)
                            .unwrap()
                            .layout_cell()
                            .unwrap();
                        assert_eq!(
                            crate::mux::test_support::layout_tree::pane_key(owner.layout(), cell),
                            Some(pane)
                        );
                    }
                    observed.set(observed.get() + 1);
                }),
            );

            crate::server::custom_layout::apply_custom_layout(fixture.borrow(), window, input).unwrap();

            assert_eq!(calls.get(), 1);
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
        let input = br#"{"V":2,"L":{"t":"h","w":81,"h":24,"x":0,"y":0,"c":[{"t":"p","w":40,"h":24,"x":0,"y":0,"a":true,"i":0},{"t":"p","w":40,"h":24,"x":41,"y":0,"i":1},{"t":"p","w":20,"h":6,"x":2,"y":3,"i":2,"z":1},{"t":"p","w":30,"h":8,"x":4,"y":5,"i":3,"z":0}]}}"#;
        for over_zoom in [[false, false], [true, true], [true, false]] {
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let globals = mux.globals();
            let server = fixture.borrow();
            let focus = crate::config::options::OptionDef::find(b"focus-events").unwrap();
            globals
                .global_options()
                .borrow_mut()
                .set_default(focus, None);
            globals
                .global_session_options()
                .borrow_mut()
                .set_default(crate::config::options::OptionDef::find(b"status").unwrap(), None);
            let (window, left, right) = S::split_window(fixture.borrow(), 81, 24);
            let first = crate::server::pane_create::add_pane(server, window, Some(right), 0, Default::default());
            let second =
                crate::server::pane_create::add_pane(server, window, Some(first), 0, Default::default());
            crate::server::custom_layout::apply_custom_layout(server, window, input).unwrap();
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
                crate::server::pane_selection::set_active_pane(server, window, zoomed, true);
                let before = crate::mux::test_support::dump_layout(
                    fixture
                        .borrow()
                        .mux(),
                    window,
                    true,
                    false,
                )
                .unwrap();
                let legacy = crate::mux::test_support::dump_layout(
                    fixture
                        .borrow()
                        .mux(),
                    window,
                    true,
                    true,
                )
                .unwrap();
                assert!(crate::server::window_zoom::zoom(server, zoomed));
                assert_eq!(
                    crate::mux::test_support::dump_layout(
                        fixture
                            .borrow()
                            .mux(),
                        window,
                        true,
                        false
                    ),
                    Some(before.clone()),
                    "{over_zoom:?}, {zoomed:?}"
                );
                assert_eq!(
                    crate::mux::test_support::dump_layout(
                        fixture
                            .borrow()
                            .mux(),
                        window,
                        true,
                        true
                    ),
                    Some(legacy)
                );
                assert_ne!(
                    crate::mux::test_support::dump_layout(
                        fixture
                            .borrow()
                            .mux(),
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
                assert!(crate::server::window_zoom::unzoom(server, window, false));
                assert_eq!(
                    crate::mux::test_support::dump_layout(
                        fixture
                            .borrow()
                            .mux(),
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
        use crate::server::test_support::PaneFixture;

        /// Given tiled and floating panes, when a layout is applied twice, then stacking and history stay exact.
        #[test]
        fn reapplying_floating_layout_preserves_stacking_and_history() {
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
            let second =
                crate::server::pane_create::add_pane(server, window, Some(first), 0, Default::default());
            let third =
                crate::server::pane_create::add_pane(server, window, Some(second), 0, Default::default());
            let input = br#"{"V":2,"L":{"t":"v","w":20,"h":5,"x":0,"y":0,"c":[{"t":"p","w":20,"h":5,"x":0,"y":0,"a":true,"i":0},{"t":"p","w":8,"h":3,"x":1,"y":1,"i":1,"z":0,"l":1},{"t":"p","w":8,"h":3,"x":2,"y":1,"i":2,"z":1,"l":0}]}}"#;

            for _ in 0..2 {
                // When
                crate::server::custom_layout::apply_custom_layout(server, window, input).unwrap();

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
        use super::*;
        use crate::kernel::model_key::PaneKey;
        use crate::server::test_support::probe;
        use crate::ui::mode::ModeCtx;
        use crate::ui::mode::descriptor::probe::ModeFixture;
        use crate::ui::mode::panes::WindowPanesFlags;
        use crate::ui::mode::test_support::{TestMode, test_mode_free};
        use crate::ui::test_support as U;
        use std::cell::RefCell;
        use std::rc::Rc;

        /// Records the resize width as the mode prefix, so notices can see whether the callback already ran.
        fn record_resize(context: &mut ModeCtx<'_>, (width, _): (u32, u32)) {
            context.set_prefix(width);
        }

        static RESIZING_MODE: ModeFixture = {
            let mut mode =
                ModeFixture::new(&RESIZING_MODE, "resizing", WindowPanesFlags::empty(), test_mode_free);
            mode.set_resize(Some(record_resize));
            mode
        };

        /// One observed notice: its name, payload pane, live pane widths in stored order and the mode prefix.
        type Observation = (&'static str, Option<PaneKey>, Vec<u32>, u32);

        fn observe(
            server: crate::server::ServerBorrow<'_>,
            panes: &[PaneKey],
            mode_pane: PaneKey,
        ) -> (Vec<u32>, u32) {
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
            let prefix = crate::ui::mode::Modes::new(server.ui())
                .with_current(mode_pane, |context| context.prefix())
                .unwrap();
            (widths, prefix)
        }

        /// C `layout_fix_panes()` notifies inside its loop: each `pane-resized` follows that pane's mode
        /// resize, sees later panes at their old size, and every notice precedes `window-layout-changed`.
        #[test]
        fn pane_resized_fires_per_pane_in_stored_order_before_layout_changed() {
            // Given
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            crate::config::test_support::install_non_command_defaults(
                server
                    .mux()
                    .globals(),
            );
            let (window, left, right) = S::split_window(server, 81, 24);
            let third = crate::server::pane_create::add_pane(server, window, Some(right), 0, Default::default());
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
            let instance = U::ui_borrow::new_mode_instance(server.ui());
            let entry = server
                .mux()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(right)
                        .unwrap();
                    let mut entry = U::mode_entry::new(pane, None, RESIZING_MODE.descriptor(), instance);
                    let (state, _) = U::mode_state::new(TestMode::new(Some(Box::default())), false);
                    U::mode_entry::install_state(&mut entry, state);
                    U::mode_entry::finish_initialization(&mut entry);
                    entry
                });
            server
                .ui()
                .with_pane_ui_mut(right, |ui| U::pane_ui::insert_mode_entry(ui, 0, entry))
                .unwrap();
            let (before, prefix) = observe(server, &panes, right);
            let trace = Rc::new(RefCell::new(Vec::<Observation>::new()));
            for (event, label) in [
                (b"pane-resized".as_slice(), "pane-resized"),
                (b"window-layout-changed", "window-layout-changed"),
            ] {
                let trace = Rc::clone(&trace);
                let panes = panes.clone();
                Events::new(
                    server
                        .events()
                        .dispatch(),
                )
                .add_sink(
                    event,
                    probe::sink(move |context| {
                        let (widths, prefix) = observe(context.server(), &panes, right);
                        let pane = context
                            .data()
                            .pane_key(b"pane");
                        trace
                            .borrow_mut()
                            .push((label, pane, widths, prefix));
                    }),
                );
            }
            let input = crate::mux::test_support::custom::layout_wrap_body(
                b"81x24,0,0{26x24,0,0,27x24,27,0,26x24,55,0}",
                true,
            );

            // When
            crate::server::custom_layout::apply_custom_layout(server, window, &input).unwrap();

            // Then
            assert_eq!(before[..2], [40, 40]);
            assert_ne!(before[2], 26);
            let expected: Vec<Observation> = vec![
                ("pane-resized", Some(left), vec![26, 40, before[2]], prefix),
                ("pane-resized", Some(right), vec![26, 27, before[2]], 27),
                ("pane-resized", Some(third), vec![26, 27, 26], 27),
                ("window-layout-changed", None, vec![26, 27, 26], 27),
            ];
            assert_eq!(*trace.borrow(), expected);
        }
    }
}
