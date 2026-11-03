use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::task::{Context, Poll, Waker};

/// A guard's destructor submits release facts here without re-entering role state.
/// The role applies them at a turn boundary; senders do not keep the role alive.
pub struct ReleaseQueue<T> {
    // The queue owns the shared mailbox; guards hold only weak senders to it.
    shared: Rc<Shared<T>>,
}

/// Mailbox storage outlives individual send calls but not its owning queue.
struct Shared<T> {
    queue: RefCell<VecDeque<T>>,
    waker: RefCell<Option<Waker>>,
}

impl<T> Default for ReleaseQueue<T> {
    fn default() -> Self {
        Self {
            shared: Rc::new(Shared {
                queue: RefCell::default(),
                waker: RefCell::default(),
            }),
        }
    }
}

impl<T> ReleaseQueue<T> {
    /// Gives a guard a non-owning release destination.
    pub fn sender(&self) -> ReleaseSender<T> {
        ReleaseSender {
            shared: Rc::downgrade(&self.shared),
        }
    }

    /// Takes the oldest release without holding a borrow while the role applies it.
    pub fn pop(&self) -> Option<T> {
        self.shared
            .queue
            .borrow_mut()
            .pop_front()
    }

    /// Reports pending releases or registers the role's next wakeup.
    pub fn poll_ready(&self, context: &mut Context<'_>) -> Poll<()> {
        if !self
            .shared
            .queue
            .borrow()
            .is_empty()
        {
            return Poll::Ready(());
        }
        *self
            .shared
            .waker
            .borrow_mut() = Some(
            context
                .waker()
                .clone(),
        );
        Poll::Pending
    }
}

/// A non-owning destination for releases submitted by guards during `Drop`.
pub struct ReleaseSender<T> {
    shared: Weak<Shared<T>>,
}

impl<T> Clone for ReleaseSender<T> {
    fn clone(&self) -> Self {
        Self {
            shared: Weak::clone(&self.shared),
        }
    }
}

impl<T> ReleaseSender<T> {
    /// Commits a release and wakes outside the mailbox borrow.
    /// Returns false and drops the release if the role's queue is already gone.
    pub fn send(&self, release: T) -> bool {
        let Some(shared) = self
            .shared
            .upgrade()
        else {
            return false;
        };
        shared
            .queue
            .borrow_mut()
            .push_back(release);
        let waker = shared
            .waker
            .borrow_mut()
            .take();
        if let Some(waker) = waker {
            waker.wake();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::test_fixtures::WakeCount;

    #[test]
    fn send_wakes_registered_role_and_pop_is_fifo() {
        let queue = ReleaseQueue::default();
        let count = Arc::new(WakeCount::default());
        let waker = Waker::from(Arc::clone(&count));
        let mut context = Context::from_waker(&waker);
        assert!(
            queue
                .poll_ready(&mut context)
                .is_pending()
        );
        let sender = queue.sender();
        assert!(sender.send(10));
        assert_eq!(count.count(), 1);
        assert!(sender.send(20));
        assert!(
            queue
                .poll_ready(&mut context)
                .is_ready()
        );
        assert_eq!(queue.pop(), Some(10));
        assert_eq!(queue.pop(), Some(20));
        assert_eq!(queue.pop(), None);
        assert!(
            queue
                .poll_ready(&mut context)
                .is_pending()
        );
        assert!(sender.send(30));
        assert_eq!(count.count(), 2);
    }

    #[test]
    fn sender_outliving_queue_rejects_and_drops_release() {
        struct Release;
        let queue = ReleaseQueue::<Release>::default();
        let sender = queue
            .sender()
            .clone();
        drop(queue);
        assert!(!sender.send(Release));
    }
}
