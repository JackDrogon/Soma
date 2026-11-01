use std::cell::RefCell;

use soma_runtime::pending_work::PendingWork;
use soma_runtime::turn_queue::TurnQueue;

use crate::job_registry::JobRequest;
use crate::pane::pane_process_registry::PaneProcessRegistry;

/// Owned job operations deferred by synchronous callers to the role driver.
type JobRequestQueue = TurnQueue<JobRequest>;

/// Role-owned pane process companions and callback-free pending job operations.
pub struct ProcessState {
    pane_process: RefCell<PaneProcessRegistry>,
    // Requests hold only job identities, so grouping them does not move callback destruction.
    job_requests: RefCell<JobRequestQueue>,
}

impl ProcessState {
    /// Starts empty pane companion storage and a callback-free FIFO of deferred job operations.
    pub fn new() -> Self {
        Self {
            pane_process: RefCell::new(PaneProcessRegistry::default()),
            job_requests: RefCell::new(JobRequestQueue::default()),
        }
    }

    /// Lends the companion cell so joint operations can acquire and release stores in order.
    pub fn pane_process(&self) -> &RefCell<PaneProcessRegistry> {
        &self.pane_process
    }

    /// Rejects same-store reentry before either a shared or exclusive companion operation.
    /// Joint operations check every store before acquiring either guard.
    pub fn assert_pane_process_unborrowed(&self) {
        debug_assert!(
            self.pane_process
                .try_borrow_mut()
                .is_ok(),
            "nested pane process access"
        );
    }

    /// Lends the original FIFO cell without coupling its short borrow to pane process access.
    pub fn job_requests(&self) -> &RefCell<JobRequestQueue> {
        &self.job_requests
    }

    /// Commits a deferred operation before waking the same role waiter used by format starts.
    pub fn enqueue_job_request(&self, request: JobRequest, pending: &PendingWork) {
        self.job_requests
            .borrow_mut()
            .push(request);
        pending.wake();
    }
}

impl Default for ProcessState {
    fn default() -> Self {
        Self::new()
    }
}
