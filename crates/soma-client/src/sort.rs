use std::cmp::Reverse;

use bstr::BString;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::model_key::ClientKey;
use soma_kernel::sort::{Primary, Rank, SortCriteria, SortOrder};

use crate::client_registry::ClientRegistry;

/// Snapshots ranks only for active attached clients without UNATTACHED flags.
/// Dimensions, creation time or reverse activity time form the primary key;
/// raw client names break ties. The caller sorts these owned values after the
/// registry borrow, so this function neither reorders nor retains clients.
pub fn client_ranks(registry: &ClientRegistry, criteria: &SortCriteria) -> Vec<(ClientKey, Rank)> {
    let mut ranked = Vec::new();
    for key in registry.client_keys() {
        let Some(client) = registry.active_client(key) else {
            continue;
        };
        let flags = client.flags();
        if flags.intersects(ClientFlags::UNATTACHED) || !flags.intersects(ClientFlags::ATTACHED) {
            continue;
        }
        let size = client
            .tty()
            .size();
        let created = client.creation_time();
        let active = client.activity_time();
        let name = BString::from(client.name());
        let primary = match criteria.order() {
            SortOrder::SORT_SIZE => Primary::Extent(size.width, size.height),
            SortOrder::SORT_CREATION => Primary::Created(created),
            SortOrder::SORT_ACTIVITY => Primary::Activity(Reverse(active)),
            _ => Primary::Empty,
        };
        ranked.push((key, (primary, name)));
    }
    ranked
}
