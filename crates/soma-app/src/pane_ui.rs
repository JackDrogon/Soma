//! Composition-root pane companion lifecycle tests.

#[cfg(test)]
mod tests {
    use soma_kernel::colour::colour::Colour;
    use soma_kernel::model_key::PaneKey;
    use soma_kernel::theme::ClientTheme;
    use soma_mux::mux_effects::MuxEffects;
    use soma_mux::window::panes::Panes;
    use soma_ui::pane::pane_ui::PaneUi;

    use crate::core::CoreState;
    use crate::core::test_support::test_core;
    use crate::test_fixtures;

    /// Externally issued generations select one record; stale retirement never removes a live one.
    #[test]
    fn registration_access_and_retirement_round_trip() {
        let core = CoreState::new();
        let ui = core.ui_borrow();
        let key: PaneKey = test_fixtures::issued_key(1, 1);
        let next: PaneKey = test_fixtures::issued_key(1, 2);
        assert_eq!(ui.with_pane_ui(key, |_| ()), None);
        assert_eq!(ui.with_pane_ui_mut(key, |_| ()), None);
        ui.panes()
            .register(key);
        assert_eq!(ui.with_pane_ui(key, |_| ()), Some(()));
        assert_eq!(
            ui.with_pane_ui_mut(key, |ui| ui.replace_last_theme(ClientTheme::THEME_UNKNOWN)),
            Some(false)
        );
        assert_eq!(ui.with_pane_ui_mut(key, |ui| ui.replace_last_theme(ClientTheme::THEME_LIGHT)), Some(true));
        assert_eq!(ui.with_pane_ui_mut(key, |ui| ui.replace_last_theme(ClientTheme::THEME_LIGHT)), Some(false));
        ui.with_pane_ui_mut(key, |ui| ui.set_last_theme(ClientTheme::THEME_DARK));
        assert_eq!(ui.with_pane_ui_mut(key, |ui| ui.replace_last_theme(ClientTheme::THEME_DARK)), Some(false));
        assert_eq!(ui.with_pane_ui(next, |_| ()), None);
        assert_eq!(ui.with_pane_ui_mut(next, |_| ()), None);
        drop(
            ui.panes()
                .take(next),
        );
        assert_eq!(ui.with_pane_ui(key, |_| ()), Some(()));
        drop(
            ui.panes()
                .take(key),
        );
        assert_eq!(ui.with_pane_ui(key, |_| ()), None);
        assert_eq!(ui.with_pane_ui_mut(key, |_| ()), None);
        ui.panes()
            .register(next);
        assert_eq!(
            ui.with_pane_ui_mut(next, |ui| ui.replace_last_theme(ClientTheme::THEME_UNKNOWN)),
            Some(false)
        );
        assert_eq!(ui.with_pane_ui(key, |_| ()), None);
    }

    /// Retirement ends its exclusive borrow and permits immediate registration in the same slot.
    #[test]
    fn retired_slot_can_be_registered_immediately() {
        use std::mem;
        let core = CoreState::new();
        let ui = core.ui_borrow();
        let key: PaneKey = test_fixtures::issued_key(1, 1);
        assert!(mem::needs_drop::<PaneUi>());
        ui.panes()
            .register(key);
        drop(
            ui.panes()
                .take(key),
        );
        let panes = ui.panes();
        assert!(
            panes
                .records()
                .try_borrow_mut()
                .is_ok()
        );
        ui.panes()
            .register(key);
        assert_eq!(ui.with_pane_ui(key, |ui| ui.control_colours()), Some((None, None)));
    }

    #[test]
    fn unregistered_fixtures_keep_empty_pane_projections() {
        use soma_kernel::cell;
        use soma_server::pane_prompt;
        let core = CoreState::new();
        let ui = core.ui_borrow();
        let mux = core.mux_borrow();
        let formats = core.format_borrow();
        let key: PaneKey = test_fixtures::issued_key(1, 1);
        assert_eq!(formats.pane_mode_facts(key), None);
        assert!(!ui.pane_mode_active(key));
        assert_eq!(
            core.server_borrow()
                .visible_screens()
                .read(key, |_| ()),
            None
        );
        assert_eq!(
            mux.with_registry(|registry| registry
                .pane(key)
                .map(|pane| pane.scrollbar_facts())),
            None
        );
        assert_eq!(ui.with_pane_ui(key, |_| ()), None);
        assert_eq!(
            mux.screens()
                .window_styles(key),
            [(cell::Cell::ZEROED, 0); 2]
        );
        let mut effects = MuxEffects::default();
        Panes::new(mux).hide_scrollbar(key, &mut effects);
        assert_eq!(
            effects
                .drain()
                .count(),
            0
        );
        Panes::new(mux).set_scrollbar_hover(key, true);
        ui.with_pane_ui_mut(key, |ui| ui.set_last_theme(ClientTheme::THEME_DARK));
        assert!(
            !ui.with_pane_ui(key, |ui| ui.has_prompt())
                .unwrap_or(false)
        );
        pane_prompt::clear_prompt(core.server_borrow(), key);
        assert_eq!(
            ui.with_pane_ui(key, |ui| ui.prompt_column())
                .unwrap_or(0),
            0
        );
        let access = formats.presentation();
        let mut calls = 0;
        access.with_pane_search(key, &mut |text, regex| {
            calls += 1;
            assert_eq!((text.is_none(), regex), (true, false));
        });
        assert_eq!(calls, 1);
        drop(
            ui.panes()
                .take(key),
        );
        assert_eq!(ui.with_pane_ui(key, |_| ()), None);
    }

    /// Model and terminal consumers share screen caches; base publications preserve dim.
    #[test]
    fn style_ports_share_cells_and_keep_intermediate_dims() {
        use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};

        let core = test_core();
        let key = test_fixtures::pane(&core, Default::default());
        let screens = core
            .mux_borrow()
            .screens();
        let cell = Cell {
            foreground: Colour::Palette(2),
            ..GRID_DEFAULT_CELL
        };
        screens.set_window_style(key, true, cell, 37);
        screens.set_window_cell(key, true, GRID_DEFAULT_CELL);
        assert_eq!(screens.window_styles(key), [(Cell::ZEROED, 0), (GRID_DEFAULT_CELL, 37)]);
        screens.set_window_style(key, false, cell, 12);
        assert_eq!(screens.window_styles(key), [(cell, 12), (GRID_DEFAULT_CELL, 37)]);
        assert_eq!(screens.window_styles(key)[0], (cell, 12));
    }

    /// Production creation allocates the pane deadlines; removal retires companions before slot reuse.
    #[test]
    fn creation_pairs_deadline_order_and_reclamation() {
        use soma_mux::window::windows::Windows;
        use soma_runtime::deadlines::DeadlineDispatchOrder;
        use soma_server::{pane_create, window_lifecycle};
        use soma_slots::key::Key;

        let core = test_core();
        let mux = core.mux_borrow();
        test_fixtures::install_non_command_defaults(
            core.mux_borrow()
                .globals(),
        );
        let window = window_lifecycle::create_window(core.server_borrow(), 80, 24, 0, 0);
        let key = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
        mux.with_registry_and_pane_process(|_, processes| {
            let io = processes
                .get(key)
                .unwrap()
                .io();
            assert_eq!(io.resize_deadline_order(), DeadlineDispatchOrder::new(4));
        });
        assert_eq!(
            mux.deadlines()
                .new_deadline_order(),
            DeadlineDispatchOrder::new(7).unwrap()
        );
        let panes = Panes::new(mux);
        panes.detach_destroyed_pane(key);
        Windows::new(mux).remove_pane_order(window, key);
        panes.finish_pane_destroy(key);
        window_lifecycle::reclaim_pane(core.server_borrow(), key);
        assert_eq!(
            core.ui_borrow()
                .with_pane_ui(key, |_| ()),
            None
        );
        mux.with_registry(|registry| {
            assert!(
                registry
                    .pane(key)
                    .is_none()
            )
        });
        let next = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
        assert_eq!(
            next.data()
                .slot(),
            key.data()
                .slot()
        );
        assert_ne!(
            next.data()
                .generation(),
            key.data()
                .generation()
        );
        assert_eq!(
            core.ui_borrow()
                .with_pane_ui_mut(next, |ui| ui.replace_last_theme(ClientTheme::THEME_UNKNOWN)),
            Some(false)
        );
    }

    #[cfg(debug_assertions)]
    mod nested_access {
        use std::panic::{AssertUnwindSafe, catch_unwind};

        use soma_kernel::model_key::PaneKey;

        use super::CoreState;
        use crate::test_fixtures;

        #[test]
        fn shared_and_mutable_access_reject_nested_borrows() {
            let core = CoreState::new();
            let ui = core.ui_borrow();
            let key: PaneKey = test_fixtures::issued_key(1, 1);
            ui.panes()
                .register(key);
            assert!(
                catch_unwind(AssertUnwindSafe(|| { ui.with_pane_ui(key, |_| ui.with_pane_ui(key, |_| ())) }))
                    .is_err()
            );
            assert!(
                catch_unwind(AssertUnwindSafe(|| {
                    ui.with_pane_ui(key, |_| ui.with_pane_ui_mut(key, |_| ()))
                }))
                .is_err()
            );
            assert!(
                catch_unwind(AssertUnwindSafe(|| {
                    ui.with_pane_ui_mut(key, |_| ui.with_pane_ui(key, |_| ()))
                }))
                .is_err()
            );
            assert!(
                catch_unwind(AssertUnwindSafe(|| {
                    ui.with_pane_ui_mut(key, |_| ui.with_pane_ui_mut(key, |_| ()))
                }))
                .is_err()
            );
        }
    }
}
