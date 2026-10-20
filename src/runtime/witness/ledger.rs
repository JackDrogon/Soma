use std::cell::Cell;

use super::Tracked;

/// What the ledger currently holds.
///
/// `imbalances` is nonzero only when a witness was released without a matching
/// hold, or a count overflowed. Either way the remaining numbers can no longer
/// be trusted, so the census turns it into a fault.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct LiveCounts {
    pub tasks: usize,
    pub join_debt: usize,
    pub roots: usize,
    pub leases: usize,
    pub descriptors: usize,
    pub registrations: usize,
    pub payload_bytes: usize,
    pub payload_storage: usize,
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
pub(crate) fn live_counts() -> super::LiveCounts {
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
