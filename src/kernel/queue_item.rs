//! Shared command-queue item identity and successful execution flow.
//! Item allocation and queue orchestration stay with the command queue.

use std::num::NonZeroU64;

/// How a command or queue callback ended when it did not fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueFlow {
    /// Done; the queue goes on with the next item.
    Normal,
    /// Not done: the item stays at the head of its queue until continued.
    Wait,
    /// Done, returned as the client leaves (detach, suspend); the queue
    /// treats it as [`QueueFlow::Normal`].
    Stop,
}

/// Process-local identity for a queue item, retained after its pointer expires.
/// IDs are nonzero and never reused, including after an item leaves storage.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(transparent)]
pub struct QueueItemId(NonZeroU64);

impl QueueItemId {
    /// Only the command queue's allocator mints values.
    pub const fn from_raw(raw: NonZeroU64) -> Self {
        Self(raw)
    }
}
