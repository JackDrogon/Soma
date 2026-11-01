use bstr::BString;

use super::monitor_set::MonitorItems;
use super::monitor_targets::MonitorTargetKey;
use crate::events_borrow::EventsBorrow;
use crate::payload::notification_data::NotificationData;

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

pub(crate) fn visited(events: EventsBorrow<'_>, payload: &NotificationData) -> Vec<(BString, Vec<u8>)> {
    let mut items = Vec::new();
    for field in payload.public_fields() {
        items.push((
            field
                .name()
                .to_owned(),
            field
                .render(events)
                .into_owned(),
        ));
    }
    items
}
