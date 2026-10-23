#[cfg(soma_internal_resource_probe)]
use super::ledger::LEDGER;

/// A witness for a tracked task whose exit nobody has observed yet.
///
/// This is the one witness a destructor does not release. Throwing away the
/// table that tracks a task is not the same as joining it, and a role that
/// abandoned its tasks owes exactly the debt this has to keep showing. Only
/// [`JoinDebt::settle`], reached where a real exit is observed, clears it.
pub(crate) struct JoinDebt(());

impl JoinDebt {
    /// Count a spawned task whose join result the driver still owes observation.
    #[cfg(soma_internal_resource_probe)]
    pub(crate) fn incur() -> Self {
        LEDGER.with(|ledger| ledger.hold(ledger.join_debt(), 1));
        Self(())
    }

    /// Marks a newly tracked join obligation without diagnostic counters in ordinary builds.
    #[cfg(not(soma_internal_resource_probe))]
    pub(crate) fn incur() -> Self {
        Self(())
    }

    /// Consume the obligation only after an actual successful or failed join is observed.
    /// Dropping the debt without this call deliberately leaves it counted.
    #[cfg(soma_internal_resource_probe)]
    pub(crate) fn settle(self) {
        LEDGER.with(|ledger| ledger.release(ledger.join_debt(), 1));
    }

    /// Consumes the marker at real join observation; ordinary builds maintain no diagnostic debt.
    #[cfg(not(soma_internal_resource_probe))]
    pub(crate) fn settle(self) {}
}

#[cfg(not(soma_internal_resource_probe))]
const _: () = assert!(size_of::<JoinDebt>() == 0);
