use super::*;
use crate::mux::model::ModelRegistry;
use crate::mux::spawn::SpawnFlags;

/// Pane identity, membership and lifecycle commits under an exclusive registry borrow.
pub(super) struct PaneRecordsMut<'a> {
    registry: &'a mut ModelRegistry,
}

impl<'a> PaneRecordsMut<'a> {
    pub(super) fn new(registry: &'a mut ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    pub(super) fn create_pane(&mut self, pane: Box<Pane>) -> PaneKey {
        let registry = &mut *self.registry;
        let id = registry.allocate_pane_id();
        let key = registry.insert_pane(pane);
        registry
            .pane_mut(key)
            .expect("new pane disappeared")
            .bind(id, key);
        let _ = registry.index_pane(key);
        key
    }

    pub(super) fn insert_pane_order(
        &mut self,
        window: WindowKey,
        pane: PaneKey,
        other: Option<PaneKey>,
        flags: SpawnFlags,
    ) {
        let registry = &mut *self.registry;
        let pane_id = registry
            .pane(pane)
            .expect("new pane disappeared")
            .id();
        let window = registry
            .window_mut(window)
            .expect("pane parent disappeared");
        let is_before = flags.contains(SpawnFlags::BEFORE);
        let index = if window
            .panes()
            .is_empty()
        {
            crate::log_debug!(
                "window_add_pane: @{} at start",
                window
                    .id()
                    .get()
            );
            0
        } else {
            crate::log_debug!(
                "window_add_pane: @{} {} %{}",
                window
                    .id()
                    .get(),
                if is_before { "before" } else { "after" },
                pane_id.get()
            );
            if flags.contains(SpawnFlags::FULLSIZE) {
                if is_before {
                    0
                } else {
                    window
                        .panes()
                        .len()
                }
            } else if !is_before && flags.contains(SpawnFlags::FLOATING) {
                window
                    .panes()
                    .len()
            } else {
                let other = other.expect("new pane has no neighbor");
                let index = window
                    .panes()
                    .iter()
                    .position(|&key| key == other)
                    .expect("pane not in window");
                index + usize::from(!is_before)
            }
        };
        let z_index = if !flags.contains(SpawnFlags::FLOATING) {
            window
                .z_order()
                .len()
        } else {
            match window.modal_key() {
                Some(modal) => {
                    window
                        .z_order()
                        .iter()
                        .position(|&key| key == modal)
                        .expect("modal pane not in z order")
                        + 1
                }
                None => 0,
            }
        };
        window.insert_pane_at(index, z_index, pane);
    }

    pub(super) fn lose_pane(
        &mut self,
        window: WindowKey,
        pane: PaneKey,
        previous: Option<PaneKey>,
        next: Option<PaneKey>,
    ) -> Option<PaneKey> {
        let registry = &mut *self.registry;
        let window = registry
            .window_mut(window)
            .expect("pane parent disappeared");
        // Remember the modal fallback before forgetting the lost pane clears it.
        let previous_modal = (window.modal_key() == Some(pane))
            .then_some(window.modal_last_key())
            .flatten()
            .filter(|&key| {
                key != pane
                    && window
                        .panes()
                        .contains(&key)
            });
        window.forget_pane(pane);
        window
            .last_panes_mut()
            .retain(|&key| key != pane);
        if window.active_key() != Some(pane) {
            return None;
        }
        let active = previous_modal
            .or_else(|| {
                window
                    .history_keys()
                    .next()
            })
            .or(previous)
            .or(next);
        window.set_active_key(active);
        if let Some(active) = active {
            window
                .last_panes_mut()
                .retain(|&key| key != active);
            registry
                .pane_mut(active)
                .expect("new active pane disappeared")
                .insert_flags(PaneFlags::CHANGED);
        }
        active
    }

    pub(super) fn enqueue_pane_lifecycle(
        &mut self,
        key: PaneKey,
        action: PaneCloseAction,
    ) -> PaneLifecycleResult {
        let registry = &mut *self.registry;
        let parent = registry
            .pane(key)
            .expect("lifecycle pane disappeared")
            .window_key();
        if let Some(parent) = parent
            && let Some(window) = registry.window_mut(parent)
            && let Some(pending) = window
                .pending_lifecycle_mut()
                .as_mut()
        {
            pending.enqueue(WindowQueuedAction::Pane {
                pane: key,
                action,
            });
            return PaneLifecycleResult::Pending;
        }
        registry
            .pane_mut(key)
            .expect("lifecycle pane disappeared")
            .enqueue_lifecycle(action)
    }

    pub(super) fn take_window_respawn_close(&mut self, key: WindowKey) -> Option<WindowCloseSet> {
        let registry = &mut *self.registry;
        let pending = registry
            .window(key)?
            .pending_lifecycle()?;
        assert_eq!(key, pending.window(), "window lifecycle key mismatch");
        let panes = PaneRecords::new(registry);
        if !pending.has_respawn() || panes.window_has_pending_pane_lifecycle(key) {
            return None;
        }
        let pending = registry
            .window_mut(key)?
            .pending_lifecycle_mut()
            .as_mut()?;
        if let Some(close) = pending.take_close() {
            return Some(close);
        }
        Some(PaneRecords::new(registry).window_close_set(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod lost_selection {
        use super::*;

        /// Given an active modal pane, when lost, then its remembered selection is restored before neighbors.
        #[test]
        fn losing_the_modal_pane_restores_the_previous_selection() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let (window, left, right) = crate::mux::layout::test_support::split_window(&core, 81, 24);
            core.with_registry_mut(|registry| {
                let owner = registry
                    .window_mut(window)
                    .unwrap();
                owner.set_active_key(Some(left));
                owner.begin_modal(right);
                owner.set_active_key(Some(right));

                // When
                let selected = PaneRecordsMut::new(registry).lose_pane(window, right, None, None);

                // Then
                assert_eq!(selected, Some(left), "remembered selection wins");
                let owner = registry
                    .window(window)
                    .unwrap();
                assert_eq!(owner.active_key(), Some(left), "active selection committed");
                assert_eq!(owner.modal_key(), None, "lost modal pane cleared");
                assert!(
                    registry
                        .pane(left)
                        .unwrap()
                        .flags()
                        .contains(PaneFlags::CHANGED),
                    "replacement redraw"
                );
            });
        }

        /// Given a remembered pane lost before the modal pane, when both are lost, then a neighbor is selected.
        #[test]
        fn losing_the_remembered_pane_clears_the_modal_fallback() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let (window, left, right) = crate::mux::layout::test_support::split_window(&core, 81, 24);
            core.with_registry_mut(|registry| {
                let owner = registry
                    .window_mut(window)
                    .unwrap();
                owner.set_active_key(Some(left));
                owner.begin_modal(right);
                owner.set_active_key(Some(right));

                // When / Then
                assert_eq!(PaneRecordsMut::new(registry).lose_pane(window, left, None, None), None);
                assert_eq!(
                    registry
                        .window(window)
                        .unwrap()
                        .modal_key(),
                    Some(right),
                    "modal remains"
                );
                assert_eq!(PaneRecordsMut::new(registry).lose_pane(window, right, None, None), None);
                let owner = registry
                    .window(window)
                    .unwrap();
                assert_eq!(owner.active_key(), None, "lost fallback is not resurrected");
                assert_eq!(owner.modal_key(), None, "modal cleared");
            });
        }
    }
}
