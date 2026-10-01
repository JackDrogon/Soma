mod group;
#[path = "session_group.rs"]
mod group_state;
mod records;
mod records_mut;
mod selection;
mod sessions;
#[path = "session.rs"]
mod state;
mod time;

pub(crate) use group::SessionGroups;
pub use group_state::*;
pub(crate) use records::SessionRecords;
pub(crate) use records_mut::SessionRecordsMut;
pub use selection::*;
pub use sessions::*;
pub use state::*;
pub use time::SessionTime;

#[cfg(test)]
pub(crate) mod fixtures {
    pub(crate) use super::sessions::fixtures::register_session;
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::Arc;

    use crate::app::core::CoreState;
    use crate::mux::model::SessionKey;
    use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};

    use super::fixtures::register_session;

    pub(crate) struct RegisteredSession {
        pub(crate) _core: Arc<CoreState>,
        pub(crate) key: SessionKey,
    }

    impl RegisteredSession {
        pub(crate) fn new(attached: u32) -> Self {
            let core = CoreState::shared();
            let key = insert_session(&core, attached);
            Self {
                _core: core,
                key,
            }
        }

        pub(super) fn owner(&self) -> DeadlineOwner {
            DeadlineOwner::Session(self.key)
        }

        pub(super) fn is_armed(&self) -> bool {
            self._core
                .is_armed(self.owner(), DeadlineKind::SessionLock)
        }
    }

    impl Drop for RegisteredSession {
        fn drop(&mut self) {
            self._core
                .remove_deadline_owner(self.owner());
            let _ = self
                ._core
                .with_registry_mut(|registry| {
                    while let Some(pins) = registry.session_pins(self.key) {
                        if pins == 0 {
                            break;
                        }
                        registry
                            .unpin_session(self.key)
                            .expect("failed to release test session pin");
                    }
                    registry.remove_session(self.key)
                });
        }
    }

    /// Adds the attachment and lock-order state used by session lifecycle tests.
    pub(super) fn insert_session(core: &CoreState, attached: u32) -> SessionKey {
        let order = core
            .allocate_deadline_order()
            .unwrap();
        let key = register_session(core, 0, b"", 0);
        core.with_registry_mut(|registry| {
            let session = registry
                .session_mut(key)
                .unwrap();
            session.attached = attached;
            session.initialize_lock(order);
        });
        key
    }

    mod registration {
        use super::*;

        /// Given detached and attached fixtures, when registered, then identity, lock order and zero pins agree.
        #[test]
        fn registered_sessions_keep_identity_and_lock_order_without_a_lifetime_pin() {
            // Given
            for attached in [0, 1] {
                let fixture = RegisteredSession::new(attached);

                // When / Then
                fixture
                    ._core
                    .with_registry(|registry| {
                        let session = registry
                            .session(fixture.key)
                            .unwrap();
                        assert_eq!(session.key, Some(fixture.key), "registered identity");
                        assert_eq!(session.attached, attached, "attachment count");
                        assert!(
                            session
                                .lock_deadline_order()
                                .is_some(),
                            "missing lock order"
                        );
                        assert_eq!(registry.session_pins(fixture.key), Some(0), "unexpected lifetime pin");
                        assert_eq!(registry.first_session_key(), None, "fixture was indexed");
                    });
            }
        }
    }
}
