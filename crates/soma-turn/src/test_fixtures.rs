use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::Wake;

/// Shared by a test and its waker to observe notifications without running an executor.
#[derive(Default)]
pub(crate) struct WakeCount {
    count: AtomicUsize,
}

impl WakeCount {
    /// Returns the number of notifications delivered to this waker.
    pub(crate) fn count(&self) -> usize {
        self.count
            .load(Ordering::Relaxed)
    }
}

impl Wake for WakeCount {
    fn wake(self: Arc<Self>) {
        self.count
            .fetch_add(1, Ordering::Relaxed);
    }
}
