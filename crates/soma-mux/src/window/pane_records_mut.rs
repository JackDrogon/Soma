use soma_id::model_key::{PaneKey, WindowKey};
use soma_pane_io::pane_streams::PaneStreams;

use super::flags::PaneFlags;
use super::pane::Pane;
use super::pane_close_set::{PaneCloseAction, PaneLifecycleResult};
use super::pane_records::PaneRecords;
use super::window_close_set::WindowCloseSet;
use super::window_pending_lifecycle::WindowQueuedAction;
use crate::model_registry::ModelRegistry;
use crate::spawn::flags::SpawnFlags;
use crate::window::pane_stream_facts::PaneStreamFacts;

/// Pane identity, membership and lifecycle commits under an exclusive registry borrow.
/// Owns no pane itself; reentrant cleanup and notifications must follow release of the view.
pub(crate) struct PaneRecordsMut<'a> {
    registry: &'a mut ModelRegistry,
}

impl<'a> PaneRecordsMut<'a> {
    /// Lends pane commits for this exclusive registry borrow; callbacks must wait until it ends.
    pub(crate) fn new(registry: &'a mut ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    /// Transfers pane ownership to the registry, binds a fresh public ID/key and publishes the ID.
    /// Ports registration in `window_pane_create()`; storage receives one initial pin, but no window order.
    ///
    /// # Panics
    /// Panics if newly inserted pane storage cannot be resolved for binding.
    pub(crate) fn create_pane(&mut self, pane: Pane) -> PaneKey {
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

    /// Ports the membership portion of `window_add_pane()` using spawn placement flags.
    /// Requires live owners and a neighbor for ordinary nonempty-window insertion. Tiled panes
    /// stack last; floats stack just below a modal pane, otherwise first. Does not assign a layout.
    ///
    /// # Panics
    /// Panics if a required pane/window/neighbor is absent or a modal pane lacks its stacking entry.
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
            soma_log::log_debug!(
                "window_add_pane: @{} at start",
                window
                    .id()
                    .get()
            );
            0
        } else {
            soma_log::log_debug!(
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

    /// Ports selection/history repair in `window_lost_pane()` without removing membership.
    /// Prefers the remembered modal selection, then MRU history, then supplied neighbors.
    /// Returns the replacement active key, or `None` if the lost pane was inactive or no replacement exists.
    /// Notifications and scene invalidation follow this commit outside the borrow.
    ///
    /// # Panics
    /// Panics if the parent window or the selected replacement pane is absent.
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

    /// Serializes an owned action behind the parent's window barrier, or the pane's own FIFO.
    /// The pane must exist; always returns `Pending` and performs no endpoint closure in this call.
    ///
    /// # Panics
    /// Panics if the pane no longer exists.
    pub(super) fn enqueue_pane_lifecycle(
        &mut self,
        key: PaneKey,
        facts: PaneStreamFacts,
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
            .enqueue_lifecycle(facts, action)
    }

    /// Takes a retained barrier or builds one for the window's current respawn request.
    /// Returns `None` for no live window/lifecycle/respawn or while independent pane actions remain.
    /// The caller must restore an unfinished barrier; closure happens after the registry borrow ends.
    ///
    /// # Panics
    /// Panics if lifecycle identity disagrees with the window or an ordered pane is absent.
    pub(super) fn take_window_respawn_close(
        &mut self,
        key: WindowKey,
        streams: &PaneStreams,
    ) -> Option<WindowCloseSet> {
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
        Some(PaneRecords::new(registry).window_close_set(key, |key| {
            streams
                .get(key)
                .map_or_else(PaneStreamFacts::default, PaneStreamFacts::of)
        }))
    }
}

/// Test hooks other crates' tests use as well, so they sit outside `mod tests`; nothing here is widened for them.
#[cfg(test)]
pub mod test_hooks {
    use soma_id::model_key::{PaneKey, WindowKey};

    use super::PaneRecordsMut;
    use crate::model_registry::ModelRegistry;
    use crate::spawn::flags::SpawnFlags;

    /// Inserts a registered pane into the window's pane order and stacking, without assigning a layout.
    pub fn insert_pane_order(
        registry: &mut ModelRegistry,
        window: WindowKey,
        pane: PaneKey,
        other: Option<PaneKey>,
        flags: SpawnFlags,
    ) {
        PaneRecordsMut::new(registry).insert_pane_order(window, pane, other, flags);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::MuxFixture;

    mod lost_selection {
        use super::*;

        /// Given an active modal pane, when lost, then its remembered selection is restored before neighbors.
        #[test]
        fn losing_the_modal_pane_restores_the_previous_selection() {
            // Given
            let fixture = MuxFixture::new();
            let (window, left, right) = fixture.split_window(81, 24);
            fixture
                .mux()
                .with_registry_mut(|registry| {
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
            let fixture = MuxFixture::new();
            let (window, left, right) = fixture.split_window(81, 24);
            fixture
                .mux()
                .with_registry_mut(|registry| {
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
