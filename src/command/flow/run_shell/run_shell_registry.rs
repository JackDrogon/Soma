//! Role-owned delayed run-shell request storage.

use super::RunShellState;
use crate::kernel::model_key::RunShellKey;
use crate::kernel::owners::Owners;

/// Owns run-shell requests until their deadlines and retained targets are released.
#[derive(Default)]
pub(crate) struct RunShellRegistry {
    run_shells: Owners<RunShellKey, RunShellState>,
}

impl RunShellRegistry {
    /// Owns run-shell callback state without starting a job or scheduling command completion.
    pub(crate) fn insert_run_shell(&mut self, value: Box<RunShellState>) -> RunShellKey {
        self.run_shells
            .insert(value)
    }

    /// Exclusively borrows retained run-shell state; stale or removed keys yield `None`.
    pub(crate) fn run_shell_mut(&mut self, key: RunShellKey) -> Option<&mut RunShellState> {
        self.run_shells
            .get_mut(key)
    }

    /// Takes run-shell state, or `None` for a stale/removed key; destroy callbacks outside the borrow.
    pub(crate) fn remove_run_shell(&mut self, key: RunShellKey) -> Option<Box<RunShellState>> {
        self.run_shells
            .remove(key)
    }
}
