//! Role-owned monitor-set storage under generational identities.

use crate::events::monitor::MonitorSet;
use crate::kernel::model_key::MonitorKey;
use crate::kernel::owners::Owners;

/// Owns registered monitor sets independently of report delivery.
#[derive(Default)]
pub(crate) struct MonitorRegistry {
    monitors: Owners<MonitorKey, MonitorSet>,
}

impl MonitorRegistry {
    /// Owns a monitor-set allocation under a fresh generational key without scanning it.
    pub(crate) fn insert_monitor(&mut self, value: Box<MonitorSet>) -> MonitorKey {
        self.monitors
            .insert(value)
    }

    /// Exclusively borrows monitor state; stale or removed keys yield `None`.
    pub(crate) fn monitor_mut(&mut self, key: MonitorKey) -> Option<&mut MonitorSet> {
        self.monitors
            .get_mut(key)
    }

    /// Detaches monitor storage, or `None` for a stale/removed key; drop it after releasing the borrow.
    pub(crate) fn remove_monitor(&mut self, key: MonitorKey) -> Option<Box<MonitorSet>> {
        self.monitors
            .remove(key)
    }
}
