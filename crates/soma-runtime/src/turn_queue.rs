use std::collections::VecDeque;

/// FIFO work retained until a caller consumes its frozen entry count.
/// Enqueues during dispatch remain behind the entries counted at the start of that turn.
///
/// # Examples
///
/// Work pushed while a turn dispatches waits for the next turn:
///
/// ```
/// use soma_runtime::turn_queue::TurnQueue;
///
/// let mut queue = TurnQueue::default();
/// queue.push("a");
/// queue.push("b");
///
/// let mut remaining = queue.turn_cutoff(16);
/// let mut this_turn = Vec::new();
/// while let Some(entry) = queue.pop_before_cutoff(&mut remaining) {
///     this_turn.push(entry);
///     if entry == "a" {
///         queue.push("c");
///     }
/// }
/// assert_eq!(this_turn, ["a", "b"]);
/// assert!(queue.has_pending());
/// ```
pub struct TurnQueue<T> {
    entries: VecDeque<T>,
}

impl<T> Default for TurnQueue<T> {
    /// Creates an empty FIFO with no work eligible for dispatch.
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }
}

impl<T> TurnQueue<T> {
    /// Takes ownership at the FIFO tail; work appended during dispatch stays beyond its frozen cutoff.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::turn_queue::TurnQueue;
    ///
    /// let mut queue = TurnQueue::default();
    /// queue.push(1);
    /// queue.push(2);
    /// let mut remaining = queue.turn_cutoff(usize::MAX);
    /// assert_eq!(queue.pop_before_cutoff(&mut remaining), Some(1));
    /// assert_eq!(queue.pop_before_cutoff(&mut remaining), Some(2));
    /// ```
    pub fn push(&mut self, entry: T) {
        self.entries
            .push_back(entry);
    }

    /// Counts currently queued entries up to the turn budget before dispatch can enqueue more work.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::turn_queue::TurnQueue;
    ///
    /// let mut queue = TurnQueue::default();
    /// for entry in 0..5 {
    ///     queue.push(entry);
    /// }
    /// assert_eq!(queue.turn_cutoff(3), 3);
    /// assert_eq!(queue.turn_cutoff(10), 5);
    /// ```
    pub fn turn_cutoff(&self, budget: usize) -> usize {
        self.entries
            .len()
            .min(budget)
    }

    /// Takes the oldest eligible entry and spends one slot from the caller's frozen turn count.
    /// Returns `None` when that count is exhausted or the queue is empty.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::turn_queue::TurnQueue;
    ///
    /// let mut queue = TurnQueue::default();
    /// queue.push('x');
    /// queue.push('y');
    /// let mut remaining = 1;
    /// assert_eq!(queue.pop_before_cutoff(&mut remaining), Some('x'));
    /// assert_eq!(remaining, 0);
    /// // The budget is spent even though 'y' is still queued.
    /// assert_eq!(queue.pop_before_cutoff(&mut remaining), None);
    /// ```
    pub fn pop_before_cutoff(&mut self, remaining: &mut usize) -> Option<T> {
        if *remaining == 0 {
            return None;
        }
        let entry = self
            .entries
            .pop_front()?;
        *remaining -= 1;
        Some(entry)
    }

    /// Whether any work remains, independent of a previously frozen turn count.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::turn_queue::TurnQueue;
    ///
    /// let mut queue = TurnQueue::default();
    /// assert!(!queue.has_pending());
    /// queue.push(());
    /// assert!(queue.has_pending());
    /// ```
    pub fn has_pending(&self) -> bool {
        !self
            .entries
            .is_empty()
    }
}
