use std::cell::{Ref, RefCell, RefMut};

use super::ControlState;
use crate::kernel::CompanionSlots;
use crate::kernel::model_key::ClientKey;

/// Protocol owners attached to client identities, released independently of client storage.
pub struct ControlStore {
    records: RefCell<CompanionSlots<ClientKey, ControlState>>,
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

    /// Installs an owner, preserving replacement semantics without dropping it under a store borrow.
    pub(crate) fn install(&self, client: ClientKey, state: ControlState) {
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
    pub fn take(&self, client: ClientKey) -> Option<ControlState> {
        self.records
            .borrow_mut()
            .take(client)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::Client;
    use crate::client::test_support::client;
    use crate::control::test_support::ControlFixture;

    mod owner_teardown {
        use crate::client::test_support::{client, identified_descriptors};
        use crate::control::test_support::ControlFixture;
        use crate::runtime::witness::Descriptor;
        use std::io::{ErrorKind, Read};
        use std::os::unix::net::UnixStream;

        /// Given an installed control slot and pending identified descriptors, when the client drops
        /// directly, then both descriptors close; no per-state Drop witness exposes their relative order.
        #[test]
        fn dropping_a_client_with_an_installed_control_slot_closes_identified_descriptors() {
            let mut client = client::empty();
            let fixture = ControlFixture::new();
            let key = fixture.client(b"control-slot");
            let store = fixture
                .borrow()
                .store();
            store.install(key, Default::default());
            assert!(store.contains(key));
            let (stdin, stdin_peer) = UnixStream::pair().unwrap();
            let (stdout, stdout_peer) = UnixStream::pair().unwrap();
            identified_descriptors::replace_stdin(client.identified(), Some(Descriptor::owned(stdin.into())));
            identified_descriptors::replace_stdout(client.identified(), Some(Descriptor::owned(stdout.into())));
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
        use crate::client::ClientView;
        use crate::client::test_support as C;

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
        client.update(|client| *C::client::pause_age_mut(client) = 12_000);
        assert_eq!(client.read(Client::pause_age), 12_000);
        assert!(!store.contains(key));
        store.install(key, Default::default());
        assert_eq!(client.read(Client::pause_age), 12_000);
        client.update(|client| *C::client::pause_age_mut(client) = u32::MAX);
        assert!(store.contains(key));
        drop(
            store
                .take(key)
                .unwrap(),
        );
        assert_eq!(client.read(Client::pause_age), u32::MAX);
        client.update(|client| *C::client::pause_age_mut(client) = 0);
        assert_eq!(client.read(Client::pause_age), 0);
        assert!(!store.contains(key));
    }

    fn fixture() -> (ControlStore, ClientKey) {
        let fixture = ControlFixture::new();
        let key = fixture.client(b"control-slot");
        (ControlStore::new(), key)
    }

    #[test]
    fn default_has_zero_age_and_no_state() {
        let (control, key) = fixture();
        assert_eq!(client::empty().pause_age(), 0);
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
        assert_eq!(client::empty().pause_age(), 0);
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
