use std::cell::RefCell;

use crate::jobs::format_job_registry::FormatJobRegistry;

/// Role-owned format-job cache storage, independent of pending start admission.
pub struct FormatJobStore {
    registry: RefCell<FormatJobRegistry>,
}

impl FormatJobStore {
    /// Creates an empty role cache, independent of the pending-start queue and shutdown latch.
    pub fn new() -> Self {
        Self {
            registry: RefCell::new(FormatJobRegistry::default()),
        }
    }

    /// Lends the original cell without retaining a guard across job callbacks or owner destruction.
    pub(crate) fn registry(&self) -> &RefCell<FormatJobRegistry> {
        &self.registry
    }

    /// Rejects even nested reads before a shared format-job operation.
    pub(crate) fn assert_registry_unborrowed(&self) {
        debug_assert!(
            self.registry
                .try_borrow_mut()
                .is_ok(),
            "nested format job registry access"
        );
    }

    /// Runs one short shared registry read; debug builds reject nested access first.
    pub fn with_registry<R>(&self, f: impl FnOnce(&FormatJobRegistry) -> R) -> R {
        self.assert_registry_unborrowed();
        f(&self
            .registry
            .borrow())
    }

    /// Runs one short exclusive registry operation before job callbacks or removed-owner destruction.
    pub fn with_registry_mut<R>(&self, f: impl FnOnce(&mut FormatJobRegistry) -> R) -> R {
        f(&mut self
            .registry
            .borrow_mut())
    }
}

impl Default for FormatJobStore {
    fn default() -> Self {
        Self::new()
    }
}
