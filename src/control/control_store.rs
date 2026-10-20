use std::cell::{Ref, RefCell, RefMut};

use super::ControlState;
use crate::kernel::CompanionSlots;
use crate::kernel::model_key::ClientKey;

/// Protocol owners attached to client identities, released independently of client storage.
pub struct ControlStore {
    records: RefCell<CompanionSlots<ClientKey, Box<ControlState>>>,
}

impl ControlStore {
    /// Creates an empty companion store without constructing any protocol state.
    pub fn new() -> Self {
        Self {
            records: RefCell::new(CompanionSlots::default()),
        }
    }

    /// Borrows one protocol owner; debug builds also reject nested shared access.
    pub fn state(&self, client: ClientKey) -> Option<Ref<'_, ControlState>> {
        debug_assert!(
            self.records
                .try_borrow_mut()
                .is_ok(),
            "nested control store access"
        );
        Ref::filter_map(
            self.records
                .borrow(),
            |records| {
                records
                    .get(client)
                    .map(Box::as_ref)
            },
        )
        .ok()
    }

    /// Mutates one owner during a non-reentrant operation.
    pub fn state_mut(&self, client: ClientKey) -> Option<RefMut<'_, ControlState>> {
        RefMut::filter_map(
            self.records
                .borrow_mut(),
            |records| {
                records
                    .get_mut(client)
                    .map(Box::as_mut)
            },
        )
        .ok()
    }

    /// Reports whether the client's protocol owner has been installed and not yet taken.
    pub fn contains(&self, client: ClientKey) -> bool {
        self.state(client)
            .is_some()
    }

    /// Installs an owner, preserving replacement semantics without dropping it under a store borrow.
    pub(crate) fn install(&self, client: ClientKey, state: Box<ControlState>) {
        let previous = {
            let mut records = self
                .records
                .borrow_mut();
            let previous = records.take(client);
            records
                .register(client, state)
                .expect("control slot generation still occupied");
            previous
        };
        drop(previous);
    }

    /// Transfers a protocol owner after its close barrier, or immediately before client destruction.
    pub fn take(&self, client: ClientKey) -> Option<Box<ControlState>> {
        self.records
            .borrow_mut()
            .take(client)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::Client;

    fn fixture() -> (ControlStore, ClientKey) {
        let core = crate::app::core::test_support::test_core();
        let key = crate::client::test_support::register_test_client(&core, b"control-slot");
        (ControlStore::new(), key)
    }

    #[test]
    fn default_has_zero_age_and_no_state() {
        let (control, key) = fixture();
        assert_eq!(Client::empty().pause_age(), 0);
        assert!(
            control
                .state(key)
                .is_none()
        );
        assert!(
            control
                .state_mut(key)
                .is_none()
        );
    }

    #[test]
    fn installed_state_round_trips_through_borrows_and_take() {
        let (control, key) = fixture();
        let mut state = ControlState::new();
        state.request_encode();
        control.install(key, state);
        assert!(
            control
                .state(key)
                .unwrap()
                .all_done()
        );
        assert!(
            control
                .state_mut(key)
                .unwrap()
                .take_encode_request()
        );
        control
            .state_mut(key)
            .unwrap()
            .request_encode();
        let mut state = control
            .take(key)
            .unwrap();
        assert!(state.take_encode_request());
        assert!(
            control
                .state(key)
                .is_none()
        );
        assert!(
            control
                .state_mut(key)
                .is_none()
        );
        assert!(
            control
                .take(key)
                .is_none()
        );
    }

    #[test]
    fn taking_an_empty_slot_returns_none() {
        let (control, key) = fixture();
        assert!(
            control
                .take(key)
                .is_none()
        );
        assert!(
            control
                .take(key)
                .is_none()
        );
        assert_eq!(Client::empty().pause_age(), 0);
    }

    #[test]
    fn installation_replaces_existing_state() {
        let (control, key) = fixture();
        let mut state = ControlState::new();
        state.request_encode();
        control.install(key, state);
        control.install(key, ControlState::new());
        assert!(
            !control
                .state_mut(key)
                .unwrap()
                .take_encode_request()
        );
    }
}
