use soma_id::model_key::{ClientKey, ClientPin};
use soma_mux::deferred_free::{DeferredFree, DeferredFreeQueue};

use super::client_state::ClientState;
use crate::client_flags::ClientFlags;

/// Issues client keep-alive pins and defers reclamation until the driver's safe point.
#[derive(Clone, Copy)]
pub struct ClientPins<'a> {
    clients: &'a ClientState,
    deferred: &'a dyn DeferredFreeQueue,
}

impl<'a> ClientPins<'a> {
    /// Borrows the pin issuer and reclamation queue without borrowing their cells.
    pub fn new(clients: &'a ClientState, deferred: &'a dyn DeferredFreeQueue) -> Self {
        Self {
            clients,
            deferred,
        }
    }

    /// Retains registered client storage through a reentrant or deferred operation.
    pub fn retain(self, key: ClientKey) -> ClientPin {
        let mut clients = self
            .clients
            .registry()
            .borrow_mut();
        clients
            .retain(key)
            .unwrap_or_else(|_| soma_log::fatalx!("failed to pin client"))
    }

    /// Consumes one pin, queuing reclamation only after the final owner releases it.
    pub fn release(self, pin: ClientPin) {
        // Step 1: log and release the pin while client storage is still borrowed.
        let key = pin.client();
        let remaining = {
            let mut clients = self
                .clients
                .registry()
                .borrow_mut();
            let references = clients
                .client_pins(key)
                .expect("client model registration missing");
            soma_log::log_debug!("unref client {key:#x} ({references} references)");
            clients
                .unpin_client(key)
                .unwrap_or_else(|_| soma_log::fatalx!("failed to unpin client"))
        };
        // Step 2: publish reclamation and wake the driver outside the client borrow.
        if remaining == 0 {
            self.deferred
                .defer_free(DeferredFree::Client(key));
        }
    }

    /// Releases the active-list owner's pin after the control endpoint and terminal fences have joined.
    pub fn release_closed_control(self, client: ClientKey) {
        // Step 1: verify the close barrier completed before giving up its owner pin.
        {
            let mut clients = self
                .clients
                .registry()
                .borrow_mut();
            let client = clients
                .client_mut(client)
                .expect("client model registration missing");
            assert!(
                client
                    .flags()
                    .contains(ClientFlags::CONTROL)
            );
            assert!(client.teardown_started());
            assert!(
                !client
                    .identified()
                    .has_stdin()
            );
            assert!(
                !client
                    .identified()
                    .has_stdout()
            );
        }
        // Step 2: release outside the client borrow, preserving deferred reclamation and wakeup.
        self.release(ClientPin::new(client));
    }
}
