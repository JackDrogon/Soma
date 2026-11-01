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
/// use soma_runtime::witness::ledger::{LiveCounts, live_counts};
/// use soma_runtime::witness::payload::Payload;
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
    /// Task lifetime witnesses still held on this role thread, excluding completed futures already dropped.
    pub tasks: usize,
    /// Witnessed task exits still owed observation, including debt whose tracking table was abandoned.
    pub join_debt: usize,
    /// Live root-allocation witnesses, including roots kept alive solely by borrowers after table removal.
    pub roots: usize,
    /// Borrower-held lease witnesses, independent of whether their resource entries remain reachable.
    pub leases: usize,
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
    tasks: Cell<usize>,
    join_debt: Cell<usize>,
    roots: Cell<usize>,
    leases: Cell<usize>,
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
            tasks: Cell::new(0),
            join_debt: Cell::new(0),
            roots: Cell::new(0),
            leases: Cell::new(0),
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
            Tracked::Task => &self.tasks,
            Tracked::Descriptor => &self.descriptors,
            Tracked::Registration => &self.registrations,
            Tracked::Root => &self.roots,
            Tracked::Lease => &self.leases,
        }
    }

    /// The count of spawned tasks whose join result is still owed.
    pub(super) const fn join_debt(&self) -> &Cell<usize> {
        &self.join_debt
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
/// use soma_runtime::witness::ledger::live_counts;
/// use soma_runtime::witness::payload::Payload;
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
        tasks: ledger
            .tasks
            .get(),
        join_debt: ledger
            .join_debt
            .get(),
        roots: ledger
            .roots
            .get(),
        leases: ledger
            .leases
            .get(),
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
