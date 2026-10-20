use std::cell::RefCell;

use crate::kernel::DeferredFree;
use crate::runtime::pending_work::PendingWork;
use crate::runtime::turn_queue::TurnQueue;

/// Role-local reclamation requests consumed only at safe turn boundaries.
/// Port of the deferred `event_once()` frees; queue commits precede the role wakeup.
#[derive(Default)]
pub struct DeferredFrees {
    queue: RefCell<TurnQueue<DeferredFree>>,
}

impl DeferredFrees {
    /// Queues one reclamation request before waking the role to reach its next safe point.
    pub fn push(&self, deferred: DeferredFree, pending: &PendingWork) {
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
    pub fn pop(&self, remaining: &mut usize) -> Option<DeferredFree> {
        self.queue
            .borrow_mut()
            .pop_before_cutoff(remaining)
    }
}
