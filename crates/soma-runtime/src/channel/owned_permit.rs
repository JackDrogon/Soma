use tokio::sync::mpsc;

use super::queued::Queued;
use super::reservation::Reservation;
use super::slot::{Carried, Slot};

/// A slot reserved ahead of the message that will fill it.
///
/// # Examples
///
/// ```
/// use soma_runtime::channel::owned_permit::OwnedPermit;
/// use soma_runtime::channel::sender::bounded;
/// use tokio::sync::mpsc::error::TryRecvError;
///
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # runtime.block_on(async {
/// let (sender, mut receiver) = bounded::<Vec<u8>>(1);
/// let permit: OwnedPermit<Vec<u8>> = sender
///     .reserve_owned()
///     .await
///     .unwrap();
/// assert!(!receiver.is_closed());
/// assert_eq!(receiver.try_recv(), Err(TryRecvError::Empty));
/// drop(permit);
/// assert!(receiver.is_closed());
/// assert_eq!(receiver.try_recv(), Err(TryRecvError::Disconnected));
/// # });
/// ```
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
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::channel::sender::bounded;
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(async {
    /// let (sender, mut receiver) = bounded::<Vec<u8>>(1);
    /// let permit = sender
    ///     .reserve_owned()
    ///     .await
    ///     .unwrap();
    /// permit.send(vec![1, 2]);
    /// assert!(receiver.is_closed());
    /// assert_eq!(
    ///     receiver
    ///         .recv()
    ///         .await,
    ///     Some(vec![1, 2])
    /// );
    /// assert_eq!(
    ///     receiver
    ///         .recv()
    ///         .await,
    ///     None
    /// );
    /// # });
    /// ```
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
