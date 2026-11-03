use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

/// Creates the two ends of one result handed from finishing code to its sole waiting future.
/// Dropping the completer unfired yields `None`; dropping the completion abandons the result.
/// Both ends stay on the thread that created them, independently of any executor.
///
/// # Examples
///
/// ```
/// use std::future::Future;
/// use std::pin::Pin;
/// use std::task::{Context, Poll, Waker};
///
/// use soma_turn::completion;
///
/// let (finisher, mut wait) = completion::completion();
/// finisher.complete(42);
/// let mut context = Context::from_waker(Waker::noop());
/// assert_eq!(Pin::new(&mut wait).poll(&mut context), Poll::Ready(Some(42)));
/// ```
pub fn completion<T>() -> (Completer<T>, Completion<T>) {
    // Only the finishing end and its single waiter share the result and wake registration.
    let slot = Rc::new(RefCell::new(Slot {
        result: None,
        waker: None,
    }));
    (
        Completer {
            slot: Some(Rc::clone(&slot)),
        },
        Completion {
            slot,
        },
    )
}

/// The finishing end; dropping it unfired completes the waiter with `None`.
#[derive(Debug)]
pub struct Completer<T> {
    slot: Option<Rc<RefCell<Slot<T>>>>,
}

impl<T> Completer<T> {
    /// Hands the result to the waiter, or discards it if that waiter was abandoned.
    pub fn complete(mut self, value: T) {
        self.finish(Some(value));
    }

    /// Whether the waiter was dropped, allowing an owner to replace an abandoned subscription.
    #[must_use]
    pub fn is_abandoned(&self) -> bool {
        let slot = self
            .slot
            .as_ref()
            .expect("a live completer owns its slot");
        Rc::strong_count(slot) == 1
    }

    /// Takes publication ownership once, whether completed explicitly or by destruction.
    fn finish(&mut self, result: Option<T>) {
        let Some(slot) = self
            .slot
            .take()
        else {
            return;
        };
        if Rc::strong_count(&slot) == 1 {
            return;
        }

        let waker = {
            let mut state = slot.borrow_mut();
            state.result = Some(result);
            state
                .waker
                .take()
        };

        // A waker may reenter the waiter, so publication must release the slot borrow first.
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T> Drop for Completer<T> {
    fn drop(&mut self) {
        self.finish(None);
    }
}

/// The waiting end; dropping it abandons the result without cancelling the work.
/// After delivering the result, subsequent polls return `None`.
#[must_use = "await the completion or drop it to abandon the result"]
#[derive(Debug)]
pub struct Completion<T> {
    slot: Rc<RefCell<Slot<T>>>,
}

impl<T> Future for Completion<T> {
    type Output = Option<T>;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let mut slot = self
            .slot
            .borrow_mut();
        if let Some(result) = slot
            .result
            .take()
        {
            slot.result = Some(None);
            return Poll::Ready(result);
        }

        let previous = slot
            .waker
            .replace(
                context
                    .waker()
                    .clone(),
            );
        drop(slot);
        drop(previous);
        Poll::Pending
    }
}

impl<T> Drop for Completion<T> {
    fn drop(&mut self) {
        let (result, waker) = {
            let mut slot = self
                .slot
                .borrow_mut();
            (
                slot.result
                    .take(),
                slot.waker
                    .take(),
            )
        };

        // Destructors of the payload or waker can themselves finish other work.
        drop(result);
        drop(waker);
    }
}

/// `None` is pending; a published `None` means the finishing end was dropped or its result was consumed.
#[derive(Debug)]
struct Slot<T> {
    result: Option<Option<T>>,
    waker: Option<Waker>,
}

#[cfg(test)]
mod tests {
    use std::future;
    use std::sync::Arc;

    use async_task::Runnable;

    use super::*;
    use crate::test_fixtures::WakeCount;

    #[test]
    fn complete_before_first_poll_preserves_the_value() {
        let (finisher, mut wait) = completion();
        finisher.complete(b"result\0\xff".to_vec());

        let mut context = Context::from_waker(Waker::noop());
        assert_eq!(Pin::new(&mut wait).poll(&mut context), Poll::Ready(Some(b"result\0\xff".to_vec())));
        assert_eq!(Pin::new(&mut wait).poll(&mut context), Poll::Ready(None));
    }

    #[test]
    fn complete_after_poll_wakes_only_the_latest_waker() {
        let (finisher, mut wait) = completion();
        // Each waker shares its counter only with this test.
        let previous = Arc::new(WakeCount::default());
        let current = Arc::new(WakeCount::default());
        for count in [&previous, &current] {
            let waker = Waker::from(Arc::clone(count));
            assert!(
                Pin::new(&mut wait)
                    .poll(&mut Context::from_waker(&waker))
                    .is_pending()
            );
        }

        finisher.complete(42);

        assert_eq!(previous.count(), 0);
        assert_eq!(current.count(), 1);
        assert_eq!(Pin::new(&mut wait).poll(&mut Context::from_waker(Waker::noop())), Poll::Ready(Some(42)));
    }

    #[test]
    fn unfired_completer_wakes_waiter_with_none() {
        let (finisher, mut wait) = completion::<()>();
        // The test observes the same wake counter as the registered waker.
        let count = Arc::new(WakeCount::default());
        let waker = Waker::from(Arc::clone(&count));
        assert!(
            Pin::new(&mut wait)
                .poll(&mut Context::from_waker(&waker))
                .is_pending()
        );

        drop(finisher);

        assert_eq!(count.count(), 1);
        assert_eq!(Pin::new(&mut wait).poll(&mut Context::from_waker(&waker)), Poll::Ready(None));
    }

    #[test]
    fn unfired_completer_before_poll_is_ready_with_none() {
        let (finisher, mut wait) = completion::<()>();
        drop(finisher);

        assert_eq!(Pin::new(&mut wait).poll(&mut Context::from_waker(Waker::noop())), Poll::Ready(None));
    }

    #[test]
    fn abandoned_completion_releases_registration_and_discards_the_result() {
        let (finisher, mut wait) = completion();
        let slot = Rc::downgrade(&wait.slot);
        // The test retains the counter after the waiter's registration is destroyed.
        let count = Arc::new(WakeCount::default());
        let waker = Waker::from(Arc::clone(&count));
        assert!(
            Pin::new(&mut wait)
                .poll(&mut Context::from_waker(&waker))
                .is_pending()
        );
        assert!(!finisher.is_abandoned());

        drop(wait);
        assert!(finisher.is_abandoned());
        finisher.complete(42);

        assert_eq!(count.count(), 0);
        assert!(
            slot.upgrade()
                .is_none()
        );
    }

    #[test]
    fn waker_can_poll_the_result_and_complete_other_work_reentrantly() {
        let (finisher, wait) = completion();
        let (next, mut next_wait) = completion();
        // The test and the local task share only this waiter to exercise synchronous reentry from wake.
        let wait = Rc::new(RefCell::new(wait));
        let task_wait = Rc::clone(&wait);
        let mut has_polled = false;
        let resumed = future::poll_fn(move |context| {
            if !has_polled {
                has_polled = true;
                return Poll::Pending;
            }

            Pin::new(&mut *task_wait.borrow_mut()).poll(context)
        });
        // Deliberately run inline: production scheduling normally records a wake instead.
        let schedule = |runnable: Runnable| {
            runnable.run();
        };
        let (runnable, task) = async_task::spawn_local(
            async move {
                let result = resumed.await;

                next.complete(result);
            },
            schedule,
        );
        let waker = runnable.waker();
        runnable.run();
        assert!(
            Pin::new(&mut *wait.borrow_mut())
                .poll(&mut Context::from_waker(&waker))
                .is_pending()
        );

        finisher.complete(42);

        assert_eq!(
            Pin::new(&mut next_wait).poll(&mut Context::from_waker(Waker::noop())),
            Poll::Ready(Some(Some(42)))
        );
        drop(task);
    }
}
