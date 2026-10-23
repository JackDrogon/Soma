use std::cell::RefCell;

use crate::events::monitor::MonitorSet;
use crate::kernel::model_key::MonitorKey;
use crate::kernel::slots::SlotMap;

/// Role-owned monitor sets, kept separate from the later-dropped event dispatch state.
pub struct EventMonitorState {
    registry: RefCell<SlotMap<MonitorKey, MonitorSet>>,
}

impl EventMonitorState {
    /// Creates an empty role-local monitor owner store without arming deadlines.
    pub fn new() -> Self {
        Self {
            registry: RefCell::new(SlotMap::new()),
        }
    }

    /// Lends monitor storage without carrying its borrow across callbacks or owner destruction.
    pub(crate) fn registry(&self) -> &RefCell<SlotMap<MonitorKey, MonitorSet>> {
        &self.registry
    }
}
