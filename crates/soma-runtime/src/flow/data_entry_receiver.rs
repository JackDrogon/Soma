use tokio::sync::mpsc;

use super::{DATA_ENTRY_MESSAGE_CAPACITY, DataEntrySender, DataFact};

/// Nonblocking queue observation, distinguishing temporary emptiness from final disconnection.
pub enum TryDataEntry {
    /// One published write acknowledgement was removed from the queue for driver consumption.
    Ready(DataFact),
    /// No fact is queued now, but a producer can still publish one later.
    Empty,
    /// The queue is drained and disconnected, so no further acknowledgement can arrive.
    Closed,
}

/// Driver-owned exclusive consumer of write acknowledgements from resource tasks.
/// Consuming a fact advances protocol state separately from observing that task's join result.
pub struct DataEntryReceiver {
    receiver: mpsc::Receiver<DataFact>,
}

impl DataEntryReceiver {
    /// Poll for progress; pending registers the driver waker and `None` means the closed queue is drained.
    pub fn poll_recv(&mut self, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<DataFact>> {
        self.receiver
            .poll_recv(cx)
    }

    /// Take one fact without waiting, preserving the empty-versus-disconnected distinction.
    pub fn try_recv_entry(&mut self) -> TryDataEntry {
        match self
            .receiver
            .try_recv()
        {
            Ok(fact) => TryDataEntry::Ready(fact),
            Err(mpsc::error::TryRecvError::Empty) => TryDataEntry::Empty,
            Err(mpsc::error::TryRecvError::Disconnected) => TryDataEntry::Closed,
        }
    }

    /// Number of published acknowledgements still queued, excluding producers' outstanding permits.
    #[cfg(soma_internal_resource_probe)]
    pub fn queued(&self) -> usize {
        self.receiver
            .len()
    }
}

/// Create the role's shared write-progress queue with the fixed message-slot capacity.
/// The driver retains the receiver while per-resource producers hold sender clones.
pub fn data_entry() -> (DataEntrySender, DataEntryReceiver) {
    let (sender, receiver) = mpsc::channel(DATA_ENTRY_MESSAGE_CAPACITY);
    (
        DataEntrySender::new(sender),
        DataEntryReceiver {
            receiver,
        },
    )
}
