use std::cell::{Cell, RefCell};
#[cfg(test)]
use std::cell::{Ref, RefMut};
use std::collections::BTreeMap;

use soma_id::model_key::ClientKey;
use soma_id::queue_item::QueueItemId;
use soma_language::list_group_issuer::ListGroupIssuer;

use super::queue_item::{ItemLifecycle, QueueItem};
use crate::item_order::ItemOrder;
use crate::queue_owner::QueueOwner;

/// Queue storage owned by one role root.
/// Owns queue items independently of per-client ordering and process-local serials.
/// Effects run after its borrows end.
pub struct QueueStore {
    queues: RefCell<BTreeMap<QueueOwner, ItemOrder>>,
    items: RefCell<BTreeMap<QueueItemId, Box<QueueItem>>>,
    next_item_number: Cell<u32>,
    list_groups: ListGroupIssuer,
}

impl QueueStore {
    /// Creates empty item storage and the global queue with serials starting at one.
    /// Client queues are created lazily by queue orchestration.
    pub fn new() -> Self {
        Self {
            queues: RefCell::new(BTreeMap::from([(QueueOwner::Global, ItemOrder::default())])),
            items: RefCell::new(BTreeMap::new()),
            next_item_number: Cell::new(1),
            list_groups: ListGroupIssuer::new(),
        }
    }

    /// Borrows the owned queue items without changing their membership.
    #[cfg(test)]
    pub fn items(&self) -> Ref<'_, BTreeMap<QueueItemId, Box<QueueItem>>> {
        self.items
            .borrow()
    }

    /// Mutably borrows the owned queue items for an exclusive storage operation.
    #[cfg(test)]
    pub fn items_mut(&self) -> RefMut<'_, BTreeMap<QueueItemId, Box<QueueItem>>> {
        self.items
            .borrow_mut()
    }

    /// Borrows the role-local group issuer shared by parsing, copying and list concatenation.
    pub fn list_groups(&self) -> &ListGroupIssuer {
        &self.list_groups
    }

    /// Borrows an owned item for a non-reentrant read; `id` must still be live.
    /// The callback must not mutate item storage or retain the borrow for effects.
    pub fn with_item<R>(&self, id: QueueItemId, use_item: impl FnOnce(&QueueItem) -> R) -> R {
        let items = self
            .items
            .borrow();
        use_item(
            items
                .get(&id)
                .expect("queue item is no longer owned"),
        )
    }

    /// Mutates a live item while storage is exclusively borrowed.
    /// The callback must not re-enter item storage or release client pins here.
    pub fn with_item_mut<R>(&self, id: QueueItemId, use_item: impl FnOnce(&mut QueueItem) -> R) -> R {
        let mut items = self
            .items
            .borrow_mut();
        use_item(
            items
                .get_mut(&id)
                .expect("queue item is no longer owned"),
        )
    }

    /// Records a task wake only for a waiting live item; stale wakes have no effect.
    pub fn wake_item(&self, id: QueueItemId) {
        let mut items = self
            .items
            .borrow_mut();
        let Some(item) = items.get_mut(&id) else {
            return;
        };

        if item.lifecycle() == ItemLifecycle::Waiting {
            item.set_lifecycle(ItemLifecycle::Woken);
        }
    }

    /// Port of `cmdq_running()`: returns the selected item unless its queue is idle or waiting.
    pub fn running(&self, owner: QueueOwner) -> Option<QueueItemId> {
        let current = self.with_queue(owner, |queue| queue.current())?;
        (!self.with_item(current, QueueItem::is_waiting)).then_some(current)
    }

    /// Checks current identity without requiring a live item; waiting and continued items may both be current.
    /// Port of `cmdq` current-item validation; client liveness is sampled outside queue borrows.
    pub fn is_current(&self, id: QueueItemId, client_is_active: impl FnOnce(ClientKey) -> bool) -> bool {
        // Step 1: release item storage before the caller samples the owning client.
        let owner = self
            .items
            .borrow()
            .get(&id)
            .and_then(|item| item.queue_owner());
        let Some(owner) = owner else {
            return false;
        };
        if let QueueOwner::Client(client) = owner
            && !client_is_active(client)
        {
            return false;
        }
        // Step 2: recheck the live queue selection after client sampling.
        self.with_queue(owner, |queue| queue.current() == Some(id))
    }

    /// Borrows one queue, creating it if absent, for a non-reentrant ordering update.
    /// The callback must not re-enter queue storage or dispatch command effects.
    pub fn with_queue<R>(&self, owner: QueueOwner, use_queue: impl FnOnce(&mut ItemOrder) -> R) -> R {
        let mut queues = self
            .queues
            .borrow_mut();
        let queue = queues
            .entry(owner)
            .or_default();
        use_queue(queue)
    }

    /// Transfers an item's ownership to the role root before recording its queue order.
    /// Its process-local identity must not already exist in storage.
    pub fn insert_item(&self, item: Box<QueueItem>) {
        let id = item.id();
        let previous = self
            .items
            .borrow_mut()
            .insert(id, item);
        assert!(previous.is_none(), "queue item ID reused");
    }

    /// Removes a live item's ownership so pin and capture release happens after the borrow ends.
    /// Queue orchestration must remove its ordering entry separately.
    pub fn remove_item(&self, id: QueueItemId) -> Box<QueueItem> {
        self.items
            .borrow_mut()
            .remove(&id)
            .expect("queue item is no longer owned")
    }

    /// Removes later items in the same nonzero command group, preserving other groups.
    /// Port of `cmdq_remove_group()`; `id` must be queued. Returned owners are
    /// dropped by the caller after all queue and item borrows have ended.
    pub fn remove_group(&self, id: QueueItemId) -> Vec<QueueItem> {
        let (group, owner) = self.with_item(id, |item| {
            (
                item.group(),
                item.queue_owner()
                    .expect("item is not queued"),
            )
        });
        if group == 0 {
            return Vec::new();
        }
        let removed = self.with_queue(owner, |queue| {
            let items = self
                .items
                .borrow();
            let mut removed = Vec::new();
            let mut after_current = false;
            queue
                .items_mut()
                .retain(|queued| {
                    if *queued == id {
                        after_current = true;
                        return true;
                    }
                    if after_current
                        && items
                            .get(queued)
                            .expect("queued item is no longer owned")
                            .group()
                            == group
                    {
                        removed.push(*queued);
                        return false;
                    }
                    true
                });
            removed
        });
        let mut items = self
            .items
            .borrow_mut();
        removed
            .into_iter()
            .map(|id| {
                *items
                    .remove(&id)
                    .expect("queue item is no longer owned")
            })
            .collect()
    }

    /// Removes a client's drained queue; a still-populated queue fails its drop invariant.
    /// No item ownership is released by removing the ordering container.
    pub fn remove_client_queue(&self, client: ClientKey) {
        let queue = self
            .queues
            .borrow_mut()
            .remove(&QueueOwner::Client(client));
        drop(queue);
    }

    /// Consumes the next execution serial used by logs and control framing.
    /// Port of the wrapping `number` counter in tmux `cmdq_next()`.
    pub fn take_item_number(&self) -> u32 {
        let number = Cell::get(&self.next_item_number);
        // A long-lived server can exhaust the u32 queue-item serial.
        Cell::set(&self.next_item_number, number.wrapping_add(1));
        number
    }
}

impl Default for QueueStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use soma_slots::slot_map::SlotMap;

    use super::*;
    use crate::queue_item::{ItemLifecycle, QueueItemKind};
    use crate::queue_state::QueueState;

    #[test]
    fn wake_only_transitions_live_waiting_items_and_preserves_block_state() {
        let store = QueueStore::new();
        let item =
            QueueItem::allocate(b"wake", QueueItemKind::Continuation(None), 0, Rc::new(QueueState::default()));
        let id = item.id();
        store.insert_item(item);

        for lifecycle in [ItemLifecycle::Pending, ItemLifecycle::Woken] {
            store.with_item_mut(id, |item| item.set_lifecycle(lifecycle));
            store.wake_item(id);
            assert_eq!(store.with_item(id, |item| item.lifecycle()), lifecycle);
        }

        store.with_item_mut(id, |item| {
            item.set_lifecycle(ItemLifecycle::Waiting);
            item.open_block();
        });
        store.wake_item(id);
        assert_eq!(store.with_item(id, |item| item.lifecycle()), ItemLifecycle::Woken);
        assert!(store.with_item(id, QueueItem::has_open_block));
        store.with_item_mut(id, QueueItem::close_block);
        assert!(!store.with_item(id, QueueItem::has_open_block));
        drop(store.remove_item(id));
        store.wake_item(id);
    }

    #[test]
    fn running_requires_a_selected_nonwaiting_item_in_the_requested_queue() {
        let store = QueueStore::new();
        let client = SlotMap::<ClientKey, _>::new().insert(());
        for owner in [QueueOwner::Global, QueueOwner::Client(client)] {
            assert_eq!(store.running(owner), None);
            let item = QueueItem::allocate(
                b"running",
                QueueItemKind::Continuation(None),
                0,
                Rc::new(QueueState::default()),
            );
            let id = item.id();
            store.insert_item(item);
            store.with_queue(owner, |queue| queue.append(id));
            assert_eq!(store.running(owner), None);
            store.with_queue(owner, |queue| assert_eq!(queue.start_next(), Some(id)));
            assert_eq!(store.running(owner), Some(id));
            store.with_item_mut(id, |item| item.set_lifecycle(ItemLifecycle::Waiting));
            assert_eq!(store.running(owner), None);
            store.wake_item(id);
            assert_eq!(store.running(owner), Some(id));
            // Clearing the selection belongs to dispatch completion, not to this read rule.
            store.with_queue(owner, |queue| queue.remove(id));
            drop(store.remove_item(id));
        }
    }

    /// Current selection ignores lifecycle, rejects inactive clients, and samples clients without an item borrow.
    #[test]
    fn current_item_requires_a_live_owner_and_current_queue_selection() {
        let store = QueueStore::new();
        let client = SlotMap::<ClientKey, _>::new().insert(());
        for owner in [QueueOwner::Global, QueueOwner::Client(client)] {
            let mut item = QueueItem::allocate(
                b"current",
                QueueItemKind::Continuation(None),
                0,
                Rc::new(QueueState::default()),
            );
            let id = item.id();
            item.set_lifecycle(ItemLifecycle::Waiting);
            store.insert_item(item);
            assert!(!store.is_current(id, |_| panic!("unqueued items have no client sample")));
            store.with_item_mut(id, |item| {
                item.attach_queue(None, None, owner);
            });
            assert!(!store.is_current(id, |_| true));
            store.with_queue(owner, |queue| {
                queue.append(id);
                assert_eq!(queue.start_next(), Some(id));
            });
            assert!(store.is_current(id, |key| {
                assert_eq!(key, client);
                store.with_item_mut(id, |item| assert!(item.is_waiting()));
                true
            }));
            assert_eq!(store.is_current(id, |_| false), owner == QueueOwner::Global);
            store.wake_item(id);
            assert!(store.is_current(id, |_| true));
            store.with_queue(owner, |queue| {
                queue.remove(id);
                assert_eq!(queue.start_next(), None);
            });
            assert!(!store.is_current(id, |_| true));
            drop(store.remove_item(id));
            assert!(!store.is_current(id, |_| panic!("removed items have no client sample")));
        }
    }
}
