use std::cell::RefCell;

use soma_id::model_key::MonitorKey;
use soma_slots::slot_map::SlotMap;

use crate::monitor::monitor_set::MonitorSet;
use crate::monitor::monitor_timer::MonitorTimerTable;

/// Role-owned monitor sets and their scan timers, kept separate from the later-dropped event dispatch state.
pub struct EventMonitorState {
    registry: RefCell<SlotMap<MonitorKey, MonitorSet>>,
    timers: MonitorTimerTable,
}

impl EventMonitorState {
    /// Creates an empty role-local monitor owner store without arming deadlines.
    pub fn new() -> Self {
        Self {
            registry: RefCell::new(SlotMap::new()),
            timers: MonitorTimerTable::default(),
        }
    }

    /// The scan timers of every registered monitor.
    pub fn timers(&self) -> &MonitorTimerTable {
        &self.timers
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
