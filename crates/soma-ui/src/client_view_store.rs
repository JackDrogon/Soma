use std::cell::RefCell;

use soma_kernel::model_key::ClientKey;
use soma_slots::companion_slots::CompanionSlots;

use crate::client_view::ClientViewState;

/// Role-owned client presentation companions, dropped after client terminal and input owners.
pub struct ClientViewStore {
    records: RefCell<CompanionSlots<ClientKey, ClientViewState>>,
}

impl ClientViewStore {
    /// Creates empty client companions without borrowing clients or allocating per-client state.
    pub fn new() -> Self {
        Self {
            records: RefCell::new(CompanionSlots::default()),
        }
    }

    /// Registers presentation at client creation without running callbacks under the store borrow.
    pub fn register(&self, key: ClientKey) {
        let mut records = self
            .records
            .borrow_mut();
        records
            .register(key, ClientViewState::default())
            .expect("client view already registered");
    }

    /// Transfers presentation ownership so callbacks and destruction run after the store borrow.
    pub fn take(&self, key: ClientKey) -> Option<ClientViewState> {
        self.records
            .borrow_mut()
            .take(key)
    }

    /// Lends the companion cell without carrying its borrow across callbacks or owner destruction.
    pub(crate) fn records(&self) -> &RefCell<CompanionSlots<ClientKey, ClientViewState>> {
        &self.records
    }

    /// Rejects hidden nested reads before acquiring presentation companions.
    pub(crate) fn assert_unborrowed(&self) {
        debug_assert!(
            self.records
                .try_borrow_mut()
                .is_ok(),
            "nested client view access"
        );
    }
}

impl Default for ClientViewStore {
    fn default() -> Self {
        Self::new()
    }
}
