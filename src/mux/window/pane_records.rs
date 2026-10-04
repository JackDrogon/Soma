use super::*;
use crate::mux::model::ModelRegistry;

/// Pane endpoint and lifecycle queries within a shared registry borrow.
#[derive(Clone, Copy)]
pub(super) struct PaneRecords<'a> {
    registry: &'a ModelRegistry,
}

impl<'a> PaneRecords<'a> {
    pub(super) fn new(registry: &'a ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    pub(super) fn pane_respawn_needs_close(&self, key: PaneKey) -> bool {
        let pane = self
            .registry
            .pane(key)
            .expect("respawn pane disappeared");
        if pane.respawn_needs_close() {
            return true;
        }
        let Some(parent) = pane.window_key() else { return false };
        self.registry
            .window_storage(parent)
            .expect("respawn parent disappeared")
            .pending_lifecycle()
            .is_some()
    }

    pub(super) fn window_respawn_needs_close(&self, key: WindowKey) -> bool {
        let window = self
            .registry
            .window(key)
            .expect("respawn window disappeared");
        window
            .pending_lifecycle()
            .is_some()
            || window
                .pane_keys()
                .any(|key| {
                    self.registry
                        .pane(key)
                        .expect("respawn pane disappeared")
                        .respawn_needs_close()
                })
    }

    pub(super) fn window_close_set(&self, key: WindowKey) -> WindowCloseSet {
        let window = self
            .registry
            .window(key)
            .expect("closing window disappeared");
        let mut owners = Vec::with_capacity(
            window
                .panes()
                .len(),
        );
        for key in window.pane_keys() {
            owners.push(PaneCloseSet::from_owner(
                self.registry
                    .pane(key)
                    .expect("closing pane disappeared"),
            ));
        }
        WindowCloseSet::new(owners)
    }

    pub(super) fn window_has_pending_pane_lifecycle(&self, key: WindowKey) -> bool {
        self.registry
            .window(key)
            .expect("lifecycle window disappeared")
            .pane_keys()
            .any(|key| {
                self.registry
                    .pane(key)
                    .expect("lifecycle pane disappeared")
                    .pending_lifecycle()
                    .is_some()
            })
    }
}
