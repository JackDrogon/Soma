use super::client_state::ClientState;
use crate::kernel::DeferredFree;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::model_key::{ClientKey, ClientPin};
use crate::runtime::deferred_frees::DeferredFrees;
use crate::runtime::pending_work::PendingWork;

/// Issues client keep-alive pins and defers reclamation until the driver's safe point.
#[derive(Clone, Copy)]
pub struct ClientPins<'a> {
    clients: &'a ClientState,
    deferred: &'a DeferredFrees,
    pending: &'a PendingWork,
}

impl<'a> ClientPins<'a> {
    /// Borrows the pin issuer and reclamation queue without borrowing their cells.
    pub fn new(clients: &'a ClientState, deferred: &'a DeferredFrees, pending: &'a PendingWork) -> Self {
        Self {
            clients,
            deferred,
            pending,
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
            .unwrap_or_else(|_| crate::fatalx!("failed to pin client"))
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
            let client = clients
                .client(key)
                .expect("retained client disappeared");
            crate::log_debug!("unref client {client:p} ({references} references)");
            clients
                .unpin_client(key)
                .unwrap_or_else(|_| crate::fatalx!("failed to unpin client"))
        };
        // Step 2: publish reclamation and wake the driver outside the client borrow.
        if remaining == 0 {
            self.deferred
                .push(DeferredFree::Client(key), self.pending);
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
