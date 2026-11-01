//! Fresh item identities for this crate's wait-state tests.

use std::array;

use soma_kernel::queue_item::QueueItemId;

use crate::queue_item::allocate_queue_item_id;

/// `N` fresh, distinct item identities in allocation order that no store holds, for tests that only need names.
pub(crate) fn item_ids<const N: usize>() -> [QueueItemId; N] {
    array::from_fn(|_| allocate_queue_item_id())
}
