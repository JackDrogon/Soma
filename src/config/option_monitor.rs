use crate::kernel::model_key::HookMonitorKey;

/// An option's sole release authority over an events-owned hook registration.
/// Port of `options_entry::monitor_data`; the owner releases it explicitly after its store borrow ends.
#[must_use]
#[derive(Debug)]
pub struct OptionMonitor {
    key: HookMonitorKey,
}

impl OptionMonitor {
    /// Transfers release authority for a registration issued by events.
    pub fn new(key: HookMonitorKey) -> Self {
        Self {
            key,
        }
    }

    /// Reads the generation identity without transferring release authority.
    pub fn key(&self) -> HookMonitorKey {
        self.key
    }
}
