use tokio::sync::mpsc;

use super::Queued;
use super::reservation::Reservation;
use super::slot::{Carried, Slot};

/// A slot reserved ahead of the message that will fill it.
pub struct OwnedPermit<T: Queued> {
    inner: mpsc::OwnedPermit<Carried<T>>,
    reservation: Reservation,
}

impl<T: Queued> OwnedPermit<T> {
    /// Wraps an acquired permit with the reservation witnessing its occupied capacity.
    pub(super) fn new(inner: mpsc::OwnedPermit<Carried<T>>, reservation: Reservation) -> Self {
        Self {
            inner,
            reservation,
        }
    }

    /// Fill the reserved slot. The sender Tokio returns is dropped here, as
    /// every caller of this channel family already did with the plain permit.
    pub fn send(self, message: T) {
        // The message takes over the slot the reservation was holding; the
        // reservation itself is released when it drops at the end of the call.
        let slot = Slot::occupy(
            self.reservation
                .ledger(),
            &message,
        );
        let _sender = self
            .inner
            .send(Carried::new(message, slot));
    }
}
