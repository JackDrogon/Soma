use std::cell::RefCell;

use super::RunShellState;
use crate::kernel::model_key::RunShellKey;
use crate::kernel::slots::SlotMap;

/// Role-owned delayed run-shell requests, kept separate from wait and queue state.
pub struct RunShellStore {
    registry: RefCell<SlotMap<RunShellKey, RunShellState>>,
}

impl RunShellStore {
    /// Creates an empty role-local owner registry before delayed requests or job callbacks are admitted.
    pub fn new() -> Self {
        Self {
            registry: RefCell::new(SlotMap::new()),
        }
    }

    /// Runs one short exclusive registry operation; callbacks and removed-owner destruction follow release.
    pub(crate) fn with_registry_mut<R>(
        &self,
        f: impl FnOnce(&mut SlotMap<RunShellKey, RunShellState>) -> R,
    ) -> R {
        f(&mut self
            .registry
            .borrow_mut())
    }
}
