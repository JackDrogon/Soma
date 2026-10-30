use std::cell::{Cell, RefCell};
use std::task::{Context, Waker};

/// Shared role-local shutdown fence and wake registration for synchronous pending work.
/// Queue owners borrow this same segment; none keeps its own shutdown snapshot or waker.
///
/// # Examples
///
/// ```
/// use soma_runtime::pending_work::PendingWork;
///
/// let pending = PendingWork::default();
/// let queue_fence = &pending;
/// assert!(!queue_fence.is_shutting_down());
/// pending.begin_shutdown();
/// assert!(queue_fence.is_shutting_down());
/// ```
#[derive(Default)]
pub struct PendingWork {
    shutting_down: Cell<bool>,
    waker: RefCell<Option<Waker>>,
}

impl PendingWork {
    /// Rejects future starts before waking the role to drain existing owners.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::pending_work::PendingWork;
    /// use std::sync::{
    ///     Arc,
    ///     atomic::{AtomicUsize, Ordering},
    /// };
    /// use std::task::{Context, Wake, Waker};
    ///
    /// # #[derive(Default)]
    /// # struct WakeCount(AtomicUsize);
    /// # impl Wake for WakeCount {
    /// #     fn wake(self: Arc<Self>) { self.0.fetch_add(1, Ordering::Relaxed); }
    /// # }
    /// # let count = Arc::new(WakeCount::default());
    /// # let waker = Waker::from(Arc::clone(&count));
    /// let pending = PendingWork::default();
    /// pending.register(&Context::from_waker(&waker));
    /// pending.begin_shutdown();
    /// assert!(pending.is_shutting_down());
    /// assert_eq!(
    ///     count
    ///         .0
    ///         .load(Ordering::Relaxed),
    ///     1
    /// );
    /// ```
    pub fn begin_shutdown(&self) {
        self.shutting_down
            .set(true);
        self.wake();
    }

    /// Reads the live admission fence, including shutdown begun after a caller borrowed this segment.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::pending_work::PendingWork;
    ///
    /// let pending = PendingWork::default();
    /// let borrowed = &pending;
    /// assert!(!borrowed.is_shutting_down());
    /// pending.begin_shutdown();
    /// assert!(borrowed.is_shutting_down());
    /// ```
    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down
            .get()
    }

    /// Registers the waiter only after its caller has checked the concrete pending queues.
    ///
    /// # Examples
    ///
    /// A new waiter replaces the previous one:
    ///
    /// ```
    /// use soma_runtime::pending_work::PendingWork;
    /// use std::sync::{
    ///     Arc,
    ///     atomic::{AtomicUsize, Ordering},
    /// };
    /// use std::task::{Context, Wake, Waker};
    ///
    /// # #[derive(Default)]
    /// # struct WakeCount(AtomicUsize);
    /// # impl Wake for WakeCount {
    /// #     fn wake(self: Arc<Self>) { self.0.fetch_add(1, Ordering::Relaxed); }
    /// # }
    /// # let old = Arc::new(WakeCount::default());
    /// # let current = Arc::new(WakeCount::default());
    /// # let old_waker = Waker::from(Arc::clone(&old));
    /// # let current_waker = Waker::from(Arc::clone(&current));
    /// let pending = PendingWork::default();
    /// pending.register(&Context::from_waker(&old_waker));
    /// pending.register(&Context::from_waker(&current_waker));
    /// pending.wake();
    /// assert_eq!(
    ///     old.0
    ///         .load(Ordering::Relaxed),
    ///     0
    /// );
    /// assert_eq!(
    ///     current
    ///         .0
    ///         .load(Ordering::Relaxed),
    ///     1
    /// );
    /// ```
    pub fn register(&self, context: &Context<'_>) {
        let mut waker = self
            .waker
            .borrow_mut();
        if !waker
            .as_ref()
            .is_some_and(|registered| registered.will_wake(context.waker()))
        {
            *waker = Some(
                context
                    .waker()
                    .clone(),
            );
        }
    }

    /// Consumes the registered waker after a queue commit, coalescing subsequent synchronous work.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::pending_work::PendingWork;
    /// use std::sync::{
    ///     Arc,
    ///     atomic::{AtomicUsize, Ordering},
    /// };
    /// use std::task::{Context, Wake, Waker};
    ///
    /// # #[derive(Default)]
    /// # struct WakeCount(AtomicUsize);
    /// # impl Wake for WakeCount {
    /// #     fn wake(self: Arc<Self>) { self.0.fetch_add(1, Ordering::Relaxed); }
    /// # }
    /// # let count = Arc::new(WakeCount::default());
    /// # let waker = Waker::from(Arc::clone(&count));
    /// let pending = PendingWork::default();
    /// let context = Context::from_waker(&waker);
    /// pending.register(&context);
    /// pending.wake();
    /// pending.wake();
    /// assert_eq!(
    ///     count
    ///         .0
    ///         .load(Ordering::Relaxed),
    ///     1
    /// );
    /// pending.register(&context);
    /// pending.wake();
    /// assert_eq!(
    ///     count
    ///         .0
    ///         .load(Ordering::Relaxed),
    ///     2
    /// );
    /// ```
    pub fn wake(&self) {
        let waker = self
            .waker
            .borrow_mut()
            .take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}
