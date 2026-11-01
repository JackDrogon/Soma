use std::cell::RefCell;

use soma_kernel::model_key::WindowKey;
use soma_slots::companion_slots::CompanionSlots;

use crate::window_ui::WindowUi;

/// Role-owned window presentation companions, kept separate from the later-dropped pane state.
pub struct WindowUiState {
    records: RefCell<CompanionSlots<WindowKey, WindowUi>>,
}

impl WindowUiState {
    /// Creates empty role-owned window companions; model registration populates them later.
    pub fn new() -> Self {
        Self {
            records: RefCell::new(CompanionSlots::default()),
        }
    }

    /// Registers presentation before model creation completes; duplicate generations are an invariant error.
    pub fn register(&self, key: WindowKey) {
        let mut records = self
            .records
            .borrow_mut();
        records
            .register(key, WindowUi::default())
            .expect("window ui record already registered");
    }

    /// Transfers presentation ownership; cancellation runs after the store borrow ends.
    pub fn take(&self, key: WindowKey) -> Option<WindowUi> {
        self.records
            .borrow_mut()
            .take(key)
    }

    /// Lends the companion cell without moving borrow or menu cancellation boundaries.
    pub(crate) fn records(&self) -> &RefCell<CompanionSlots<WindowKey, WindowUi>> {
        &self.records
    }
}

impl Default for WindowUiState {
    fn default() -> Self {
        Self::new()
    }
}
