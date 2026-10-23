use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TryRecvError;

use super::Queued;
use super::ledger::Handle;
use super::slot::Carried;

/// Exclusive consumer half, normally owned by the resource task.
/// Dropping it discards queued owned messages and their witnesses; dequeue transfers
/// payload ownership to the caller and releases only the channel's accounting.
pub struct Receiver<T: Queued> {
    inner: mpsc::Receiver<Carried<T>>,
    _ledger: Handle,
}

impl<T: Queued> Receiver<T> {
    /// Wraps a receiver while retaining its channel's accounting handle.
    pub(super) fn new(inner: mpsc::Receiver<Carried<T>>, _ledger: Handle) -> Self {
        Self {
            inner,
            _ledger,
        }
    }

    /// Wait for a message and release its queue witness when transferring ownership.
    /// Returns `None` once the channel is closed and buffered messages are exhausted.
    pub async fn recv(&mut self) -> Option<T> {
        self.inner
            .recv()
            .await
            .map(Carried::take)
    }

    /// Dequeue without waiting; distinguish an empty live channel from a disconnected one.
    pub fn try_recv(&mut self) -> std::result::Result<T, TryRecvError> {
        self.inner
            .try_recv()
            .map(Carried::take)
    }

    /// Poll for owned work, registering the consumer's waker when pending.
    /// `Ready(None)` means closure with no buffered work left; a received value is no longer counted here.
    pub fn poll_recv(&mut self, context: &mut std::task::Context<'_>) -> std::task::Poll<Option<T>> {
        self.inner
            .poll_recv(context)
            .map(|got| got.map(Carried::take))
    }

    /// Whether further sending is closed; buffered messages may still be received before exhaustion.
    pub fn is_closed(&self) -> bool {
        self.inner
            .is_closed()
    }
}
