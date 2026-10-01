use super::*;

impl Pane {
    pub(super) fn floats_over_zoom(&self, layout: &LayoutTree) -> bool {
        self.flags
            .contains(PaneFlags::FLOATOVERZOOM)
            && self.is_floating(layout)
    }

    fn save_zoom_layout(&mut self) {
        self.saved_layout_cell = self.layout_cell;
        self.layout_cell = None;
    }

    fn restore_zoom_layout(&mut self) {
        self.layout_cell = self
            .saved_layout_cell
            .take();
        self.flags
            .remove(PaneFlags::ZOOMED);
    }
}

pub fn window_zoom(core: &CoreState, pane_key: PaneKey) -> bool {
    let selection = core.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("zoom pane disappeared");
        let window_key = pane
            .window_key()
            .expect("zoom pane has no window");
        let window = registry
            .window(window_key)
            .expect("zoom window disappeared");
        if window.flags & WINDOW_ZOOMED != 0
            || window
                .pane_keys()
                .count()
                == 1
        {
            return None;
        }
        let active = window.active_key();
        let active_allows_zoom = active.is_some_and(|key| {
            registry
                .pane(key)
                .expect("active pane disappeared")
                .floats_over_zoom(&window.layout)
        });
        Some((window_key, active != Some(pane_key) && !active_allows_zoom))
    });
    let Some((window_key, select)) = selection else {
        return false;
    };
    if select {
        window_set_active_pane(core, window_key, pane_key, true);
    }
    let panes = core.with_registry_mut(|registry| {
        registry
            .pane_mut(pane_key)
            .expect("zoom pane disappeared")
            .flags
            .insert(PaneFlags::ZOOMED);
        let window = registry
            .window_mut(window_key)
            .expect("zoom window disappeared");
        window.set_saved_layout_root(window.layout_root());
        let panes = window
            .pane_keys()
            .collect::<Vec<_>>();
        for &key in &panes {
            registry
                .pane_mut(key)
                .expect("ordered pane disappeared")
                .save_zoom_layout();
        }
        panes
    });
    layout_init(core, window_key, pane_key);
    for key in panes {
        let geometry = core.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("ordered pane disappeared");
            let window = registry
                .window_storage(window_key)
                .expect("zoom window disappeared");
            let saved = pane.saved_layout_cell()?;
            (key != pane_key
                && pane
                    .flags
                    .contains(PaneFlags::FLOATOVERZOOM)
                && window
                    .layout
                    .is_floating(saved))
            .then(|| {
                window
                    .layout
                    .geometry(saved)
            })
        });
        let Some(geometry) = geometry else {
            continue;
        };
        let cell = core.with_registry_mut(|registry| {
            let anchor = registry
                .pane(pane_key)
                .expect("zoom pane disappeared")
                .layout_cell();
            let window = registry
                .window_mut(window_key)
                .expect("zoom window disappeared");
            layout_floating_pane(window, anchor, geometry)
        });
        layout_assign_pane(core, window_key, cell, key, false);
    }
    let move_back = core.with_registry(|registry| {
        let window = registry
            .window_storage(window_key)
            .expect("zoom window disappeared");
        let pane = registry
            .pane(pane_key)
            .expect("zoom pane disappeared");
        let saved = pane
            .saved_layout_cell()
            .expect("zoomed pane must have a saved cell");
        window
            .layout
            .is_floating(saved)
    });
    if move_back {
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("zoom window disappeared");
            let back = window
                .z_order_keys()
                .count()
                - 1;
            window.move_pane_in_z_order(pane_key, back);
        });
    }
    core.with_registry_mut(|registry| {
        registry
            .window_mut(window_key)
            .expect("zoom window disappeared")
            .flags |= WINDOW_ZOOMED;
    });
    let notification = Notification::WindowZoomed(NotificationData::for_window(core, window_key));
    core.events()
        .fire(notification);
    let notification = Notification::WindowLayoutChanged(NotificationData::for_window(core, window_key));
    core.events()
        .fire(notification);
    core.with_registry_mut(|registry| {
        redraw_invalidate_scene(
            registry
                .window_mut(window_key)
                .expect("zoom window disappeared"),
        )
    });
    true
}

pub fn window_unzoom(core: &CoreState, window_key: WindowKey, notify: bool) -> bool {
    let zoomed = core.with_registry(|registry| {
        registry
            .window(window_key)
            .expect("zoom window disappeared")
            .flags
            & WINDOW_ZOOMED
            != 0
    });
    if !zoomed {
        return false;
    }
    let (panes, zoomed) = core.with_registry_mut(|registry| {
        let panes = registry
            .window_storage(window_key)
            .expect("zoom window disappeared")
            .pane_keys()
            .collect::<Vec<_>>();
        let mut zoomed = None;
        for &key in &panes {
            let pane = registry
                .pane(key)
                .expect("ordered pane disappeared");
            if pane
                .flags
                .contains(PaneFlags::ZOOMED)
            {
                zoomed = Some(key);
            } else if pane
                .flags
                .contains(PaneFlags::FLOATOVERZOOM)
                && let (Some(saved), Some(current)) = (pane.saved_layout_cell(), pane.layout_cell())
            {
                let window = registry
                    .window_mut(window_key)
                    .expect("zoom window disappeared");
                let geometry = window
                    .layout
                    .geometry(current);
                let floating_geometry = window
                    .layout
                    .floating_geometry(current);
                window
                    .layout
                    .set_geometry(saved, geometry);
                window
                    .layout
                    .set_floating_geometry(saved, floating_geometry);
            }
        }
        registry
            .window_mut(window_key)
            .expect("zoom window disappeared")
            .flags &= !WINDOW_ZOOMED;
        (panes, zoomed)
    });
    let detached_panes = core.with_registry_mut(|registry| {
        registry
            .window_mut(window_key)
            .expect("zoom window disappeared")
            .remove_layout(false)
    });
    LayoutTree::clear_pane_cells(core, &detached_panes);
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("zoom window disappeared");
        window.restore_zoom_layout_root();
        for key in panes {
            registry
                .pane_mut(key)
                .expect("ordered pane disappeared")
                .restore_zoom_layout();
        }
    });
    if let Some(zoomed) = zoomed {
        let (floating, active) = core.with_registry(|registry| {
            let window = registry
                .window_storage(window_key)
                .expect("zoom window disappeared");
            let pane = registry
                .pane(zoomed)
                .expect("zoom pane disappeared");
            (pane.is_floating(&window.layout), window.active_key() == Some(zoomed))
        });
        if floating && active {
            core.with_registry_mut(|registry| {
                registry
                    .window_mut(window_key)
                    .expect("zoom window disappeared")
                    .move_pane_in_z_order(zoomed, 0);
            });
        } else if floating {
            core.with_registry_mut(|registry| {
                WindowRegistryMut::new(registry).move_floating_pane_back(window_key, zoomed);
            });
        }
    }
    layout_fix_panes(core, window_key, None);
    if notify {
        let notification = Notification::WindowUnzoomed(NotificationData::for_window(core, window_key));
        core.events()
            .fire(notification);
        let notification = Notification::WindowLayoutChanged(NotificationData::for_window(core, window_key));
        core.events()
            .fire(notification);
    }
    core.with_registry_mut(|registry| {
        redraw_invalidate_scene(
            registry
                .window_mut(window_key)
                .expect("zoom window disappeared"),
        )
    });
    true
}

pub(crate) fn window_zoomed_pane(core: &CoreState, key: WindowKey) -> Option<PaneKey> {
    core.with_registry(|registry| {
        let window = registry
            .window_storage(key)
            .expect("zoom window disappeared");
        window.zoomed_pane(registry)
    })
}

pub(crate) fn window_active_pane_is_over_zoom(core: &CoreState, key: WindowKey) -> bool {
    core.with_registry(|registry| {
        let window = registry
            .window_storage(key)
            .expect("zoom window disappeared");
        window.active_pane_is_over_zoom(registry)
    })
}

pub fn window_push_zoom(core: &CoreState, window_key: WindowKey, always: bool, flag: bool) -> bool {
    core.with_registry_mut(|registry| {
        let window = registry
            .window(window_key)
            .expect("zoom window disappeared");
        let target = window.zoomed_pane(registry);
        crate::log_debug!(
            "window_push_zoom: @{} {}",
            window
                .id
                .get(),
            i32::from(flag && window.flags & WINDOW_ZOOMED != 0)
        );
        registry
            .window_mut(window_key)
            .expect("zoom window disappeared")
            .push_zoom_target(always, flag, target);
    });
    window_unzoom(core, window_key, true)
}

pub fn window_pop_zoom(core: &CoreState, window_key: WindowKey) -> bool {
    let target = core.with_registry_mut(|registry| {
        let window = registry
            .window(window_key)
            .expect("zoom window disappeared");
        crate::log_debug!(
            "window_pop_zoom: @{} {}",
            window
                .id
                .get(),
            i32::from(window.flags & WINDOW_WASZOOMED != 0)
        );
        if window.flags & WINDOW_WASZOOMED == 0 {
            return None;
        }
        let mut target = window.was_zoomed_key();
        if let Some(active) = window.active_key() {
            let pane = registry
                .pane(active)
                .expect("active pane disappeared");
            if !pane.floats_over_zoom(&window.layout) {
                target = Some(active);
            }
        }
        if target.is_none_or(|key| {
            !window.has_pane(key)
                || registry
                    .pane(key)
                    .is_none()
        }) {
            target = window.active_key();
        }
        let window = registry
            .window_mut(window_key)
            .expect("zoom window disappeared");
        window.flags &= !WINDOW_WASZOOMED;
        window.was_zoomed = None;
        target
    });
    match target {
        Some(target) => window_zoom(core, target),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod saved_layout {
        use super::*;

        /// Given a pane with a layout cell, when zoomed then unzoomed, then its cell and other flags survive.
        #[test]
        fn a_zoom_round_trip_restores_the_cell_and_preserves_other_flags() {
            // Given
            let mut layout = LayoutTree::default();
            let cell = layout.create(None);
            let mut pane = Pane::empty();
            pane.layout_cell = Some(cell);
            pane.flags = PaneFlags::ZOOMED | PaneFlags::INPUTOFF;

            // When
            pane.save_zoom_layout();
            assert_eq!(pane.layout_cell(), None);
            assert_eq!(pane.saved_layout_cell(), Some(cell));
            pane.restore_zoom_layout();

            // Then
            assert_eq!(pane.layout_cell(), Some(cell));
            assert_eq!(pane.saved_layout_cell(), None);
            assert_eq!(pane.flags, PaneFlags::INPUTOFF);
        }

        /// Given a saved layout root, when the snapshot is cleared, then the live layout is untouched.
        #[test]
        fn clearing_the_snapshot_preserves_the_live_root() {
            // Given
            let mut window = window_empty();
            let saved = window
                .layout
                .create(None);
            let live = window
                .layout
                .create(None);
            window.set_layout_root(Some(live));
            window.set_saved_layout_root(Some(saved));
            assert_eq!(window.saved_layout_root(), Some(saved), "saved root {saved:?}");

            // When
            window.set_saved_layout_root(None);

            // Then
            assert_eq!(window.saved_layout_root(), None, "the snapshot has been cleared");
            assert_eq!(window.layout_root(), Some(live), "live root {live:?} is untouched");
        }
    }

    mod saved_target {
        use super::*;
        use crate::runtime::slots::GenerationalKey;

        /// Given a zoomed window, when preservation is disabled, then its saved target and flag are cleared.
        #[test]
        fn disabling_preservation_clears_the_target() {
            // Given
            let mut window = window_empty();
            let key = PaneKey::from_parts(1, 1).unwrap();
            window.flags = WINDOW_ZOOMED | WINDOW_ACTIVITY;
            window.push_zoom_target(false, true, Some(key));
            assert_eq!(window.was_zoomed_key(), Some(key), "saved zoom target");

            // When
            window.push_zoom_target(true, false, Some(key));

            // Then
            assert_eq!(window.was_zoomed_key(), None, "discarded zoom target");
            assert_eq!(window.flags, WINDOW_ZOOMED | WINDOW_ACTIVITY, "unrelated flags stay set");
        }

        /// Given an unzoomed window, when always-preserve is requested, then it records the target for pop.
        #[test]
        fn always_preserve_records_an_unzoomed_target() {
            // Given
            let mut window = window_empty();
            let key = PaneKey::from_parts(1, 1).unwrap();

            // When
            window.push_zoom_target(true, true, Some(key));

            // Then
            assert_eq!(window.was_zoomed_key(), Some(key), "target for later pop");
            assert_eq!(window.flags, WINDOW_WASZOOMED, "only the restore flag is set");
        }
    }

    #[test]
    fn pane_zoom_layout_is_saved_and_restored_without_losing_other_flags() {
        let mut layout = LayoutTree::default();
        let cell = layout.create(None);
        let mut pane = Pane::empty();
        pane.layout_cell = Some(cell);
        pane.flags
            .insert(PaneFlags::ZOOMED | PaneFlags::FLOATOVERZOOM);
        pane.save_zoom_layout();
        assert_eq!(pane.layout_cell, None);
        assert_eq!(pane.saved_layout_cell, Some(cell));
        pane.restore_zoom_layout();
        assert_eq!(pane.layout_cell, Some(cell));
        assert_eq!(pane.saved_layout_cell, None);
        assert!(
            !pane
                .flags
                .contains(PaneFlags::ZOOMED)
        );
        assert!(
            pane.flags
                .contains(PaneFlags::FLOATOVERZOOM)
        );
    }
}
