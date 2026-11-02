use std::cell::RefCell;
use std::future::{self, Future};
use std::mem;
use std::task::{Poll, Waker};

use soma_slots::slot_map::SlotMap;

soma_slots::key_type! {
    /// A non-owning condition identity, valid only in the table that issued it.
    pub struct CondRef;
}

/// Role-local wait registrations kept outside the state inspected by their predicates.
/// Waiters can retain a condition key across `.await` without retaining a domain `RefCell` borrow.
#[derive(Default)]
pub struct Conditions {
    waiters: RefCell<SlotMap<CondRef, Vec<Waker>>>,
}

impl Conditions {
    /// Issues a new condition with no waiters.
    pub fn insert(&self) -> CondRef {
        self.waiters
            .borrow_mut()
            .insert(Vec::new())
    }

    /// Removes a condition and wakes every waiter; stale keys cannot reach a replacement condition.
    pub fn remove(&self, cond: CondRef) {
        let waiters = self
            .waiters
            .borrow_mut()
            .remove(cond);
        if let Some(waiters) = waiters {
            // The key is already gone if waking reenters the table.
            for waker in waiters {
                waker.wake();
            }
        }
    }

    /// Wakes current waiters after releasing the table borrow; an unknown key is a no-op.
    pub fn notify(&self, cond: CondRef) {
        let waiters = {
            let mut table = self
                .waiters
                .borrow_mut();
            let Some(waiters) = table.get_mut(cond) else {
                return;
            };
            mem::take(waiters)
        };
        for waker in waiters {
            waker.wake();
        }
    }

    /// Checks `pred` before registering a wait, and checks again on every poll.
    /// The predicate runs outside the table borrow. A removed condition also completes the wait;
    /// its owner's scope decides what happens next.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::cell::Cell;
    /// use std::pin::pin;
    /// use std::task::Context;
    ///
    /// use soma_turn::condition::Conditions;
    ///
    /// # use std::future::Future;
    /// # use std::task::Waker;
    /// let conditions = Conditions::default();
    /// let cond = conditions.insert();
    /// let ready = Cell::new(false);
    /// let mut wait = pin!(conditions.until(cond, || ready.get()));
    /// # let mut context = Context::from_waker(Waker::noop());
    /// assert!(
    ///     wait.as_mut()
    ///         .poll(&mut context)
    ///         .is_pending()
    /// );
    /// ready.set(true);
    /// conditions.notify(cond);
    /// assert!(
    ///     wait.as_mut()
    ///         .poll(&mut context)
    ///         .is_ready()
    /// );
    /// ```
    pub fn until<'a>(
        &'a self,
        cond: CondRef,
        mut pred: impl FnMut() -> bool + 'a,
    ) -> impl Future<Output = ()> + 'a {
        future::poll_fn(move |context| {
            if pred() {
                return Poll::Ready(());
            }
            let mut table = self
                .waiters
                .borrow_mut();
            let Some(waiters) = table.get_mut(cond) else {
                return Poll::Ready(());
            };
            if !waiters
                .iter()
                .any(|waker| waker.will_wake(context.waker()))
            {
                waiters.push(
                    context
                        .waker()
                        .clone(),
                );
            }
            Poll::Pending
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::pin::pin;
    use std::sync::Arc;
    use std::task::Context;

    use super::*;
    use crate::test_fixtures::WakeCount;

    #[test]
    fn true_predicate_completes_on_first_poll_without_registering() {
        let conditions = Conditions::default();
        let cond = conditions.insert();
        // Waker owns the same counter the test reads after notification.
        let count = Arc::new(WakeCount::default());
        let waker = Waker::from(Arc::clone(&count));
        let mut context = Context::from_waker(&waker);
        let mut wait = pin!(conditions.until(cond, || true));
        assert!(
            wait.as_mut()
                .poll(&mut context)
                .is_ready()
        );
        conditions.notify(cond);
        assert_eq!(count.count(), 0);
    }

    #[test]
    fn false_predicate_waits_and_duplicate_wakers_are_registered_once() {
        let conditions = Conditions::default();
        let cond = conditions.insert();
        let ready = Cell::new(false);
        // Waker owns the same counter the test reads after notification.
        let count = Arc::new(WakeCount::default());
        let waker = Waker::from(Arc::clone(&count));
        let mut context = Context::from_waker(&waker);
        let mut wait = pin!(conditions.until(cond, || ready.get()));
        assert!(
            wait.as_mut()
                .poll(&mut context)
                .is_pending()
        );
        assert!(
            wait.as_mut()
                .poll(&mut context)
                .is_pending()
        );
        conditions.notify(cond);
        assert_eq!(count.count(), 1);
        conditions.notify(cond);
        assert_eq!(count.count(), 1);
        assert!(
            wait.as_mut()
                .poll(&mut context)
                .is_pending()
        );
        ready.set(true);
        conditions.notify(cond);
        assert_eq!(count.count(), 2);
        assert!(
            wait.as_mut()
                .poll(&mut context)
                .is_ready()
        );
    }

    #[test]
    fn notify_before_first_poll_does_not_lose_a_state_change() {
        let conditions = Conditions::default();
        let cond = conditions.insert();
        let ready = Cell::new(false);
        let mut wait = pin!(conditions.until(cond, || ready.get()));
        ready.set(true);
        conditions.notify(cond);
        // Waker owns the same counter the test reads after the level-triggered check.
        let count = Arc::new(WakeCount::default());
        let waker = Waker::from(Arc::clone(&count));
        assert!(
            wait.as_mut()
                .poll(&mut Context::from_waker(&waker))
                .is_ready()
        );
        assert_eq!(count.count(), 0);
    }

    #[test]
    fn remove_releases_all_waiters_and_stale_keys_do_not_affect_replacements() {
        let conditions = Conditions::default();
        let cond = conditions.insert();
        // Distinct wakers retain distinct counters so wake-all and deduplication are distinguishable.
        let first = Arc::new(WakeCount::default());
        let second = Arc::new(WakeCount::default());
        let first_waker = Waker::from(Arc::clone(&first));
        let second_waker = Waker::from(Arc::clone(&second));
        let mut first_context = Context::from_waker(&first_waker);
        let mut second_context = Context::from_waker(&second_waker);
        let mut first_wait = pin!(conditions.until(cond, || false));
        let mut second_wait = pin!(conditions.until(cond, || false));
        assert!(
            first_wait
                .as_mut()
                .poll(&mut first_context)
                .is_pending()
        );
        assert!(
            second_wait
                .as_mut()
                .poll(&mut second_context)
                .is_pending()
        );
        conditions.remove(cond);
        assert_eq!(first.count(), 1);
        assert_eq!(second.count(), 1);
        let replacement = conditions.insert();
        assert_ne!(cond, replacement);
        assert!(
            first_wait
                .as_mut()
                .poll(&mut first_context)
                .is_ready()
        );
        assert!(
            second_wait
                .as_mut()
                .poll(&mut second_context)
                .is_ready()
        );

        let mut replacement_wait = pin!(conditions.until(replacement, || false));
        assert!(
            replacement_wait
                .as_mut()
                .poll(&mut first_context)
                .is_pending()
        );
        conditions.notify(cond);
        conditions.remove(cond);
        assert_eq!(first.count(), 1);
        conditions.notify(replacement);
        assert_eq!(first.count(), 2);
        conditions.remove(replacement);
        let mut unknown_wait = pin!(conditions.until(cond, || false));
        assert!(
            unknown_wait
                .as_mut()
                .poll(&mut first_context)
                .is_ready()
        );
    }

    #[test]
    fn predicate_can_notify_without_borrowing_the_waiter_table() {
        let conditions = Conditions::default();
        let cond = conditions.insert();
        // Waker owns the same counter the test reads after notification.
        let count = Arc::new(WakeCount::default());
        let waker = Waker::from(Arc::clone(&count));
        let mut wait = pin!(conditions.until(cond, || {
            conditions.notify(cond);
            false
        }));
        assert!(
            wait.as_mut()
                .poll(&mut Context::from_waker(&waker))
                .is_pending()
        );
        assert_eq!(count.count(), 0);
        conditions.notify(cond);
        assert_eq!(count.count(), 1);
    }
}
