use std::cell::{Cell, RefCell};

use soma_kernel::model_key::FormatJobKey;
use soma_runtime::pending_work::PendingWork;
use soma_runtime::turn_queue::TurnQueue;

use crate::format_start_request::{FormatStartRequest, StartRequestId};

/// Rejection of a format start before anything is queued or its serial is consumed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PendingEnqueueError {
    IdentifierExhausted,
    ShuttingDown,
}

/// Format starts awaiting driver admission, in enqueue order.
type FormatStartQueue = TurnQueue<FormatStartRequest>;

/// Role-owned start FIFO and serial issuer, admitting against the role's shared fence.
pub struct FormatStartState {
    requests: RefCell<FormatStartQueue>,
    next_request: Cell<Option<StartRequestId>>,
}

impl FormatStartState {
    /// Starts an empty role-local FIFO whose first admitted request has serial one.
    pub fn new() -> Self {
        Self {
            requests: RefCell::new(FormatStartQueue::default()),
            next_request: Cell::new(StartRequestId::new(1)),
        }
    }

    /// Freezes currently queued starts up to the driver's turn budget.
    pub fn turn_cutoff(&self, budget: usize) -> usize {
        self.requests
            .borrow()
            .turn_cutoff(budget)
    }

    /// Transfers one eligible FIFO request without retaining the borrow during dispatch.
    pub fn pop_before_cutoff(&self, remaining: &mut usize) -> Option<FormatStartRequest> {
        self.requests
            .borrow_mut()
            .pop_before_cutoff(remaining)
    }

    /// Whether any start awaits a future driver turn, including requests beyond this turn's cutoff.
    pub fn has_pending(&self) -> bool {
        self.requests
            .borrow()
            .has_pending()
    }

    /// Rejects shutdown before consuming a serial; only a committed enqueue wakes pending work.
    pub(crate) fn try_enqueue(
        &self,
        job: FormatJobKey,
        pending: &PendingWork,
    ) -> Result<StartRequestId, PendingEnqueueError> {
        if pending.is_shutting_down() {
            return Err(PendingEnqueueError::ShuttingDown);
        }
        let id = self
            .next_request
            .get()
            .ok_or(PendingEnqueueError::IdentifierExhausted)?;
        self.requests
            .borrow_mut()
            .push(FormatStartRequest {
                id,
                job,
            });
        self.next_request
            .set(
                id.get()
                    .checked_add(1)
                    .and_then(StartRequestId::new),
            );
        pending.wake();
        Ok(id)
    }
}

impl Default for FormatStartState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::mem::needs_drop;

    use soma_slots::slot_map::SlotMap;

    use super::*;

    fn job(slot: u32) -> FormatJobKey {
        let mut jobs = SlotMap::<FormatJobKey, ()>::new();
        (0..slot)
            .map(|_| jobs.insert(()))
            .last()
            .unwrap()
    }

    #[test]
    fn issuer_and_requests_have_no_observable_drop() {
        assert!(!needs_drop::<Cell<Option<StartRequestId>>>());
        assert!(!needs_drop::<FormatStartRequest>());
    }

    #[test]
    fn starts_are_fifo_bounded_and_defer_reentrant_entries() {
        let state = FormatStartState::new();
        let pending = PendingWork::default();
        let first = state
            .try_enqueue(job(1), &pending)
            .unwrap();
        let second = state
            .try_enqueue(job(2), &pending)
            .unwrap();
        let mut cutoff = state.turn_cutoff(1);
        assert_eq!(
            state.pop_before_cutoff(&mut cutoff),
            Some(FormatStartRequest {
                id: first,
                job: job(1)
            })
        );
        let third = state
            .try_enqueue(job(3), &pending)
            .unwrap();
        assert_eq!(state.pop_before_cutoff(&mut cutoff), None);
        assert!(state.has_pending());

        let mut next = state.turn_cutoff(64);
        assert_eq!(
            state.pop_before_cutoff(&mut next),
            Some(FormatStartRequest {
                id: second,
                job: job(2)
            })
        );
        assert_eq!(
            state.pop_before_cutoff(&mut next),
            Some(FormatStartRequest {
                id: third,
                job: job(3)
            })
        );
        assert_eq!(state.pop_before_cutoff(&mut next), None);
        assert!(!state.has_pending());
    }

    #[test]
    fn last_serial_is_queued_once_then_exhaustion_leaves_the_queue_unchanged() {
        let last = StartRequestId::new(u64::MAX).unwrap();
        let pending = PendingWork::default();
        let state = FormatStartState {
            requests: RefCell::new(FormatStartQueue::default()),
            next_request: Cell::new(Some(last)),
        };

        assert_eq!(state.try_enqueue(job(1), &pending), Ok(last));
        assert_eq!(state.try_enqueue(job(2), &pending), Err(PendingEnqueueError::IdentifierExhausted));
        assert_eq!(
            state
                .next_request
                .get(),
            None
        );
        assert_eq!(state.turn_cutoff(64), 1);
        let mut cutoff = state.turn_cutoff(64);
        assert_eq!(
            state.pop_before_cutoff(&mut cutoff),
            Some(FormatStartRequest {
                id: last,
                job: job(1)
            })
        );
        assert_eq!(state.pop_before_cutoff(&mut cutoff), None);
        assert_eq!(state.try_enqueue(job(2), &pending), Err(PendingEnqueueError::IdentifierExhausted));
        assert!(!state.has_pending());
    }

    #[test]
    fn shutdown_rejection_keeps_the_next_serial_and_existing_fifo() {
        let state = FormatStartState::new();
        let pending = PendingWork::default();
        let first = state
            .try_enqueue(job(1), &pending)
            .unwrap();
        let next = state
            .next_request
            .get();
        pending.begin_shutdown();

        assert_eq!(state.try_enqueue(job(2), &pending), Err(PendingEnqueueError::ShuttingDown));
        assert_eq!(
            state
                .next_request
                .get(),
            next
        );
        let mut cutoff = state.turn_cutoff(64);
        assert_eq!(cutoff, 1);
        assert_eq!(
            state.pop_before_cutoff(&mut cutoff),
            Some(FormatStartRequest {
                id: first,
                job: job(1)
            })
        );
        assert_eq!(state.pop_before_cutoff(&mut cutoff), None);
        assert!(!state.has_pending());
    }
}
