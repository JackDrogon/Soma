#[cfg(soma_internal_resource_probe)]
use std::sync::Arc;

use super::ledger::Handle;

/// An empty slot a producer is holding open.
#[cfg(soma_internal_resource_probe)]
pub(super) struct Reservation {
    ledger: Handle,
}

/// Zero-sized permit witness; Tokio alone owns the ordinary build's slot reservation.
#[cfg(not(soma_internal_resource_probe))]
pub(super) struct Reservation;

impl Reservation {
    /// Count an already acquired empty permit until it is consumed or dropped.
    #[cfg(soma_internal_resource_probe)]
    pub(super) fn hold(ledger: &Handle) -> Self {
        ledger.hold_reservation();
        Self {
            ledger: Arc::clone(ledger),
        }
    }

    /// Creates an empty witness for a permit already acquired from Tokio; reserves no extra slot.
    #[cfg(not(soma_internal_resource_probe))]
    pub(super) fn hold(_ledger: &Handle) -> Self {
        Self
    }

    /// Borrows the same channel ledger so occupying this reservation does not invent another channel.
    #[cfg(soma_internal_resource_probe)]
    pub(super) fn ledger(&self) -> &Handle {
        &self.ledger
    }

    /// Borrows the ordinary build's empty handle; no channel ownership or counters are retained.
    #[cfg(not(soma_internal_resource_probe))]
    pub(super) fn ledger(&self) -> &Handle {
        &Handle
    }
}

#[cfg(soma_internal_resource_probe)]
impl Drop for Reservation {
    /// Return the reservation count independently of any message that replaced it.
    fn drop(&mut self) {
        self.ledger
            .release_reservation();
    }
}
