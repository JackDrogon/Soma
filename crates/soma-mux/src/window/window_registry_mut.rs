use std::mem;

use soma_kernel::model_key::{PaneKey, WindowKey};

use super::flags::PaneFlags;
use super::window::Window;
use crate::model_registry::ModelRegistry;

/// Window registration and pane-order commits within one exclusive registry borrow.
/// Does not retain owners or run reentrant effects; callers notify only after this view is released.
pub struct WindowRegistryMut<'a> {
    registry: &'a mut ModelRegistry,
}

impl<'a> WindowRegistryMut<'a> {
    /// Lends window commits for this exclusive registry borrow; reentrant effects must follow its release.
    pub fn new(registry: &'a mut ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    /// Owns, binds and publicly indexes a window with a freshly allocated ID.
    /// Ports the registration part of `window_create()`; starts with zero links/pins and no notifications.
    pub(crate) fn create_window(&mut self, window: Window) -> WindowKey {
        let id = self
            .registry
            .allocate_window_id();
        let key = self
            .registry
            .insert_window(window);
        self.registry
            .window_mut(key)
            .expect("new window disappeared")
            .bind(id, key);
        let _ = self
            .registry
            .index_window(key);
        key
    }

    /// Commits prepared history and selection, allocating the active rank and marking the pane changed.
    /// Ports the state commit in `window_set_active_pane()`; both keys must be live and related.
    /// Selection validation, focus, redraw and notifications are the caller's responsibility.
    pub(super) fn commit_active_pane(
        &mut self,
        window_key: WindowKey,
        pane_key: PaneKey,
        history: Vec<PaneKey>,
    ) {
        let window = self
            .registry
            .window_mut(window_key)
            .expect("selected window disappeared");
        window.set_active_key(Some(pane_key));
        *window.last_panes_mut() = history;
        let active_point = self
            .registry
            .allocate_active_point();
        let pane = self
            .registry
            .pane_mut(pane_key)
            .expect("selected pane disappeared");
        pane.set_active_point(active_point);
        pane.insert_flags(PaneFlags::CHANGED);
    }

    /// Removes a visited pane and clears `VISITED`, preserving unrelated flags.
    /// Port of `window_pane_stack_remove()`; searches indexed windows if a cross-window swap
    /// left the entry in an old owner's history. The pane must still be registered.
    pub(super) fn remove_pane_from_history(&mut self, history: &mut Vec<PaneKey>, key: PaneKey) {
        let pane = self
            .registry
            .pane(key)
            .expect("history pane disappeared");
        if !pane
            .flags()
            .contains(PaneFlags::VISITED)
        {
            return;
        }
        if history.contains(&key) {
            history.retain(|&candidate| candidate != key);
        } else {
            // A cross-window swap can change the parent before clearing the old history entry.
            let mut next = self
                .registry
                .first_window_key();
            while let Some(window_key) = next {
                let window = self
                    .registry
                    .window_mut(window_key)
                    .expect("indexed window disappeared");
                if window
                    .last_panes()
                    .contains(&key)
                {
                    window
                        .last_panes_mut()
                        .retain(|&candidate| candidate != key);
                    break;
                }
                let id = window.id();
                next = self
                    .registry
                    .next_window_key(id);
            }
        }
        self.registry
            .pane_mut(key)
            .expect("history pane disappeared")
            .remove_flags(PaneFlags::VISITED);
    }

    /// Moves a registered pane to the MRU head, removing its prior entry before setting `VISITED`.
    /// Port of `window_pane_stack_push()`; the supplied history is committed by the caller.
    pub(super) fn push_pane_history(&mut self, history: &mut Vec<PaneKey>, key: PaneKey) {
        self.remove_pane_from_history(history, key);
        history.insert(0, key);
        self.registry
            .pane_mut(key)
            .expect("history pane disappeared")
            .insert_flags(PaneFlags::VISITED);
    }

    /// Removes a registered pane's visit from a live window's history and commits the updated list.
    /// Uses the `window_pane_stack_remove()` rules without changing active selection or notifying.
    pub fn remove_pane_history(&mut self, window: WindowKey, pane: PaneKey) {
        let owner = self
            .registry
            .window_mut(window)
            .expect("history window disappeared");
        let mut history = mem::take(owner.last_panes_mut());
        self.remove_pane_from_history(&mut history, pane);
        *self
            .registry
            .window_mut(window)
            .expect("history window disappeared")
            .last_panes_mut() = history;
    }

    /// Places an existing stacking entry behind the other floats and before the first tiled pane.
    /// Ports the inactive floating-target restoration in `window_unzoom()`; scene invalidation is separate.
    pub fn move_floating_pane_back(&mut self, window: WindowKey, pane: PaneKey) {
        let owner = self
            .registry
            .window_storage(window)
            .expect("pane window disappeared");
        let mut index = 0;
        for candidate in owner.z_order_keys() {
            if candidate == pane {
                continue;
            }
            if !owner.pane_is_floating_with_hidden(
                self.registry
                    .pane(candidate)
                    .expect("ordered pane disappeared"),
            ) {
                break;
            }
            index += 1;
        }
        self.registry
            .window_mut(window)
            .expect("pane window disappeared")
            .move_pane_in_z_order(pane, index);
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::mux_id::WindowId;
    use soma_kernel::pane_id::PaneId;

    use super::*;
    use crate::test_fixtures;
    use crate::test_fixtures::{MuxFixture, window_empty};
    use crate::window::pane::Pane;
    use crate::window::pane_records_mut::PaneRecordsMut;

    mod registration {
        use soma_kernel::geometry::Size;

        use super::*;

        /// Given two windows and their panes, when registered, then keys bind to increasing public IDs.
        #[test]
        fn registration_binds_and_indexes_window_and_pane_identities() {
            use crate::emulator_settings;
            // Given
            let fixture = MuxFixture::bare();
            let size = Size {
                width: 80,
                height: 24,
            };
            for id in 0..2 {
                let window = test_fixtures::window(fixture.mux(), size);

                // When
                fixture
                    .mux()
                    .with_registry_mut(|registry| {
                        let window = WindowRegistryMut::new(registry).create_window(window);
                        let settings = emulator_settings::default_emulator_settings().window_defaults;
                        let pane = Pane::new(fixture.mux(), window, size.width, size.height, settings).0;
                        let pane = PaneRecordsMut::new(registry).create_pane(pane);

                        // Then
                        let owner = registry
                            .window(window)
                            .unwrap();
                        assert_eq!(owner.key(), Some(window), "window key for ID {id}");
                        assert_eq!(owner.id(), WindowId::new(id), "window ID allocation");
                        assert_eq!(registry.window_key_by_id(WindowId::new(id)), Some(window));
                        let owner = registry
                            .pane(pane)
                            .unwrap();
                        assert_eq!(owner.key(), Some(pane), "pane key for ID {id}");
                        assert_eq!(owner.id(), PaneId::new(id), "pane ID allocation");
                        assert_eq!(owner.window_key(), Some(window), "pane parent");
                        assert_eq!(registry.pane_key_by_id(PaneId::new(id)), Some(pane));
                    });
            }
        }
    }

    mod history {
        use super::*;

        /// Given a visited pane moved to another window, when its new history is updated, then the old entry clears.
        #[test]
        fn moving_between_windows_clears_the_old_history() {
            // Given
            let mut registry = ModelRegistry::new();
            let old_window = WindowRegistryMut::new(&mut registry).create_window(window_empty());
            let pane = PaneRecordsMut::new(&mut registry).create_pane(Pane::empty());
            registry
                .window_mut(old_window)
                .unwrap()
                .last_panes_mut()
                .push(pane);
            registry
                .pane_mut(pane)
                .unwrap()
                .insert_flags(PaneFlags::VISITED | PaneFlags::INPUTOFF);
            let mut new_history = Vec::new();

            // When
            WindowRegistryMut::new(&mut registry).push_pane_history(&mut new_history, pane);

            // Then
            assert_eq!(new_history, [pane], "new history for {pane:?}");
            assert!(
                registry
                    .window(old_window)
                    .unwrap()
                    .last_panes()
                    .is_empty(),
                "old history was cleared"
            );
            assert_eq!(
                registry
                    .pane(pane)
                    .unwrap()
                    .flags(),
                PaneFlags::VISITED | PaneFlags::INPUTOFF
            );
        }

        /// Given a visited pane already in history, when revisited and removed, then no duplicate or stale flag remains.
        #[test]
        fn revisiting_keeps_one_entry_and_removal_clears_only_visited() {
            // Given
            let mut registry = ModelRegistry::new();
            let pane = PaneRecordsMut::new(&mut registry).create_pane(Pane::empty());
            registry
                .pane_mut(pane)
                .unwrap()
                .insert_flags(PaneFlags::VISITED | PaneFlags::INPUTOFF);
            let mut history = vec![pane];

            // When / Then
            WindowRegistryMut::new(&mut registry).push_pane_history(&mut history, pane);
            assert_eq!(history, [pane], "revisiting {pane:?} must not duplicate it");
            WindowRegistryMut::new(&mut registry).remove_pane_from_history(&mut history, pane);
            assert!(history.is_empty(), "{pane:?} was removed");
            assert_eq!(
                registry
                    .pane(pane)
                    .unwrap()
                    .flags(),
                PaneFlags::INPUTOFF,
                "unrelated flags survive"
            );
        }
    }
}
