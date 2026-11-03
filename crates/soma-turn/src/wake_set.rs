use std::mem;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};

/// Wakers that record their key and wake the role driver; the driver takes the keys and polls their owners itself.
/// Clones share the same set. Keys are retained once, in first-wake order, until taken.
/// A waker may outlive every set handle; its later wakeups simply have no reader.
///
/// # Examples
///
/// ```
/// use std::task::{Context, Poll, Waker};
///
/// use soma_turn::wake_set::WakeSet;
///
/// let set = WakeSet::default();
/// let mut context = Context::from_waker(Waker::noop());
/// assert_eq!(set.poll_woken(&mut context), Poll::Pending);
///
/// let waker = set.waker(7);
/// waker.wake_by_ref();
/// waker.wake();
/// assert_eq!(set.poll_woken(&mut context), Poll::Ready(()));
/// assert_eq!(set.take_woken(), [7]);
/// assert!(!set.has_woken());
/// ```
#[derive(Clone)]
pub struct WakeSet<K> {
    // Set handles and key wakers share only wake facts, never the owners that the driver polls.
    shared: Arc<Shared<K>>,
}

/// Separates wake facts from the driver registration so callbacks can run outside both locks.
struct Shared<K> {
    woken: Mutex<Vec<K>>,
    waker: Mutex<Option<Waker>>,
}

impl<K> Default for WakeSet<K> {
    fn default() -> Self {
        Self {
            shared: Arc::new(Shared {
                woken: Mutex::new(Vec::new()),
                waker: Mutex::new(None),
            }),
        }
    }
}

impl<K: Copy + Eq + Send + 'static> WakeSet<K> {
    /// Creates a waker that records `key` without polling its owner.
    #[must_use]
    pub fn waker(&self, key: K) -> Waker {
        Waker::from(Arc::new(KeyWake {
            shared: Arc::clone(&self.shared),
            key: Mutex::new(key),
        }))
    }

    /// Drains the recorded keys in first-wake order, returning each key once.
    #[must_use]
    pub fn take_woken(&self) -> Vec<K> {
        let mut woken = self
            .shared
            .woken
            .lock()
            .expect("wake set keys poisoned");
        mem::take(&mut *woken)
    }

    /// Reports whether any keys have been recorded since the last drain.
    #[must_use]
    pub fn has_woken(&self) -> bool {
        !self
            .shared
            .woken
            .lock()
            .expect("wake set keys poisoned")
            .is_empty()
    }

    /// Reports recorded keys without draining them, or registers the latest driver waker.
    /// Rechecks after registration so concurrent wakeups cannot leave the driver asleep.
    pub fn poll_woken(&self, context: &mut Context<'_>) -> Poll<()> {
        // Step 1: recorded work already requires a turn, without another notification.
        if self.has_woken() {
            return Poll::Ready(());
        }

        // Step 2: release the registration lock before checking the key inbox again.
        {
            let mut waker = self
                .shared
                .waker
                .lock()
                .expect("wake set driver waker poisoned");
            let is_registered = waker
                .as_ref()
                .is_some_and(|waker| waker.will_wake(context.waker()));

            if !is_registered {
                *waker = Some(
                    context
                        .waker()
                        .clone(),
                );
            }
        }

        // Step 3: a wake between the first check and registration must not be lost.
        if self.has_woken() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

/// Retains a wake destination without borrowing the driver or the key's owner.
struct KeyWake<K> {
    // Each waker keeps the inbox alive even after the driver's last set handle is gone.
    shared: Arc<Shared<K>>,
    // Waker is Sync, but its key only needs Send; no key reference escapes this lock.
    key: Mutex<K>,
}

impl<K: Copy + Eq + Send + 'static> Wake for KeyWake<K> {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let key = *self
            .key
            .lock()
            .expect("wake set key poisoned");

        // Step 1: release the inbox lock before a driver callback can take the keys.
        {
            let mut woken = self
                .shared
                .woken
                .lock()
                .expect("wake set keys poisoned");

            if !woken.contains(&key) {
                woken.push(key);
            }
        }

        // Step 2: take the registration so repeated wakes notify the driver only once per poll.
        let waker = self
            .shared
            .waker
            .lock()
            .expect("wake set driver waker poisoned")
            .take();

        // Step 3: callbacks may reenter the set, so every lock must be released first.
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::marker::PhantomData;

    use super::*;
    use crate::test_fixtures::WakeCount;

    /// A driver that reenters its wake source instead of deferring the drain.
    struct DrainOnWake {
        set: WakeSet<u8>,
        observed: Mutex<Vec<u8>>,
    }

    impl Wake for DrainOnWake {
        fn wake(self: Arc<Self>) {
            let keys = self
                .set
                .take_woken();

            self.observed
                .lock()
                .expect("observed keys poisoned")
                .extend(keys);
        }
    }

    #[test]
    fn wake_records_key_and_notifies_registered_driver_once() {
        let set = WakeSet::default();
        // The waker owns the same counter that the test reads after notification.
        let count = Arc::new(WakeCount::default());
        let driver = Waker::from(Arc::clone(&count));
        let mut context = Context::from_waker(&driver);
        assert_eq!(set.poll_woken(&mut context), Poll::Pending);

        let waker = set.waker(7);
        waker.wake_by_ref();
        waker.wake_by_ref();

        assert_eq!(count.count(), 1);
        assert_eq!(set.take_woken(), [7]);
    }

    #[test]
    fn take_woken_deduplicates_in_first_wake_order_and_resets_membership() {
        let set = WakeSet::default();
        let first = set.waker(3);
        let second = set.waker(1);
        let third = set.waker(2);
        assert!(!set.has_woken());

        first.wake_by_ref();
        second.wake_by_ref();
        first.wake_by_ref();
        third.wake_by_ref();
        second.wake_by_ref();

        assert!(set.has_woken());
        assert_eq!(set.take_woken(), [3, 1, 2]);
        assert!(!set.has_woken());
        assert!(
            set.take_woken()
                .is_empty()
        );

        second.wake();
        first.wake();

        assert!(set.has_woken());
        assert_eq!(set.take_woken(), [1, 3]);
        assert!(!set.has_woken());
    }

    #[test]
    fn poll_woken_registers_latest_driver_and_does_not_drain_ready_keys() {
        let set = WakeSet::default();
        // Distinct wakers retain distinct counters so replacement is observable.
        let old = Arc::new(WakeCount::default());
        let current = Arc::new(WakeCount::default());
        let old_driver = Waker::from(Arc::clone(&old));
        let driver = Waker::from(Arc::clone(&current));
        let mut context = Context::from_waker(&driver);
        assert_eq!(set.poll_woken(&mut Context::from_waker(&old_driver)), Poll::Pending);
        assert_eq!(set.poll_woken(&mut context), Poll::Pending);
        assert_eq!(set.poll_woken(&mut context), Poll::Pending);

        let waker = set.waker(7);
        waker.wake_by_ref();

        assert_eq!(old.count(), 0);
        assert_eq!(current.count(), 1);
        assert_eq!(set.poll_woken(&mut context), Poll::Ready(()));
        assert_eq!(set.poll_woken(&mut context), Poll::Ready(()));
        assert_eq!(set.take_woken(), [7]);
        assert_eq!(set.poll_woken(&mut context), Poll::Pending);

        waker.wake();

        assert_eq!(old.count(), 0);
        assert_eq!(current.count(), 2);
        assert_eq!(set.poll_woken(&mut context), Poll::Ready(()));
    }

    #[test]
    fn borrowed_consumed_and_cloned_wakers_record_the_same_key_in_shared_handles() {
        let set = WakeSet::default();
        let cloned_set = set.clone();
        let waker = set.waker(7);
        let cloned_waker = waker.clone();

        waker.wake_by_ref();
        cloned_waker.wake();
        waker.wake();
        cloned_set
            .waker(7)
            .wake();

        assert!(set.has_woken());
        assert!(cloned_set.has_woken());
        assert_eq!(cloned_set.take_woken(), [7]);
        assert!(!set.has_woken());
    }

    #[test]
    fn driver_wake_can_take_keys_without_deadlocking() {
        let set = WakeSet::default();
        // The waker and test share observations; the callback holds a handle to the same inbox.
        let drain = Arc::new(DrainOnWake {
            set: set.clone(),
            observed: Mutex::new(Vec::new()),
        });
        let driver = Waker::from(Arc::clone(&drain));
        let mut context = Context::from_waker(&driver);
        assert_eq!(set.poll_woken(&mut context), Poll::Pending);

        set.waker(11)
            .wake();

        assert_eq!(
            *drain
                .observed
                .lock()
                .expect("observed keys poisoned"),
            [11]
        );
        assert!(!set.has_woken());
        assert_eq!(set.poll_woken(&mut context), Poll::Pending);

        set.waker(12)
            .wake_by_ref();

        assert_eq!(
            *drain
                .observed
                .lock()
                .expect("observed keys poisoned"),
            [11, 12]
        );
        assert!(!set.has_woken());
    }

    #[test]
    fn key_waker_can_outlive_every_set_handle() {
        let set = WakeSet::default();
        let cloned_set = set.clone();
        let waker = set.waker(7);

        drop(set);
        drop(cloned_set);

        waker.wake_by_ref();
        waker.wake();
    }

    #[test]
    fn keys_need_send_but_not_sync_or_default() {
        /// Copyable but not Sync, without a Default implementation.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        struct Key(u8, PhantomData<Cell<()>>);

        let set = WakeSet::default();
        let _: &dyn Send = &set;
        let _: &dyn Sync = &set;
        let key = Key(7, PhantomData);

        set.waker(key)
            .wake();

        assert_eq!(set.take_woken(), [key]);
    }
}
