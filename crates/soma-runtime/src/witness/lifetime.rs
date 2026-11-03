use super::ledger::LEDGER;

/// A resource whose real lifetime the census follows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Tracked {
    /// One owned descriptor, alive until it is really closed. Moving it does
    /// not change the count; duplicating it adds one.
    Descriptor,
    /// One reactor registration, alive until the registration itself drops.
    /// Descriptors and registrations are independent: an immediate descriptor never registers.
    Registration,
}

/// A witness that one `Tracked` resource exists.
///
/// Dropping the witness is the only way to stop counting, so a witness placed
/// inside the resource it describes makes the count follow the resource
/// through every move, clone of its owner and change of owner.
pub(crate) struct Lifetime {
    tracked: Tracked,
}

impl Lifetime {
    /// Begin counting one resource on this thread; drop must release it on the same role thread.
    pub(crate) fn begin(tracked: Tracked) -> Self {
        LEDGER.with(|ledger| ledger.hold(ledger.counter(tracked), 1));
        Self {
            tracked,
        }
    }
}

impl Drop for Lifetime {
    /// Release the resource count when its carrier is destroyed, recording mismatched accounting as a fault.
    fn drop(&mut self) {
        LEDGER.with(|ledger| ledger.release(ledger.counter(self.tracked), 1));
    }
}
