use soma_id::model_key::{ClientKey, ClientPin};
use soma_mux::deferred_free::{DeferredFree, DeferredFreeQueue};

use super::client_state::ClientState;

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
}
