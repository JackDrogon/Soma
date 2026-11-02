use std::cell::RefCell;

use soma_mux::model_registry::ModelRegistry;
use soma_mux::mux_state::MuxState;

use crate::client_registry::ClientRegistry;
use crate::client_timer::ClientTimerTable;

/// Role-owned client sessions and their timers, borrowed independently of models and file transfers.
pub struct ClientState {
    registry: RefCell<ClientRegistry>,
    timers: ClientTimerTable,
}

impl ClientState {
    /// Creates an empty role-local client owner store with no retained model identities and no armed timers.
    pub fn new() -> Self {
        Self {
            registry: RefCell::new(ClientRegistry::default()),
            timers: ClientTimerTable::default(),
        }
    }

    /// The timers of every registered client.
    pub fn timers(&self) -> &ClientTimerTable {
        &self.timers
    }

    /// Lends the client cell so joint operations can acquire and release stores in order.
    pub fn registry(&self) -> &RefCell<ClientRegistry> {
        &self.registry
    }

    /// Rejects even nested reads before a shared or joint client operation.
    pub fn assert_registry_unborrowed(&self) {
        debug_assert!(
            self.registry
                .try_borrow_mut()
                .is_ok(),
            "nested client registry access"
        );
    }

    /// Borrows models then clients for one short shared operation, releasing clients before models.
    /// Debug builds reject nested access to either store; callbacks and owner destruction follow release.
    pub fn with_registry_and_clients<R>(
        &self,
        mux: &MuxState,
        f: impl FnOnce(&ModelRegistry, &ClientRegistry) -> R,
    ) -> R {
        // Step 1: acquire models before clients, preserving the joint-borrow invariant.
        mux.assert_registry_unborrowed();
        self.assert_registry_unborrowed();
        let models = mux
            .registry()
            .borrow();
        let clients = self
            .registry
            .borrow();
        let result = f(&models, &clients);
        // Step 2: release in reverse order before the caller can run effects.
        drop(clients);
        drop(models);
        result
    }

    /// Borrows models then clients exclusively; callbacks and removed-owner destruction follow release.
    pub(crate) fn with_registry_and_clients_mut<R>(
        &self,
        mux: &MuxState,
        f: impl FnOnce(&mut ModelRegistry, &mut ClientRegistry) -> R,
    ) -> R {
        // Step 1: acquire both stores in the same order as shared joint operations.
        let mut models = mux
            .registry()
            .borrow_mut();
        let mut clients = self
            .registry
            .borrow_mut();
        let result = f(&mut models, &mut clients);
        // Step 2: release in reverse order before the caller can run effects.
        drop(clients);
        drop(models);
        result
    }
}

impl Default for ClientState {
    fn default() -> Self {
        Self::new()
    }
}
