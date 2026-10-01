use super::*;
use crate::mux::model::ModelRegistry;

/// Window registration and pane-order commits within one exclusive registry borrow.
pub(crate) struct WindowRegistryMut<'a> {
    registry: &'a mut ModelRegistry,
}

impl<'a> WindowRegistryMut<'a> {
    pub(crate) fn new(registry: &'a mut ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    pub(crate) fn create_window(&mut self, mut window: Box<Window>) -> WindowKey {
        window.id = self
            .registry
            .allocate_window_id();
        let key = match self
            .registry
            .try_insert_window(window)
        {
            Ok(key) => key,
            Err(_) => crate::fatalx!("failed to register window"),
        };
        self.registry
            .window_mut(key)
            .expect("new window disappeared")
            .key = Some(key);
        let _ = self
            .registry
            .index_window(key);
        key
    }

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
        window.active = Some(pane_key);
        window.last_panes = history;
        let active_point = self
            .registry
            .allocate_active_point();
        let pane = self
            .registry
            .pane_mut(pane_key)
            .expect("selected pane disappeared");
        pane.active_point = active_point;
        pane.flags
            .insert(PaneFlags::CHANGED);
    }

    pub(super) fn remove_pane_from_history(&mut self, history: &mut Vec<PaneKey>, key: PaneKey) {
        let pane = self
            .registry
            .pane(key)
            .expect("history pane disappeared");
        if !pane
            .flags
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
                    .last_panes
                    .contains(&key)
                {
                    window
                        .last_panes
                        .retain(|&candidate| candidate != key);
                    break;
                }
                let id = window.id;
                next = self
                    .registry
                    .next_window_key(id);
            }
        }
        self.registry
            .pane_mut(key)
            .expect("history pane disappeared")
            .flags
            .remove(PaneFlags::VISITED);
    }

    pub(super) fn push_pane_history(&mut self, history: &mut Vec<PaneKey>, key: PaneKey) {
        self.remove_pane_from_history(history, key);
        history.insert(0, key);
        self.registry
            .pane_mut(key)
            .expect("history pane disappeared")
            .flags
            .insert(PaneFlags::VISITED);
    }

    pub(crate) fn remove_pane_history(&mut self, window: WindowKey, pane: PaneKey) {
        let owner = self
            .registry
            .window_mut(window)
            .expect("history window disappeared");
        let mut history = mem::take(&mut owner.last_panes);
        self.remove_pane_from_history(&mut history, pane);
        self.registry
            .window_mut(window)
            .expect("history window disappeared")
            .last_panes = history;
    }

    pub(crate) fn move_floating_pane_back(&mut self, window: WindowKey, pane: PaneKey) {
        let owner = self
            .registry
            .window_storage(window)
            .expect("pane window disappeared");
        let mut index = 0;
        for candidate in owner.z_order_keys() {
            if candidate == pane {
                continue;
            }
            if !owner.pane_is_floating(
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
    use super::*;

    mod history {
        use super::*;

        /// Given a visited pane moved to another window, when its new history is updated, then the old entry clears.
        #[test]
        fn moving_between_windows_clears_the_old_history() {
            // Given
            let mut registry = ModelRegistry::new();
            let old_window = WindowRegistryMut::new(&mut registry).create_window(Box::new(window_empty()));
            let pane = PaneRecordsMut::new(&mut registry).create_pane(Box::new(Pane::empty()));
            registry
                .window_mut(old_window)
                .unwrap()
                .last_panes
                .push(pane);
            registry
                .pane_mut(pane)
                .unwrap()
                .flags = PaneFlags::VISITED | PaneFlags::INPUTOFF;
            let mut new_history = Vec::new();

            // When
            WindowRegistryMut::new(&mut registry).push_pane_history(&mut new_history, pane);

            // Then
            assert_eq!(new_history, [pane], "new history for {pane:?}");
            assert!(
                registry
                    .window(old_window)
                    .unwrap()
                    .last_panes
                    .is_empty(),
                "old history was cleared"
            );
            assert_eq!(
                registry
                    .pane(pane)
                    .unwrap()
                    .flags,
                PaneFlags::VISITED | PaneFlags::INPUTOFF
            );
        }

        /// Given a visited pane already in history, when revisited and removed, then no duplicate or stale flag remains.
        #[test]
        fn revisiting_keeps_one_entry_and_removal_clears_only_visited() {
            // Given
            let mut registry = ModelRegistry::new();
            let pane = PaneRecordsMut::new(&mut registry).create_pane(Box::new(Pane::empty()));
            registry
                .pane_mut(pane)
                .unwrap()
                .flags = PaneFlags::VISITED | PaneFlags::INPUTOFF;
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
                    .flags,
                PaneFlags::INPUTOFF,
                "unrelated flags survive"
            );
        }
    }
}
