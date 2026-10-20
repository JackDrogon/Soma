use super::pane_close_set::PaneCloseSet;
use super::window_close_set::WindowCloseSet;
use crate::kernel::model_key::{PaneKey, WindowKey};
use crate::mux::ModelRegistry;
use crate::process::PaneIo;
use crate::process::PaneProcessRegistry;

/// Pane endpoint and lifecycle queries within a shared registry borrow.
/// Snapshots contain non-owning keys only; this view does not pin panes or close their endpoints.
#[derive(Clone, Copy)]
pub(super) struct PaneRecords<'a> {
    registry: &'a ModelRegistry,
}

impl<'a> PaneRecords<'a> {
    /// Lends pane queries for this registry borrow without pinning models or starting endpoint closure.
    pub(super) fn new(registry: &'a ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    /// Requires a close phase for pane endpoints, its pending action, or its parent's pending lifecycle.
    /// The pane and any parent storage must still exist; a parentless endpointless pane needs no barrier.
    ///
    /// # Panics
    /// Panics if the pane or its referenced parent storage is absent.
    pub(super) fn pane_respawn_needs_close(&self, key: PaneKey, processes: &PaneProcessRegistry) -> bool {
        let pane = self
            .registry
            .pane(key)
            .expect("respawn pane disappeared");
        let empty = PaneIo::default();
        let io = processes
            .get(key)
            .map_or(&empty, |record| record.io());
        if pane.respawn_needs_close(io) {
            return true;
        }
        let Some(parent) = pane.window_key() else { return false };
        self.registry
            .window_storage(parent)
            .expect("respawn parent disappeared")
            .pending_lifecycle()
            .is_some()
    }

    /// Checks a live window and its registered panes for endpoints or pending lifecycle work.
    /// Does not start closure; window-level pending work also requires serialization even without endpoints.
    ///
    /// # Panics
    /// Panics if the window or a queried ordered pane is absent.
    pub(super) fn window_respawn_needs_close(&self, key: WindowKey, processes: &PaneProcessRegistry) -> bool {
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
                    let empty = PaneIo::default();
                    let io = processes
                        .get(key)
                        .map_or(&empty, |record| record.io());
                    self.registry
                        .pane(key)
                        .expect("respawn pane disappeared")
                        .respawn_needs_close(io)
                })
    }

    /// Snapshots present PTY/pipe slots in window pane-index order for one combined close barrier.
    /// The window and ordered panes must be live; the empty-window result is valid and unstarted.
    ///
    /// # Panics
    /// Panics if the window or an ordered pane is absent.
    pub(super) fn window_close_set(&self, key: WindowKey, processes: &PaneProcessRegistry) -> WindowCloseSet {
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
            let empty = PaneIo::default();
            let io = processes
                .get(key)
                .map_or(&empty, |record| record.io());
            owners.push(PaneCloseSet::from_owner(
                self.registry
                    .pane(key)
                    .expect("closing pane disappeared"),
                io,
            ));
        }
        WindowCloseSet::new(owners)
    }

    /// Tests independent pane lifecycles, not the actions queued behind the window barrier.
    /// The window and all panes in its order must be registered throughout this borrow.
    ///
    /// # Panics
    /// Panics if the window or a queried ordered pane is absent.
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
