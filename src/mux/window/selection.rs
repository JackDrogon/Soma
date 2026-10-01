use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CoordinateTarget {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

pub fn window_set_active_pane(core: &CoreState, window_key: WindowKey, pane_key: PaneKey, notify: bool) -> bool {
    let selection = core.with_registry(|registry| {
        let window = registry
            .window(window_key)
            .expect("selected window disappeared");
        let pane = registry
            .pane(pane_key)
            .expect("selected pane disappeared");
        crate::log_debug!(
            "window_set_active_pane: pane %{}",
            pane.id
                .get()
        );
        window
            .allows_selection(pane_key)
            .then_some(window.flags & WINDOW_ZOOMED != 0 && !pane.is_visible(window))
    });
    let Some(unzoom) = selection else { return false };
    if unzoom {
        window_unzoom(core, window_key, true);
    }
    let previous_key = core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("selected window disappeared");
        let previous_key = window.active_key();
        let mut history = mem::take(&mut window.last_panes);
        let mut windows = WindowRegistryMut::new(registry);
        windows.remove_pane_from_history(&mut history, pane_key);
        if let Some(previous) = previous_key {
            windows.push_pane_history(&mut history, previous);
        }
        windows.commit_active_pane(window_key, pane_key, history);
        previous_key
    });
    if core
        .options(OptionOwner::Global)
        .number(b"focus-events")
        != 0
    {
        window_pane_update_focus(core, previous_key);
        window_pane_update_focus(core, Some(pane_key));
    }
    core.windows()
        .update_offset(window_key);
    crate::app::server_actions::ServerActions::new(core).redraw_window(window_key);
    if notify {
        window_fire_pane_changed(core, window_key, pane_key, previous_key);
    }
    true
}

pub(crate) fn window_find_string(core: &CoreState, window: WindowKey, value: &[u8]) -> Option<PaneKey> {
    let value = crate::platform::bytes::c_string_bytes(value);
    const TARGETS: [(&[u8], CoordinateTarget); 8] = [
        (b"top".as_slice(), CoordinateTarget::Top),
        (b"bottom".as_slice(), CoordinateTarget::Bottom),
        (b"left".as_slice(), CoordinateTarget::Left),
        (b"right".as_slice(), CoordinateTarget::Right),
        (b"top-left".as_slice(), CoordinateTarget::TopLeft),
        (b"top-right".as_slice(), CoordinateTarget::TopRight),
        (b"bottom-left".as_slice(), CoordinateTarget::BottomLeft),
        (b"bottom-right".as_slice(), CoordinateTarget::BottomRight),
    ];
    let (_, target) = TARGETS
        .iter()
        .find(|(name, _)| value.eq_ignore_ascii_case(name))?;
    let status = core.window_pane_status(window);
    let (x, y) = core.with_registry(|registry| {
        registry
            .window_storage(window)
            .expect("target window is live")
            .target_coordinates(*target, status)
    });
    core.windows()
        .pane_at(window, x, y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::slots::GenerationalKey;

    mod named_targets {
        use super::*;

        /// A split with initialized pane screens so the real layout-fix phase can resize them safely.
        fn split_with_screens(core: &CoreState) -> (WindowKey, PaneKey, PaneKey) {
            let (window, left, right) = crate::mux::layout::test_support::split_window(core, 81, 24);
            core.global_options()
                .borrow_mut()
                .set_default(core, crate::config::options::OptionDef::find(b"extended-keys").unwrap());
            for key in [left, right] {
                let mut screen = Screen::default();
                screen.init(core, 40, 24, 0);
                core.with_registry_mut(|registry| {
                    *registry
                        .pane_mut(key)
                        .unwrap()
                        .base_mut() = screen
                });
            }
            layout_fix_panes(core, window, None);
            (window, left, right)
        }

        /// Given a horizontal split, when named coordinates are resolved, then pane keys follow screen geometry.
        #[test]
        fn named_targets_hit_panes_by_key() {
            // Given
            let core = crate::app::core::test_core();
            let (window, left, right) = split_with_screens(&core);

            // When / Then
            assert_eq!(window_find_string(&core, window, b"top-right"), Some(right));
            assert_eq!(window_find_string(&core, window, b"left"), Some(left));
            assert_eq!(window_find_string(&core, window, b"middle"), None);
            assert_eq!(window_find_string(&core, window, b"TOP-RIGHT\0ignored"), Some(right));
        }

        /// Given a modal pane, when coordinates hit another pane, then the modal pane keeps exclusive selection.
        #[test]
        fn modal_panes_reject_hits_on_other_panes() {
            // Given
            let core = crate::app::core::test_core();
            let (window, left, _) = split_with_screens(&core);
            core.with_registry_mut(|registry| {
                registry
                    .window_mut(window)
                    .unwrap()
                    .modal = Some(left)
            });

            // When / Then
            assert_eq!(
                core.windows()
                    .pane_at(window, 0, 0),
                Some(left)
            );
            assert_eq!(
                core.windows()
                    .pane_at(window, 80, 0),
                None
            );
        }
    }

    #[test]
    fn coordinate_targets_respect_status_rows_and_the_one_row_bottom_sentinel() {
        let mut window = window_empty();
        window.sx = 80;
        window.sy = 24;
        assert_eq!(window.target_coordinates(CoordinateTarget::TopLeft, PaneStatus::Top), (0, 1));
        assert_eq!(window.target_coordinates(CoordinateTarget::BottomRight, PaneStatus::Bottom), (79, 22));
        assert_eq!(window.target_coordinates(CoordinateTarget::Left, PaneStatus::Off), (0, 12));
        window.sy = 1;
        assert_eq!(window.target_coordinates(CoordinateTarget::Bottom, PaneStatus::Bottom), (40, u32::MAX));
    }

    #[test]
    fn modal_selection_and_unchanged_active_panes_are_rejected() {
        let first = PaneKey::from_parts(1, 1).unwrap();
        let second = PaneKey::from_parts(2, 1).unwrap();
        let mut window = window_empty();
        window.active = Some(first);
        assert!(!window.allows_selection(first));
        assert!(window.allows_selection(second));
        window.modal = Some(first);
        assert!(!window.allows_selection(second));
        window.modal = Some(second);
        assert!(window.allows_selection(second));
    }
}
