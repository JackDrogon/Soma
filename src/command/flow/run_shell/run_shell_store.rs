use std::cell::RefCell;

use super::RunShellRegistry;

/// Role-owned delayed run-shell requests, kept separate from wait and queue state.
pub struct RunShellStore {
    registry: RefCell<RunShellRegistry>,
}

impl RunShellStore {
    /// Creates an empty role-local owner registry before delayed requests or job callbacks are admitted.
    pub fn new() -> Self {
        Self {
            registry: RefCell::new(RunShellRegistry::default()),
        }
    }

    /// Runs one short exclusive registry operation; callbacks and removed-owner destruction follow release.
    pub(crate) fn with_registry_mut<R>(&self, f: impl FnOnce(&mut RunShellRegistry) -> R) -> R {
        f(&mut self
            .registry
            .borrow_mut())
    }
}
