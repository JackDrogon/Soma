use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

/// The result published by the role's job pass, after the job's stream and child have both ended or it was closed.
#[derive(Debug, Eq, PartialEq)]
pub enum JobOutcome {
    /// Normal completion transfers the output not already consumed by the job's owner.
    Finished {
        /// Unread output, preserving the child's raw bytes.
        output: Vec<u8>,
        /// Raw `waitpid()` status, not an exit code.
        status: i32,
    },
    /// The job was closed before its completion report was applied.
    Cancelled,
}

/// One job's completion subscription, without retaining its registry, task scope or role state.
///
/// The job record and this future share only the result slot, so the role can publish and release the job before
/// the command resumes. Dropping this future abandons the subscription without cancelling the job.
#[must_use = "await the completion or drop it to abandon the subscription"]
pub struct JobCompletion {
    slot: Rc<CompletionSlot>,
}

impl JobCompletion {
    /// Shares the job's result slot with its sole waiter.
    pub(crate) fn new(slot: Rc<CompletionSlot>) -> Self {
        Self {
            slot,
        }
    }
}

impl Future for JobCompletion {
    type Output = JobOutcome;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = self
            .slot
            .state
            .borrow_mut();
        if let Some(outcome) = state
            .outcome
            .take()
        {
            return Poll::Ready(outcome);
        }
        let previous = state
            .waker
            .replace(
                context
                    .waker()
                    .clone(),
            );
        drop(state);
        drop(previous);
        Poll::Pending
    }
}

/// Shared only by a job record and its completion future; no resource or role ownership crosses the wait.
#[derive(Default)]
pub(crate) struct CompletionSlot {
    state: RefCell<CompletionState>,
}

/// The single publication and the most recently polled waiter.
#[derive(Default)]
struct CompletionState {
    outcome: Option<JobOutcome>,
    waker: Option<Waker>,
}

impl CompletionSlot {
    /// The job's own reference does not count as a subscription once the future has been dropped.
    pub(crate) fn subscribed(self: &Rc<Self>) -> bool {
        Rc::strong_count(self) > 1
    }

    /// Publishes from the job pass, ending the slot borrow before waking the command.
    pub(crate) fn publish(&self, outcome: JobOutcome) {
        let waker = {
            let mut state = self
                .state
                .borrow_mut();
            state.outcome = Some(outcome);
            state
                .waker
                .take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::Wake;

    use super::*;

    /// Shared with the standard thread-safe waker so replacement and publication wakes can be counted.
    #[derive(Default)]
    struct WakeCount(AtomicUsize);

    impl Wake for WakeCount {
        fn wake(self: Arc<Self>) {
            self.0
                .fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn publication_wakes_only_the_latest_waiter() {
        let slot = Rc::default();
        let mut completion = JobCompletion::new(Rc::clone(&slot));
        let previous = Arc::new(WakeCount::default());
        let current = Arc::new(WakeCount::default());
        for wakes in [&previous, &current] {
            let waker = Waker::from(Arc::clone(wakes));
            let mut context = Context::from_waker(&waker);
            assert!(
                Pin::new(&mut completion)
                    .poll(&mut context)
                    .is_pending()
            );
        }

        slot.publish(JobOutcome::Cancelled);

        assert_eq!(
            previous
                .0
                .load(Ordering::Relaxed),
            0
        );
        assert_eq!(
            current
                .0
                .load(Ordering::Relaxed),
            1
        );
        let mut context = Context::from_waker(Waker::noop());
        assert_eq!(Pin::new(&mut completion).poll(&mut context), Poll::Ready(JobOutcome::Cancelled));
    }

    #[test]
    fn publication_before_the_first_poll_keeps_the_outcome() {
        let slot = Rc::default();
        let mut completion = JobCompletion::new(Rc::clone(&slot));
        slot.publish(JobOutcome::Finished {
            output: b"result\0\xff".to_vec(),
            status: 7 << 8,
        });

        let mut context = Context::from_waker(Waker::noop());
        assert_eq!(
            Pin::new(&mut completion).poll(&mut context),
            Poll::Ready(JobOutcome::Finished {
                output: b"result\0\xff".to_vec(),
                status: 7 << 8,
            })
        );
    }
}
