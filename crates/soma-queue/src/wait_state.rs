use std::cell::RefCell;

use crate::wait_for_state::WaitForState;

/// Role-owned wait completion senders, borrowed independently of command queues and their receivers.
pub struct WaitState {
    records: RefCell<WaitForState>,
}

impl WaitState {
    /// Creates empty role-local channels and event registrations, independently of command queue storage.
    pub fn new() -> Self {
        Self {
            records: RefCell::new(WaitForState::default()),
        }
    }

    /// Lends wait storage; completion sends and sink cleanup must follow borrow release.
    pub fn records(&self) -> &RefCell<WaitForState> {
        &self.records
    }

    /// Runs one short exclusive wait-storage step; completion sends and sink cleanup follow release.
    pub fn with_records_mut<R>(&self, use_state: impl FnOnce(&mut WaitForState) -> R) -> R {
        use_state(
            &mut self
                .records
                .borrow_mut(),
        )
    }
}

impl Default for WaitState {
    fn default() -> Self {
        Self::new()
    }
}
