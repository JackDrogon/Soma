use super::*;

pub(crate) fn window_pane_request_respawn(
    core: &CoreState,
    key: PaneKey,
    request: OwnedRespawnRequest,
) -> PaneLifecycleResult {
    Panes::new(core).enqueue_pane_lifecycle(key, PaneCloseAction::Respawn(request))
}

pub(crate) fn window_pane_respawn_needs_close(core: &CoreState, key: PaneKey) -> bool {
    core.with_registry(|registry| PaneRecords::new(registry).pane_respawn_needs_close(key))
}

pub(crate) fn window_respawn_needs_close(core: &CoreState, key: WindowKey) -> bool {
    core.with_registry(|registry| PaneRecords::new(registry).window_respawn_needs_close(key))
}

pub(crate) fn window_request_respawn(core: &CoreState, key: WindowKey, request: OwnedRespawnRequest) {
    core.request_window_respawn(key, request);
}

impl CoreState {
    pub(super) fn request_window_respawn(&self, key: WindowKey, request: OwnedRespawnRequest) {
        let already_pending = self.with_registry(|registry| {
            registry
                .window(key)
                .expect("respawn window disappeared")
                .pending_lifecycle
                .is_some()
        });
        if !already_pending {
            self.windows()
                .retain_window(key, b"window lifecycle");
        }
        self.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("respawn window disappeared");
            if let Some(pending) = window
                .pending_lifecycle
                .as_mut()
            {
                pending
                    .queued
                    .push_back(WindowQueuedAction::Respawn(request));
                return;
            }
            window.pending_lifecycle = Some(Box::new(WindowPendingLifecycle {
                window: key,
                close: None,
                respawn: Some(request),
                queued: VecDeque::new(),
            }));
        });
    }

    pub(super) fn step_window_respawn(&self, key: WindowKey, io: &mut IoContext<'_>) {
        let Some(mut close) =
            self.with_registry_mut(|registry| PaneRecordsMut::new(registry).take_window_respawn_close(key))
        else {
            return;
        };
        if !matches!(close.step(io), Ok(CoreStep::Complete)) {
            self.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(key)
                    .expect("closing window disappeared");
                let pending = window
                    .pending_lifecycle
                    .as_mut()
                    .expect("closing window lifecycle disappeared");
                pending.close = Some(close);
            });
            return;
        }
        let request = self.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("respawn window disappeared");
            let pending = window
                .pending_lifecycle
                .as_mut()
                .expect("window lifecycle disappeared");
            pending
                .respawn
                .take()
                .expect("completed window lifecycle lost its respawn request")
        });
        self.finish_window_close_set(close);
        let _ = commit_respawn_request(request, io);
        self.advance_window_lifecycle(key, io);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::model::ModelRegistry;

    mod close_requirements {
        use super::*;

        /// Given a pane without endpoints, when its parent starts closing, then respawn waits for that barrier.
        #[test]
        fn a_parent_barrier_requires_close_even_without_endpoints() {
            // Given
            let mut registry = ModelRegistry::new();
            let window = registry
                .window_registry_mut()
                .create_window(Box::new(window_empty()));
            let mut owner = Box::new(Pane::empty());
            owner.window = Some(window);
            let pane = PaneRecordsMut::new(&mut registry).create_pane(owner);
            registry
                .window_mut(window)
                .unwrap()
                .panes
                .push(pane);
            assert!(!PaneRecords::new(&registry).pane_respawn_needs_close(pane));
            assert!(!PaneRecords::new(&registry).window_respawn_needs_close(window));

            // When
            registry
                .window_mut(window)
                .unwrap()
                .pending_lifecycle = Some(Box::new(WindowPendingLifecycle {
                window,
                close: None,
                respawn: None,
                queued: VecDeque::new(),
            }));

            // Then
            assert!(PaneRecords::new(&registry).pane_respawn_needs_close(pane));
            assert!(PaneRecords::new(&registry).window_respawn_needs_close(window));
            assert!(
                PaneRecordsMut::new(&mut registry)
                    .take_window_respawn_close(window)
                    .is_none()
            );
        }
    }
}
