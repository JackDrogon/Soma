use std::cell::RefCell;

use crate::pending_work::PendingWork;
use crate::turn_queue::TurnQueue;

/// Role-local reclamation requests consumed only at safe turn boundaries.
/// Port of the deferred `event_once()` frees; queue commits precede the role wakeup.
///
/// # Examples
///
/// ```
/// use soma_runtime::deferred_frees::DeferredFrees;
/// use soma_runtime::pending_work::PendingWork;
///
/// let pending = PendingWork::default();
/// let frees = DeferredFrees::default();
/// frees.push("first", &pending);
/// let mut remaining = frees.turn_cutoff(8);
/// frees.push("next turn", &pending);
/// assert_eq!(frees.pop(&mut remaining), Some("first"));
/// assert_eq!(frees.pop(&mut remaining), None);
/// let mut remaining = frees.turn_cutoff(8);
/// assert_eq!(frees.pop(&mut remaining), Some("next turn"));
/// ```
pub struct DeferredFrees<T> {
    queue: RefCell<TurnQueue<T>>,
}

impl<T> Default for DeferredFrees<T> {
    fn default() -> Self {
        Self {
            queue: RefCell::new(TurnQueue::default()),
        }
    }
}

impl<T> DeferredFrees<T> {
    /// Queues one reclamation request before waking the role to reach its next safe point.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::deferred_frees::DeferredFrees;
    /// use soma_runtime::pending_work::PendingWork;
    ///
    /// let pending = PendingWork::default();
    /// let frees = DeferredFrees::default();
    /// assert_eq!(frees.turn_cutoff(8), 0);
    /// frees.push(10, &pending);
    /// frees.push(20, &pending);
    /// let mut remaining = frees.turn_cutoff(8);
    /// assert_eq!(remaining, 2);
    /// assert_eq!(frees.pop(&mut remaining), Some(10));
    /// assert_eq!(frees.pop(&mut remaining), Some(20));
    /// ```
    pub fn push(&self, deferred: T, pending: &PendingWork) {
        // Step 1: release the queue borrow before a wake can observe the committed entry.
        self.queue
            .borrow_mut()
            .push(deferred);
        // Step 2: share the role's existing pending-work registration.
        pending.wake();
    }

    /// Freezes the eligible FIFO entries, capped by the caller's turn budget.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::deferred_frees::DeferredFrees;
    /// use soma_runtime::pending_work::PendingWork;
    ///
    /// # let pending = PendingWork::default();
    /// let frees = DeferredFrees::default();
    /// for value in 0..3 {
    ///     frees.push(value, &pending);
    /// }
    /// assert_eq!(frees.turn_cutoff(0), 0);
    /// assert_eq!(frees.turn_cutoff(2), 2);
    /// assert_eq!(frees.turn_cutoff(8), 3);
    /// ```
    pub fn turn_cutoff(&self, budget: usize) -> usize {
        self.queue
            .borrow()
            .turn_cutoff(budget)
    }

    /// Takes one eligible FIFO entry and spends one slot of the frozen turn count.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::deferred_frees::DeferredFrees;
    /// use soma_runtime::pending_work::PendingWork;
    ///
    /// # let pending = PendingWork::default();
    /// # let frees = DeferredFrees::default();
    /// frees.push('a', &pending);
    /// frees.push('b', &pending);
    /// let mut remaining = frees.turn_cutoff(1);
    /// assert_eq!(frees.pop(&mut remaining), Some('a'));
    /// assert_eq!(remaining, 0);
    /// assert_eq!(frees.pop(&mut remaining), None);
    /// let mut remaining = frees.turn_cutoff(1);
    /// assert_eq!(frees.pop(&mut remaining), Some('b'));
    /// ```
    pub fn pop(&self, remaining: &mut usize) -> Option<T> {
        self.queue
            .borrow_mut()
            .pop_before_cutoff(remaining)
    }
}
