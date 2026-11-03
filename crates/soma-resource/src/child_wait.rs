use std::future::{Future, poll_fn};
use std::rc::Rc;
use std::task::{Poll, Waker};

use crate::io::Io;

/// What the table knows about one expected child: its raw wait status once reaped, and who waits for it.
#[derive(Default)]
pub(crate) struct ChildEntry {
    status: Option<i32>,
    waker: Option<Waker>,
}

impl ChildEntry {
    /// Records the reap and returns the waiter to wake once the table borrow has ended.
    pub(crate) fn complete(&mut self, status: i32) -> Option<Waker> {
        self.status = Some(status);
        self.waker
            .take()
    }
}

/// A child process the role expects to reap.
///
/// The role reaps every exited child in one place, its signal phase, with `waitpid(-1)` (a second reaper would race
/// it for exit statuses); [`Io::complete_wait`] hands each status to the child's `ChildWait`. Registering before the
/// first reap is what makes the order safe: a child that exits before anyone awaits it still has its status kept
/// here. Dropping the `ChildWait` forgets the child, so a later reap of that pid completes nothing.
///
/// # Examples
///
/// ```
/// use std::pin::pin;
/// use std::rc::Rc;
/// use std::task::{Context, Poll, Waker};
///
/// use soma_resource::io::Io;
///
/// let io = Rc::new(Io::default());
/// let child = io.expect_child(4321);
/// let mut wait = pin!(child.wait());
/// let mut context = Context::from_waker(Waker::noop());
/// assert!(
///     wait.as_mut()
///         .poll(&mut context)
///         .is_pending()
/// );
///
/// // The signal phase reaped the child: exit code 3.
/// assert!(io.complete_wait(4321, 3 << 8));
/// assert_eq!(
///     wait.as_mut()
///         .poll(&mut context),
///     Poll::Ready(3 << 8)
/// );
/// ```
pub struct ChildWait {
    io: Rc<Io>,
    pid: u32,
}

impl ChildWait {
    pub(crate) fn new(io: Rc<Io>, pid: u32) -> Self {
        Self {
            io,
            pid,
        }
    }

    /// The process ID this wait was registered for.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Completes with the child's raw `waitpid()` status once the signal phase has reaped it; ready at once if the
    /// reap came first. Only exits complete it: stopped children are not reaped.
    pub fn wait(&self) -> impl Future<Output = i32> + '_ {
        poll_fn(|context| {
            let mut children = self
                .io
                .children
                .borrow_mut();
            let entry = children
                .get_mut(&self.pid)
                .expect("a live ChildWait keeps its table entry");
            match entry.status {
                Some(status) => Poll::Ready(status),
                None => {
                    entry.waker = Some(
                        context
                            .waker()
                            .clone(),
                    );
                    Poll::Pending
                }
            }
        })
    }
}

impl Drop for ChildWait {
    fn drop(&mut self) {
        let forgotten = self
            .io
            .children
            .borrow_mut()
            .remove(&self.pid);
        // A stale waker may belong to a task being dropped right now; release it outside the borrow.
        drop(forgotten);
    }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Poll, Wake, Waker};

    use crate::io::Io;

    /// Counts wakes, so a test can tell a completion that woke its waiter from one that did not.
    #[derive(Default)]
    struct WakeCount(AtomicUsize);

    impl Wake for WakeCount {
        fn wake(self: Arc<Self>) {
            self.0
                .fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn a_reap_wakes_the_waiter_with_the_raw_status() {
        let io = Rc::new(Io::default());
        let child = io.expect_child(10);
        let wakes = Arc::new(WakeCount::default());
        let waker = Waker::from(Arc::clone(&wakes));
        let mut context = Context::from_waker(&waker);
        let mut wait = pin!(child.wait());
        assert!(
            wait.as_mut()
                .poll(&mut context)
                .is_pending()
        );

        assert!(io.complete_wait(10, 9));

        assert_eq!(
            wakes
                .0
                .load(Ordering::Relaxed),
            1
        );
        assert_eq!(
            wait.as_mut()
                .poll(&mut context),
            Poll::Ready(9)
        );
    }

    #[test]
    fn a_reap_before_the_first_poll_is_kept() {
        let io = Rc::new(Io::default());
        let child = io.expect_child(11);
        assert!(io.complete_wait(11, 0));
        let mut context = Context::from_waker(Waker::noop());
        assert_eq!(
            pin!(child.wait())
                .as_mut()
                .poll(&mut context),
            Poll::Ready(0)
        );
    }

    #[test]
    fn an_unexpected_or_forgotten_child_completes_nothing() {
        let io = Rc::new(Io::default());
        assert!(!io.complete_wait(12, 0), "nobody registered this child");
        let child = io.expect_child(12);
        assert_eq!(child.pid(), 12);
        drop(child);
        assert!(!io.complete_wait(12, 0), "a dropped wait forgets its child");
        assert!(
            io.children
                .borrow()
                .is_empty(),
            "the table keeps no entry for a forgotten child"
        );
    }
}
