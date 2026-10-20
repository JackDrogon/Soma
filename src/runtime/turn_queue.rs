use std::collections::VecDeque;

/// FIFO work retained until a caller consumes its frozen entry count.
/// Enqueues during dispatch remain behind the entries counted at the start of that turn.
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
    pub fn push(&mut self, entry: T) {
        self.entries
            .push_back(entry);
    }

    /// Counts currently queued entries up to the turn budget before dispatch can enqueue more work.
    pub fn turn_cutoff(&self, budget: usize) -> usize {
        self.entries
            .len()
            .min(budget)
    }

    /// Takes the oldest eligible entry and spends one slot from the caller's frozen turn count.
    /// Returns `None` when that count is exhausted or the queue is empty.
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
    pub fn has_pending(&self) -> bool {
        !self
            .entries
            .is_empty()
    }
}
