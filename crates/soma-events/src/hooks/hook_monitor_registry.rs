//! Events-owned registration records for monitored hook options.

use std::cell::{Ref, RefCell};

use soma_kernel::model_key::HookMonitorKey;
use soma_slots::slot_map::SlotMap;

use super::hook_monitor_state::HookMonitorState;

/// Port of the owned `hooks_monitor` records; callbacks and payloads name records without retaining them.
#[derive(Default)]
pub struct HookMonitorRegistry {
    records: RefCell<SlotMap<HookMonitorKey, HookMonitorState>>,
}

impl HookMonitorRegistry {
    /// Registers metadata before installing callbacks that name its fresh generation.
    pub(super) fn insert(&self, state: HookMonitorState) -> HookMonitorKey {
        self.records
            .borrow_mut()
            .insert(state)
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
    pub(super) fn remove(&self, key: HookMonitorKey) -> HookMonitorState {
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
