use super::*;

impl CoreState {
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
                    .pending_lifecycle_mut()
                    .as_mut()
                    .expect("closing window lifecycle disappeared");
                pending.restore_close(close);
            });
            return;
        }
        let request = self.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("respawn window disappeared");
            let pending = window
                .pending_lifecycle_mut()
                .as_mut()
                .expect("window lifecycle disappeared");
            pending.take_respawn()
        });
        self.finish_window_close_set(close);
        let _ = commit_respawn_request(request, io);
        self.advance_window_lifecycle(key, io);
    }
}
