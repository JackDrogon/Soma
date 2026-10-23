use std::cell::RefCell;

use crate::pending_work::PendingWork;
use crate::turn_queue::TurnQueue;

/// Role-local reclamation requests consumed only at safe turn boundaries.
/// Port of the deferred `event_once()` frees; queue commits precede the role wakeup.
pub struct DeferredFrees<T> {
    queue: RefCell<TurnQueue<T>>,
}

impl<T> Default for DeferredFrees<T> {
    fn default() -> Self {
        Self {
            queue: RefCell::new(TurnQueue::default()),
        }
    }
}

impl<T> DeferredFrees<T> {
    /// Queues one reclamation request before waking the role to reach its next safe point.
    pub fn push(&self, deferred: T, pending: &PendingWork) {
        // Step 1: release the queue borrow before a wake can observe the committed entry.
        self.queue
            .borrow_mut()
            .push(deferred);
        // Step 2: share the role's existing pending-work registration.
        pending.wake();
    }

    /// Freezes the eligible FIFO entries, capped by the caller's turn budget.
    pub fn turn_cutoff(&self, budget: usize) -> usize {
        self.queue
            .borrow()
            .turn_cutoff(budget)
    }

    /// Takes one eligible FIFO entry and spends one slot of the frozen turn count.
    pub fn pop(&self, remaining: &mut usize) -> Option<T> {
        self.queue
            .borrow_mut()
            .pop_before_cutoff(remaining)
    }
}
