#[cfg(soma_internal_resource_probe)]
use std::sync::Arc;

use super::ledger::Handle;
use super::queued::Queued;

/// A message together with the channel slot it occupies.
pub(super) struct Carried<T> {
    message: T,
    _slot: Slot,
}

impl<T> Carried<T> {
    /// Couples a message with the slot witness released on dequeue or discard.
    pub(crate) fn new(message: T, _slot: Slot) -> Self {
        Self {
            message,
            _slot,
        }
    }

    /// Hand the message to whoever takes it out of the channel, releasing the
    /// slot and the payload the channel was answering for.
    pub(super) fn take(self) -> T {
        self.message
    }
}

/// No test can run in this configuration, so the compiler checks the claim
/// instead of prose.
#[cfg(not(soma_internal_resource_probe))]
const _: () = {
    use tokio::sync::mpsc;

    use super::sender::Sender;
    assert!(size_of::<Carried<Vec<u8>>>() == size_of::<Vec<u8>>());
    assert!(size_of::<Sender<Vec<u8>>>() == size_of::<mpsc::Sender<Vec<u8>>>());
};

/// One occupied message slot, released by its own destructor so that a message
/// the channel discards on its own -- with a dropped receiver, or a send that
/// was refused -- cannot stay counted.
#[cfg(soma_internal_resource_probe)]
pub(super) struct Slot {
    ledger: Handle,
    bytes: usize,
    storage: usize,
}

/// Zero-sized slot witness; ordinary messages carry no diagnostic counters.
#[cfg(not(soma_internal_resource_probe))]
pub(super) struct Slot;

impl Slot {
    /// Count one moved message and only the payload that its type says is not counted elsewhere.
    /// The returned witness keeps the ledger alive until dequeue, refusal, or drop releases it.
    #[cfg(soma_internal_resource_probe)]
    pub(super) fn occupy<T: Queued>(ledger: &Handle, message: &T) -> Self {
        let ledger = Arc::clone(ledger);
        let (bytes, storage) = message.queued_payload();
        ledger.occupy(bytes, storage);
        Self {
            ledger,
            bytes,
            storage,
        }
    }

    /// Creates an empty witness without inspecting payload; Tokio still owns actual slot accounting.
    #[cfg(not(soma_internal_resource_probe))]
    pub(super) fn occupy<T: Queued>(_ledger: &Handle, _message: &T) -> Self {
        Self
    }
}

#[cfg(soma_internal_resource_probe)]
impl Drop for Slot {
    /// Undo exactly this message's slot, byte, and storage contributions.
    fn drop(&mut self) {
        // This undoes the `occupy` this same slot made, so no counter can go below zero.
        self.ledger
            .vacate(self.bytes, self.storage);
    }
}
