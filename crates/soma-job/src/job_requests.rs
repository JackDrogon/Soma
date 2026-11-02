use std::cell::RefCell;

use soma_runtime::pending_work::PendingWork;
use soma_runtime::turn_queue::TurnQueue;

use crate::job_registry::JobRequest;

/// Job requests raised while the job owners are not borrowed, applied by the role driver at its next turn.
#[derive(Default)]
pub struct JobRequests {
    // Requests hold only job identities, so queuing them does not move callback destruction.
    queue: RefCell<TurnQueue<JobRequest>>,
}

impl JobRequests {
    /// Creates an empty queue.
    pub fn new() -> Self {
        Self::default()
    }

    /// Lends the queue for the driver's turn-bounded draining.
    pub fn queue(&self) -> &RefCell<TurnQueue<JobRequest>> {
        &self.queue
    }

    /// Commits the request, then wakes the role so a waiting driver applies it.
    pub fn enqueue(&self, request: JobRequest, pending: &PendingWork) {
        self.queue
            .borrow_mut()
            .push(request);
        pending.wake();
    }
}
