use std::cell::RefCell;

use soma_id::model_key::PaneKey;
use soma_slots::companion_slots::CompanionSlots;

use super::pane_io::PaneIo;

/// Stream companions of panes: O(1) storage that never issues pane keys or retains model pins.
pub type PaneStreams = CompanionSlots<PaneKey, PaneIo>;

/// The role's pane streams behind a cell, borrowed only for one short operation at a time.
#[derive(Default)]
pub struct PaneStreamState {
    streams: RefCell<PaneStreams>,
}

impl PaneStreamState {
    /// Creates an empty stream table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Lends the cell without a guard so callers choose shared or exclusive access.
    pub fn streams(&self) -> &RefCell<PaneStreams> {
        &self.streams
    }

    /// Debug builds reject nested access, so a hidden lookup cannot later become a conflicting mutation.
    pub fn assert_unborrowed(&self) {
        debug_assert!(
            self.streams
                .try_borrow_mut()
                .is_ok(),
            "nested pane stream access"
        );
    }
}
