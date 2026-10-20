use super::monitor_set::MonitorItems;
use super::monitor_targets::MonitorTargetKey;
use crate::app::core::test_support::test_core;
use crate::app::{CoreOwner, core::CoreState};
use crate::events::payload::NotificationData;
use bstr::BString;

/// Names in the storage order consumed by each scan.
pub(super) fn walked_names(items: &mut MonitorItems) -> Vec<Vec<u8>> {
    items
        .entries()
        .iter()
        .map(|item| {
            item.name()
                .to_vec()
        })
        .collect()
}

pub(super) fn key(id: u32, idx: u32) -> MonitorTargetKey {
    MonitorTargetKey {
        id,
        idx,
    }
}

pub(crate) struct RegistryTurn {
    _core: CoreOwner,
}

impl RegistryTurn {
    /// Borrows the role root kept alive for this event test.
    pub(crate) fn _core(&self) -> &CoreOwner {
        &self._core
    }
}

/// Installs an empty role root for one event test.
pub(crate) fn registry_turn() -> RegistryTurn {
    RegistryTurn {
        _core: test_core(),
    }
}

pub(in crate::events) fn visited(core: &CoreState, payload: &NotificationData) -> Vec<(BString, Vec<u8>)> {
    let mut items = Vec::new();
    for field in payload.public_fields() {
        items.push((
            field
                .name()
                .to_owned(),
            field
                .render(core.events_borrow())
                .into_owned(),
        ));
    }
    items
}
