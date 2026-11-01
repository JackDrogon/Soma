use std::collections::VecDeque;

use soma_kernel::queue_item::QueueItemId;

/// Front-to-back ordering for a client or global command queue.
/// Mirrors tmux's `struct cmdq_list`; item ownership stays with the caller,
/// and the ordering entries must be drained before this container is dropped.
#[derive(Default)]
pub struct ItemOrder {
    /// The item `cmdq_next` is running or waiting on; none otherwise.
    current: Option<QueueItemId>,
    items: VecDeque<QueueItemId>,
}

impl ItemOrder {
    /// Borrows the queue's front-to-back item identities.
    pub fn items(&self) -> &VecDeque<QueueItemId> {
        &self.items
    }

    /// Mutably borrows item order without transferring ownership of the queued items.
    pub fn items_mut(&mut self) -> &mut VecDeque<QueueItemId> {
        &mut self.items
    }

    /// The selected front item, retained during waits; `None` when the queue has no current selection.
    pub fn current(&self) -> Option<QueueItemId> {
        self.current
    }

    /// Locates an insertion/removal anchor that must still belong to this queue.
    /// A missing identity is an internal ownership violation.
    pub fn position(&self, item: QueueItemId) -> usize {
        self.items
            .iter()
            .position(|queued| *queued == item)
            .expect("queued item missing from its queue")
    }

    /// Appends an already-owned item's ordering entry without changing the current selection.
    pub fn append(&mut self, item: QueueItemId) {
        self.items
            .push_back(item);
    }

    /// Inserts an already-owned item at a queue offset, preserving all other entries' order.
    /// # Panics
    /// Panics if `position` exceeds the queue length.
    pub fn insert(&mut self, position: usize, item: QueueItemId) {
        self.items
            .insert(position, item);
    }

    /// Marks the front item current without removing it, as in `cmdq_next()`.
    /// Clears the current identity and returns `None` when the queue is empty.
    pub fn start_next(&mut self) -> Option<QueueItemId> {
        self.current = self
            .items
            .front()
            .copied();
        self.current
    }

    /// Removes only the ordering entry; the caller releases item ownership outside storage borrows.
    /// # Panics
    /// Panics if the item no longer belongs to this queue.
    pub fn remove(&mut self, item: QueueItemId) {
        self.items
            .remove(self.position(item));
    }
}

impl Drop for ItemOrder {
    /// Enforces tmux `cmdq_free()`'s empty-queue precondition before storage disappears.
    fn drop(&mut self) {
        if !self
            .items
            .is_empty()
        {
            soma_platform::fatalx!("queue not empty");
        }
    }
}
