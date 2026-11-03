use std::cell::RefCell;
use std::rc::Rc;

use soma_id::model_key::PaneKey;
use soma_resource::io::Io;
use soma_slots::companion_slots::CompanionSlots;
use soma_turn::condition::Conditions;

use crate::pane_io::PaneIo;

/// Stream companions of panes: O(1) storage that never issues pane keys or retains model pins.
pub type PaneStreams = CompanionSlots<PaneKey, PaneIo>;

/// The role's pane streams behind a cell, borrowed only for one short operation at a time.
#[derive(Default)]
pub struct PaneStreamState {
    streams: RefCell<PaneStreams>,
    // Shared with the role root and waiting stream tasks, which must not retain the role root.
    io: Rc<Io>,
    gates: Rc<Conditions>,
}

impl PaneStreamState {
    /// Creates empty pane companions backed by the role's resource table and a fresh condition table.
    pub fn new(io: Rc<Io>) -> Self {
        Self {
            streams: RefCell::default(),
            io,
            gates: Rc::default(),
        }
    }

    /// Shares the resource table with independently waiting I/O loop and session tasks.
    pub fn io(&self) -> &Rc<Io> {
        &self.io
    }

    /// Shares read conditions with sessions without retaining the role root.
    pub fn gates(&self) -> &Rc<Conditions> {
        &self.gates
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
