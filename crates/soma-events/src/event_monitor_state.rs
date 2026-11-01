use std::cell::RefCell;

use soma_kernel::model_key::MonitorKey;
use soma_slots::slot_map::SlotMap;

use crate::monitor::monitor_set::MonitorSet;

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

impl Default for EventMonitorState {
    fn default() -> Self {
        Self::new()
    }
}
