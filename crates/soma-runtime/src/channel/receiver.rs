use std::task;

use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TryRecvError;

use super::ledger::Handle;
use super::queued::Queued;
use super::slot::Carried;

/// Exclusive consumer half, normally owned by the resource task.
/// Dropping it discards queued owned messages and their witnesses; dequeue transfers
/// payload ownership to the caller and releases only the channel's accounting.
///
/// # Examples
///
/// ```
/// use soma_runtime::channel::receiver::Receiver;
/// use soma_runtime::channel::sender::bounded;
/// use tokio::sync::mpsc::error::TrySendError;
///
/// let (sender, mut receiver): (_, Receiver<Vec<u8>>) = bounded(1);
/// sender
///     .try_send(vec![1, 2])
///     .unwrap();
/// let message = receiver
///     .try_recv()
///     .unwrap();
/// drop(receiver);
/// assert_eq!(message, vec![1, 2]);
/// assert!(matches!(sender.try_send(vec![3]), Err(TrySendError::Closed(_))));
/// ```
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
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::channel::sender::bounded;
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(async {
    /// let (sender, mut receiver) = bounded::<Vec<u8>>(2);
    /// sender
    ///     .try_send(vec![1])
    ///     .unwrap();
    /// sender
    ///     .try_send(vec![2])
    ///     .unwrap();
    /// drop(sender);
    /// assert_eq!(
    ///     receiver
    ///         .recv()
    ///         .await,
    ///     Some(vec![1])
    /// );
    /// assert_eq!(
    ///     receiver
    ///         .recv()
    ///         .await,
    ///     Some(vec![2])
    /// );
    /// assert_eq!(
    ///     receiver
    ///         .recv()
    ///         .await,
    ///     None
    /// );
    /// # });
    /// ```
    pub async fn recv(&mut self) -> Option<T> {
        self.inner
            .recv()
            .await
            .map(Carried::take)
    }

    /// Dequeue without waiting; distinguish an empty live channel from a disconnected one.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::channel::sender::bounded;
    /// use tokio::sync::mpsc::error::TryRecvError;
    ///
    /// let (sender, mut receiver) = bounded::<Vec<u8>>(1);
    /// assert_eq!(receiver.try_recv(), Err(TryRecvError::Empty));
    /// sender
    ///     .try_send(vec![1])
    ///     .unwrap();
    /// assert_eq!(
    ///     receiver
    ///         .try_recv()
    ///         .unwrap(),
    ///     vec![1]
    /// );
    /// drop(sender);
    /// assert_eq!(receiver.try_recv(), Err(TryRecvError::Disconnected));
    /// ```
    pub fn try_recv(&mut self) -> Result<T, TryRecvError> {
        self.inner
            .try_recv()
            .map(Carried::take)
    }

    /// Poll for owned work, registering the consumer's waker when pending.
    /// `Ready(None)` means closure with no buffered work left; a received value is no longer counted here.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::task::{Context, Poll, Waker};
    ///
    /// use soma_runtime::channel::sender::bounded;
    ///
    /// let (sender, mut receiver) = bounded::<Vec<u8>>(1);
    /// let mut context = Context::from_waker(Waker::noop());
    /// assert_eq!(receiver.poll_recv(&mut context), Poll::Pending);
    /// sender
    ///     .try_send(vec![1])
    ///     .unwrap();
    /// assert_eq!(receiver.poll_recv(&mut context), Poll::Ready(Some(vec![1])));
    /// drop(sender);
    /// assert_eq!(receiver.poll_recv(&mut context), Poll::Ready(None));
    /// ```
    pub fn poll_recv(&mut self, context: &mut task::Context<'_>) -> task::Poll<Option<T>> {
        self.inner
            .poll_recv(context)
            .map(|got| got.map(Carried::take))
    }

    /// Whether further sending is closed; buffered messages may still be received before exhaustion.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::channel::sender::bounded;
    /// use tokio::sync::mpsc::error::TryRecvError;
    ///
    /// let (sender, mut receiver) = bounded::<Vec<u8>>(1);
    /// sender
    ///     .try_send(vec![1])
    ///     .unwrap();
    /// assert!(!receiver.is_closed());
    /// drop(sender);
    /// assert!(receiver.is_closed());
    /// assert_eq!(
    ///     receiver
    ///         .try_recv()
    ///         .unwrap(),
    ///     vec![1]
    /// );
    /// assert_eq!(receiver.try_recv(), Err(TryRecvError::Disconnected));
    /// ```
    pub fn is_closed(&self) -> bool {
        self.inner
            .is_closed()
    }
}
