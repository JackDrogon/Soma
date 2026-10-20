//! Events-owned registration records for monitored hook options.

use super::hook_monitor_state::HookMonitorState;
use crate::kernel::model_key::HookMonitorKey;
use crate::kernel::owners::Owners;
use std::cell::{Ref, RefCell};

/// Port of the owned `hooks_monitor` records; callbacks and payloads name records without retaining them.
#[derive(Default)]
pub struct HookMonitorRegistry {
    records: RefCell<Owners<HookMonitorKey, HookMonitorState>>,
}

impl HookMonitorRegistry {
    /// Registers metadata before installing callbacks that name its fresh generation.
    pub(super) fn insert(&self, state: HookMonitorState) -> HookMonitorKey {
        self.records
            .borrow_mut()
            .insert(Box::new(state))
    }

    /// Borrows live metadata; callers end this borrow before dispatch or registration teardown.
    pub(super) fn get(&self, key: HookMonitorKey) -> Option<Ref<'_, HookMonitorState>> {
        Ref::filter_map(
            self.records
                .borrow(),
            |records| records.get(key),
        )
        .ok()
    }

    /// Takes the record before its sink or set can re-enter the registry during release.
    pub(super) fn remove(&self, key: HookMonitorKey) -> Box<HookMonitorState> {
        self.records
            .borrow_mut()
            .remove(key)
            .expect("hook monitor lease names a live registration")
    }

    /// Snapshots live keys in registry storage order for orderly shutdown.
    pub fn keys(&self) -> Vec<HookMonitorKey> {
        self.records
            .borrow()
            .keys()
            .collect()
    }
}
