//! Composition-root pane companion lifecycle tests.

#[cfg(test)]
mod tests {
    use crate::app::core::CoreState;
    use crate::app::core::test_support::test_core;
    use crate::emulator::test_support::pane_screens::{cached_window_cell, sync_deadline_order};
    use crate::format::test_support::format_borrow;
    use crate::kernel::colour::Colour;
    use crate::kernel::model_key::PaneKey;
    use crate::kernel::slots::Key;
    use crate::kernel::theme::ClientTheme;
    use crate::mux::test_support::{model_registry, pane, panes};
    use crate::mux::window::Panes;
    use crate::runtime::DeadlineDispatchOrder;
    use crate::ui::pane::PaneUi;
    use crate::ui::test_support as U;

    /// Externally issued generations select one record; stale retirement never removes a live one.
    #[test]
    fn registration_access_and_retirement_round_trip() {
        let core = CoreState::new();
        let ui = core.ui_borrow();
        let key = PaneKey::from_parts(1, 1).unwrap();
        let next = PaneKey::from_parts(1, 2).unwrap();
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
        assert_eq!(ui.with_pane_ui(key, U::pane_ui::last_theme), Some(ClientTheme::THEME_DARK));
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
        assert_eq!(ui.with_pane_ui(next, U::pane_ui::last_theme), Some(ClientTheme::THEME_UNKNOWN));
        assert_eq!(ui.with_pane_ui(key, |_| ()), None);
    }

    /// Retirement ends its exclusive borrow and permits immediate registration in the same slot.
    #[test]
    fn retired_slot_can_be_registered_immediately() {
        let core = CoreState::new();
        let ui = core.ui_borrow();
        let key = PaneKey::from_parts(1, 1).unwrap();
        assert!(std::mem::needs_drop::<PaneUi>());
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

    /// A retired prompt's captures may re-enter both stores after its presentation record is removed.
    /// Retiring drops the prompt bare, so `on_free` (run only by explicit release) does not run.
    #[test]
    fn retired_prompt_cleanup_runs_after_ui_and_registry_borrows_end() {
        use crate::kernel::geometry::Size;
        use crate::ui::prompt::options::PromptOptions;
        use crate::ui::prompt::{Prompt, PromptKind};
        use std::cell::Cell;
        use std::rc::Rc;
        use std::sync::Arc;

        let core = test_core();
        let ui = core.ui_borrow();
        let key = crate::app::test_support::pane(&core, Size::default());
        let freed = Rc::new(Cell::new(false));
        let seen = Rc::clone(&freed);
        let cleanup = Arc::downgrade(&core.shared_state());
        let callbacks = crate::app::test_support::prompt_release_witness(move || {
            let core = cleanup
                .upgrade()
                .unwrap();
            assert_eq!(
                core.ui_borrow()
                    .with_pane_ui(key, |_| ()),
                None
            );
            assert_eq!(
                core.ui_borrow()
                    .with_pane_ui_mut(key, |_| ()),
                None
            );
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    assert!(
                        registry
                            .pane_mut(key)
                            .is_some()
                    )
                });
            seen.set(true);
        });
        let prompt = Prompt::new(
            ui.prompt(),
            PromptOptions {
                continuation: Some(callbacks),
                ..Default::default()
            },
        );
        let replaced = ui
            .with_pane_ui_mut(key, |ui| {
                U::pane_ui::install_prompt(ui, prompt, Rc::new(U::pane_prompt::new(None, PromptKind::default())))
            })
            .unwrap();
        assert!(replaced.is_none());
        drop(
            ui.panes()
                .take(key),
        );
        assert!(freed.get());
    }

    #[test]
    fn unregistered_fixtures_keep_empty_pane_projections() {
        let core = CoreState::new();
        let ui = core.ui_borrow();
        let mux = core.mux_borrow();
        let formats = core.format_borrow();
        let key = PaneKey::from_parts(1, 1).unwrap();
        assert_eq!(
            mux.with_registry(|registry| registry
                .pane(key)
                .and_then(pane::scrollbar_deadline_order)),
            None
        );
        assert_eq!(formats.pane_mode_facts(key), None);
        assert!(!ui.pane_mode_active(key));
        assert_eq!(
            core.server_borrow()
                .visible_screens()
                .read(key, |_| ()),
            None
        );
        assert_eq!(format_borrow::pane_mode_summary(formats, key), None);
        assert_eq!(
            mux.with_registry(|registry| registry
                .pane(key)
                .map(|pane| pane.scrollbar_facts())),
            None
        );
        assert_eq!(
            ui.with_pane_ui(key, |ui| U::pane_ui::border_range(ui, 0))
                .flatten(),
            None
        );
        assert_eq!(
            mux.screens()
                .window_styles(key),
            [(crate::kernel::cell::Cell::ZEROED, 0); 2]
        );
        assert!(!panes::set_scrollbar_visible(&Panes::new(mux), key, true));
        Panes::new(mux).set_scrollbar_hover(key, true);
        ui.with_pane_ui_mut(key, |ui| ui.set_last_theme(ClientTheme::THEME_DARK));
        assert!(
            !ui.with_pane_ui(key, |ui| ui.has_prompt())
                .unwrap_or(false)
        );
        crate::server::pane_prompt::clear_prompt(core.server_borrow(), key);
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
        use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
        let core = test_core();
        let key = crate::app::test_support::pane(&core, Default::default());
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
        screens.with_pane(key, |screens| {
            assert_eq!(cached_window_cell(screens, false), (cell, 12));
        });
    }

    /// Production creation keeps resize/sync/scrollbar ranks adjacent; removal retires before slot reuse.
    #[test]
    fn creation_pairs_deadline_order_and_reclamation() {
        let core = test_core();
        let mux = core.mux_borrow();
        crate::config::test_support::install_non_command_defaults(
            core.mux_borrow()
                .globals(),
        );
        let window = crate::server::window_lifecycle::create_window(core.server_borrow(), 80, 24, 0, 0);
        let key =
            crate::server::pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
        mux.with_registry_and_pane_process(|_, processes| {
            let io = processes
                .get(key)
                .unwrap()
                .io();
            assert_eq!(io.resize_deadline_order(), DeadlineDispatchOrder::new(4));
            assert_eq!(
                mux.screens()
                    .with_pane(key, sync_deadline_order)
                    .unwrap(),
                DeadlineDispatchOrder::new(5)
            );
        });
        assert_eq!(
            mux.with_registry(|registry| pane::scrollbar_deadline_order(
                registry
                    .pane(key)
                    .unwrap()
            )),
            DeadlineDispatchOrder::new(6)
        );
        assert_eq!(
            mux.deadlines()
                .new_deadline_order(),
            DeadlineDispatchOrder::new(7).unwrap()
        );
        mux.with_registry_mut(|registry| {
            model_registry::detach_pane_index(registry, key);
            registry
                .window_mut(window)
                .unwrap()
                .remove_pane_order(key);
            assert_eq!(model_registry::unpin_pane(registry, key), Ok(0));
        });
        crate::server::window_lifecycle::reclaim_pane(core.server_borrow(), key);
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
        let next =
            crate::server::pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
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
                .with_pane_ui(next, U::pane_ui::last_theme),
            Some(ClientTheme::THEME_UNKNOWN)
        );
    }

    #[cfg(debug_assertions)]
    mod nested_access {
        use super::CoreState;
        use crate::kernel::model_key::PaneKey;
        use std::panic::{AssertUnwindSafe, catch_unwind};

        #[test]
        fn shared_and_mutable_access_reject_nested_borrows() {
            let core = CoreState::new();
            let ui = core.ui_borrow();
            let key = PaneKey::from_parts(1, 1).unwrap();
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
