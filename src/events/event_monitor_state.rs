use std::cell::RefCell;

use crate::events::monitor::MonitorRegistry;

/// Role-owned monitor sets, kept separate from the later-dropped event dispatch state.
pub struct EventMonitorState {
    registry: RefCell<MonitorRegistry>,
}

impl EventMonitorState {
    /// Creates an empty role-local monitor owner store without arming deadlines.
    pub fn new() -> Self {
        Self {
            registry: RefCell::new(MonitorRegistry::default()),
        }
    }

    /// Lends monitor storage without carrying its borrow across callbacks or owner destruction.
    pub(crate) fn registry(&self) -> &RefCell<MonitorRegistry> {
        &self.registry
    }
}
