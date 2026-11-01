use std::ops;
use std::sync::Arc;

use soma_command::queue::executor::Executor;
use soma_server::event_dispatch::SinkExecutor;
use soma_time::time_locale::TimeLocale;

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
    #[allow(
        clippy::arc_with_non_send_sync,
        reason = "the root stays on its role thread until its cells are thread-safe"
    )]
    pub(super) fn new(
        time_locale: TimeLocale,
        executor: &'static Executor,
        sinks: &'static SinkExecutor,
    ) -> Self {
        Self {
            state: CoreState::shared_with(time_locale, executor, sinks),
        }
    }

    /// Keeps the root alive for a role future that also mutably drives its owner.
    pub(crate) fn shared_state(&self) -> Arc<CoreState> {
        Arc::clone(&self.state)
    }
}

impl ops::Deref for CoreOwner {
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

#[cfg(test)]
mod tests {
    mod retirement {
        use std::sync::Arc;

        use bstr::BString;

        use crate::core::test_support::test_core;
        use crate::test_fixtures::clients::register_test_client;
        use crate::test_fixtures::create_term;

        #[test]
        fn terminal_owner_does_not_keep_the_root_alive_after_bare_root_drop() {
            let owner = test_core();
            let root = owner.shared_state();
            drop(owner);
            let client = register_test_client(&root, b"external");
            let root_weak = Arc::downgrade(&root);
            let term = create_term(
                &root,
                client,
                b"external",
                &[BString::from(b"clear=clear"), BString::from(b"cup=cursor")],
            )
            .expect("usable external terminal");
            assert_eq!(root_weak.strong_count(), 1, "terminal must not keep the root alive");
            assert!(
                root_weak
                    .upgrade()
                    .is_some()
            );
            drop(root);
            assert!(
                root_weak
                    .upgrade()
                    .is_none()
            );
            drop(term);
        }
    }
}
