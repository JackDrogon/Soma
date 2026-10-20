use std::sync::Arc;

use crate::platform::TimeLocale;

use super::core::CoreState;

/// Owns one stable role root and performs its orderly shutdown.
pub(crate) struct CoreOwner {
    state: Arc<CoreState>,
}

impl CoreOwner {
    /// Creates a shared role-thread root with its startup time locale and weak cleanup identity fixed.
    // The root is shared through `Arc` so holders outside it can keep it without
    // raw handles and the ownership shape survives the planned move to threads;
    // until its interior cells are thread-safe it stays on its role thread.
    #[allow(clippy::arc_with_non_send_sync)]
    pub(super) fn new(time_locale: TimeLocale) -> Self {
        Self {
            state: CoreState::shared_with_time_locale(time_locale),
        }
    }

    /// Keeps the root alive for a role future that also mutably drives its owner.
    pub(crate) fn shared_state(&self) -> Arc<CoreState> {
        Arc::clone(&self.state)
    }
}

impl std::ops::Deref for CoreOwner {
    /// The shared synchronous state whose shutdown is guarded by this owner.
    type Target = CoreState;

    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl Drop for CoreOwner {
    /// Releases reentrant event payloads while this owner still holds a strong root reference.
    fn drop(&mut self) {
        // Cleanup may re-enter the root, so it precedes the last strong release.
        self.state
            .release_event_cleanups();
    }
}
