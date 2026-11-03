use std::cell::Cell;

use super::lifetime::Tracked;

/// What the ledger currently holds.
///
/// `imbalances` is nonzero only when a witness was released without a matching
/// hold, or a count overflowed. Either way the remaining numbers can no longer
/// be trusted, so the census turns it into a fault.
///
/// # Examples
///
/// ```
/// use soma_resource_probe::witness::ledger::{LiveCounts, live_counts};
/// use soma_resource_probe::witness::payload::Payload;
///
/// let before: LiveCounts = live_counts();
/// let witness = Payload::hold(5, 8);
/// let held = live_counts();
/// assert_eq!(held.payload_bytes, before.payload_bytes + 5);
/// assert_eq!(held.payload_storage, before.payload_storage + 8);
/// assert_eq!(held.imbalances, 0);
/// drop(witness);
/// assert_eq!(live_counts(), before);
/// ```
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LiveCounts {
    /// Descriptor ownership witnesses still held by carriers, counted once per witnessed descriptor.
    pub descriptors: usize,
    /// Live reactor-registration witnesses, separate from descriptor ownership and task lifetime.
    pub registrations: usize,
    /// Bytes covered by this thread's payload witnesses, excluding buffers reported directly by owners.
    pub payload_bytes: usize,
    /// Backing capacity covered by payload witnesses, including storage whose bytes another owner reports.
    pub payload_storage: usize,
    /// Latched witness-accounting overflows or unmatched releases, which make these counts untrustworthy.
    pub imbalances: usize,
}

thread_local! {
    pub(super) static LEDGER: Ledger = const { Ledger::empty() };
}

/// Current role-thread lifetime counters and payload totals, independent of table reachability.
/// Counter overflow or unmatched release latches an imbalance for the resource gate.
pub(super) struct Ledger {
    descriptors: Cell<usize>,
    registrations: Cell<usize>,
    payload_bytes: Cell<usize>,
    payload_storage: Cell<usize>,
    imbalances: Cell<usize>,
}

impl Ledger {
    /// A ledger with every count at zero, for the thread-local initializer.
    const fn empty() -> Self {
        Self {
            descriptors: Cell::new(0),
            registrations: Cell::new(0),
            payload_bytes: Cell::new(0),
            payload_storage: Cell::new(0),
            imbalances: Cell::new(0),
        }
    }

    /// Select the single diagnostic count corresponding to a lifetime witness category.
    pub(super) const fn counter(&self, tracked: Tracked) -> &Cell<usize> {
        match tracked {
            Tracked::Descriptor => &self.descriptors,
            Tracked::Registration => &self.registrations,
        }
    }

    /// The count of payload bytes still waiting at some owner.
    pub(super) const fn payload_bytes(&self) -> &Cell<usize> {
        &self.payload_bytes
    }

    /// The storage capacity backing that payload.
    pub(super) const fn payload_storage(&self) -> &Cell<usize> {
        &self.payload_storage
    }

    /// Add a witness contribution, recording overflow without wrapping the counter.
    pub(super) fn hold(&self, counter: &Cell<usize>, amount: usize) {
        match counter
            .get()
            .checked_add(amount)
        {
            Some(held) => counter.set(held),
            None => self.record_imbalance(),
        }
    }

    /// Undo a contribution; unmatched release resets the counter to zero and records an imbalance.
    pub(super) fn release(&self, counter: &Cell<usize>, amount: usize) {
        match counter
            .get()
            .checked_sub(amount)
        {
            Some(remaining) => counter.set(remaining),
            None => {
                counter.set(0);
                self.record_imbalance();
            }
        }
    }

    /// Replace a carrier's previous contribution while preserving mismatch/overflow diagnostics.
    pub(super) fn restate(&self, counter: &Cell<usize>, from: usize, to: usize) {
        self.release(counter, from);
        self.hold(counter, to);
    }

    /// Latch an accounting violation, saturating only the diagnostic fault count.
    fn record_imbalance(&self) {
        self.imbalances
            .set(
                self.imbalances
                    .get()
                    .saturating_add(1),
            );
    }
}

/// Read this role thread's lifetime and payload counts without retaining any tracked resource.
///
/// # Examples
///
/// The counts are per thread: a witness held on another thread never shows here.
///
/// ```
/// use soma_resource_probe::witness::ledger::live_counts;
/// use soma_resource_probe::witness::payload::Payload;
///
/// let before = live_counts();
/// let witness = Payload::hold(4, 4);
/// std::thread::spawn(|| {
///     assert_eq!(live_counts().payload_bytes, 0);
/// })
/// .join()
/// .unwrap();
/// assert_eq!(live_counts().payload_bytes, before.payload_bytes + 4);
/// drop(witness);
/// assert_eq!(live_counts(), before);
/// ```
pub fn live_counts() -> LiveCounts {
    LEDGER.with(|ledger| LiveCounts {
        descriptors: ledger
            .descriptors
            .get(),
        registrations: ledger
            .registrations
            .get(),
        payload_bytes: ledger
            .payload_bytes
            .get(),
        payload_storage: ledger
            .payload_storage
            .get(),
        imbalances: ledger
            .imbalances
            .get(),
    })
}
