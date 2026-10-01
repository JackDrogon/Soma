use super::*;
use crate::mux::model::ModelRegistry;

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

    pub(super) fn create_pane(&mut self, mut pane: Box<Pane>) -> PaneKey {
        let registry = &mut *self.registry;
        pane.id = registry.allocate_pane_id();
        let key = match registry.try_insert_pane(pane) {
            Ok(key) => key,
            Err(_) => crate::fatalx!("failed to register pane"),
        };
        registry
            .pane_mut(key)
            .expect("new pane disappeared")
            .key = Some(key);
        let _ = registry.index_pane(key);
        key
    }

    pub(super) fn insert_pane_order(
        &mut self,
        window: WindowKey,
        pane: PaneKey,
        other: Option<PaneKey>,
        flags: i32,
    ) {
        let registry = &mut *self.registry;
        let pane_id = registry
            .pane(pane)
            .expect("new pane disappeared")
            .id;
        let window = registry
            .window_mut(window)
            .expect("pane parent disappeared");
        let is_before = flags & SPAWN_BEFORE != 0;
        let index = if window
            .panes
            .is_empty()
        {
            crate::log_debug!(
                "window_add_pane: @{} at start",
                window
                    .id
                    .get()
            );
            0
        } else {
            crate::log_debug!(
                "window_add_pane: @{} {} %{}",
                window
                    .id
                    .get(),
                if is_before { "before" } else { "after" },
                pane_id.get()
            );
            if flags & SPAWN_FULLSIZE != 0 {
                if is_before {
                    0
                } else {
                    window
                        .panes
                        .len()
                }
            } else if !is_before && flags & SPAWN_FLOATING != 0 {
                window
                    .panes
                    .len()
            } else {
                let other = other.expect("new pane has no neighbor");
                let index = window
                    .panes
                    .iter()
                    .position(|&key| key == other)
                    .expect("pane not in window");
                index + usize::from(!is_before)
            }
        };
        window
            .panes
            .insert(index, pane);
        if flags & SPAWN_FLOATING == 0 {
            window
                .z_order
                .push(pane);
            return;
        }
        let index = match window.modal_key() {
            Some(modal) => {
                window
                    .z_order
                    .iter()
                    .position(|&key| key == modal)
                    .expect("modal pane not in z order")
                    + 1
            }
            None => 0,
        };
        window
            .z_order
            .insert(index, pane);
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
        if window.modal_last == Some(pane) {
            window.modal_last = None;
        }
        if window.was_zoomed == Some(pane) {
            window.was_zoomed = None;
        }
        window
            .last_panes
            .retain(|&key| key != pane);
        let was_modal = window.modal == Some(pane);
        if window.active != Some(pane) {
            if was_modal {
                window.modal = None;
                window.modal_last = None;
            }
            return None;
        }
        let previous_modal = if was_modal {
            let previous_modal = window.modal_last;
            window.modal = None;
            window.modal_last = None;
            previous_modal.filter(|key| {
                window
                    .panes
                    .contains(key)
            })
        } else {
            None
        };
        let active = previous_modal
            .or_else(|| {
                window
                    .history_keys()
                    .next()
            })
            .or(previous)
            .or(next);
        window.active = active;
        if let Some(active) = active {
            window
                .last_panes
                .retain(|&key| key != active);
            registry
                .pane_mut(active)
                .expect("new active pane disappeared")
                .flags
                .insert(PaneFlags::CHANGED);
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
                .pending_lifecycle
                .as_mut()
        {
            pending
                .queued
                .push_back(WindowQueuedAction::Pane {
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
            .pending_lifecycle
            .as_ref()?;
        assert_eq!(key, pending.window, "window lifecycle key mismatch");
        let panes = PaneRecords::new(registry);
        if pending
            .respawn
            .is_none()
            || panes.window_has_pending_pane_lifecycle(key)
        {
            return None;
        }
        let initial_close = if pending
            .close
            .is_none()
        {
            Some(panes.window_close_set(key))
        } else {
            None
        };
        let pending = registry
            .window_mut(key)?
            .pending_lifecycle
            .as_mut()?;
        pending
            .close
            .take()
            .or(initial_close)
    }
}
