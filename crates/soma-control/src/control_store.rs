use std::cell::{Ref, RefCell, RefMut};
use std::rc::Rc;

use soma_id::model_key::ClientKey;
use soma_slots::companion_slots::CompanionSlots;
use soma_turn::condition::Conditions;

use super::control_state::ControlState;
use super::transport::control_stdio::ControlWake;

/// Protocol owners attached to client identities, released independently of client storage.
pub struct ControlStore {
    records: RefCell<CompanionSlots<ClientKey, ControlState>>,
    // Each client's stdio tasks wait here, outside the records they inspect; they share the table, not the store.
    conditions: Rc<Conditions>,
}

impl ControlStore {
    /// Creates an empty companion store without constructing any protocol state.
    pub fn new() -> Self {
        Self {
            records: RefCell::new(CompanionSlots::default()),
            conditions: Rc::default(),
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
            |records| records.get(client),
        )
        .ok()
    }

    /// Mutates one owner during a non-reentrant operation.
    pub fn state_mut(&self, client: ClientKey) -> Option<RefMut<'_, ControlState>> {
        RefMut::filter_map(
            self.records
                .borrow_mut(),
            |records| records.get_mut(client),
        )
        .ok()
    }

    /// Reports whether the client's protocol owner has been installed and not yet taken.
    pub fn contains(&self, client: ClientKey) -> bool {
        self.state(client)
            .is_some()
    }

    /// Installs an owner with a fresh wake condition, preserving replacement semantics without dropping it under
    /// a store borrow.
    pub(crate) fn install(&self, client: ClientKey, mut state: ControlState) {
        state
            .stdio_mut()
            .set_wake(ControlWake::new(&self.conditions));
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

    /// Transfers a protocol owner when control mode stops, or immediately before client destruction.
    pub fn take(&self, client: ClientKey) -> Option<ControlState> {
        self.records
            .borrow_mut()
            .take(client)
    }
}

impl Default for ControlStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use soma_client::client::Client;

    use super::*;
    use crate::test_fixtures::ControlFixture;

    mod owner_teardown {
        use std::io::{ErrorKind, Read};
        use std::os::unix::net::UnixStream;

        use soma_client::client_messages::ClientIdentify;
        use soma_resource_probe::witness::descriptor::Descriptor;

        use crate::test_fixtures::ControlFixture;

        /// Given an installed control slot and pending identified descriptors, when the client drops
        /// directly, then both descriptors close; no per-state Drop witness exposes their relative order.
        #[test]
        fn dropping_a_client_with_an_installed_control_slot_closes_identified_descriptors() {
            let fixture = ControlFixture::new();
            let key = fixture.client(b"control-slot");
            let store = fixture
                .borrow()
                .store();
            store.install(key, Default::default());
            assert!(store.contains(key));
            let (stdin, stdin_peer) = UnixStream::pair().unwrap();
            let (stdout, stdout_peer) = UnixStream::pair().unwrap();
            let identify = ClientIdentify::new(
                fixture
                    .borrow()
                    .clients(),
                key,
            );
            identify.stdin(Some(Descriptor::owned(stdin.into())));
            identify.stdout(Some(Descriptor::owned(stdout.into())));
            let mut probes = [stdin_peer, stdout_peer];
            for probe in &mut probes {
                probe
                    .set_nonblocking(true)
                    .unwrap();
                assert_eq!(
                    probe
                        .read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    ErrorKind::WouldBlock
                );
            }

            drop(store.take(key));
            let client = fixture.remove_client(key);
            drop(client);

            // EOF proves ownership was released, not that state dropped before each descriptor.
            for probe in &mut probes {
                assert_eq!(
                    probe
                        .read(&mut [0])
                        .unwrap(),
                    0
                );
            }
        }
    }

    #[test]
    fn pause_age_is_independent_of_protocol_state() {
        use soma_client::client_flags::ClientFlags;
        use soma_client::client_view::ClientView;

        let fixture = ControlFixture::new();
        let store = fixture
            .borrow()
            .store();
        let key = fixture.client(b"pause-age");
        let client = ClientView::new(
            fixture
                .borrow()
                .clients(),
            key,
        );
        client.update(|client| client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty()));
        client.commit_flags(b"pause-after=12");
        assert_eq!(client.read(Client::pause_age), 12_000);
        assert!(!store.contains(key));
        store.install(key, Default::default());
        assert_eq!(client.read(Client::pause_age), 12_000);
        assert!(store.contains(key));
        drop(
            store
                .take(key)
                .unwrap(),
        );
        assert_eq!(client.read(Client::pause_age), 12_000);
        client.commit_flags(b"pause-after");
        assert_eq!(client.read(Client::pause_age), 0);
        assert!(!store.contains(key));
    }

    fn fixture() -> (ControlStore, ClientKey) {
        let fixture = ControlFixture::new();
        let key = fixture.client(b"control-slot");
        (ControlStore::new(), key)
    }

    fn empty_client() -> Client {
        let fixture = ControlFixture::new();
        let key = fixture.client(b"control-slot");
        fixture.remove_client(key)
    }

    #[test]
    fn default_has_zero_age_and_no_state() {
        let (control, key) = fixture();
        assert_eq!(empty_client().pause_age(), 0);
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
                .stdio_mut()
                .take_dispatch_encode()
        );
        control
            .state_mut(key)
            .unwrap()
            .request_encode();
        let mut state = control
            .take(key)
            .unwrap();
        assert!(
            state
                .stdio_mut()
                .take_dispatch_encode()
        );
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
        assert_eq!(empty_client().pause_age(), 0);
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
                .stdio_mut()
                .take_dispatch_encode()
        );
    }
}
