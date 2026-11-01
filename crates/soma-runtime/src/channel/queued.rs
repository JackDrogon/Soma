/// What a message adds to the payload census while it waits in a channel.
///
/// A message whose bytes are already counted elsewhere -- by a witness the
/// payload carries, or by an owner that tracks its own submitted bytes --
/// reports only what that other counter cannot see, which is usually nothing
/// at all.
///
/// # Examples
///
/// A generic producer accepts any `Queued` message, including byte vectors:
///
/// ```
/// use soma_runtime::channel::queued::Queued;
/// use soma_runtime::channel::sender::{Sender, bounded};
///
/// fn enqueue<T: Queued>(sender: &Sender<T>, message: T) {
///     assert!(
///         sender
///             .try_send(message)
///             .is_ok()
///     );
/// }
///
/// let (sender, mut receiver) = bounded(1);
/// enqueue(&sender, vec![1_u8, 2, 3]);
/// assert_eq!(
///     receiver
///         .try_recv()
///         .unwrap(),
///     vec![1, 2, 3]
/// );
/// ```
pub trait Queued {
    /// Bytes this message owns that nothing else reports, and the storage
    /// behind them.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::channel::queued::Queued;
    ///
    /// let mut message = Vec::with_capacity(16);
    /// message.extend_from_slice(b"raw");
    /// assert_eq!(message.queued_payload(), (3, message.capacity()));
    /// message.clear();
    /// assert_eq!(message.queued_payload(), (0, message.capacity()));
    /// ```
    #[cfg(soma_internal_resource_probe)]
    fn queued_payload(&self) -> (usize, usize);
}

/// Output an owner has handed over as a bare buffer. Nothing else can reach it
/// while it waits, so the channel answers for all of it.
impl Queued for Vec<u8> {
    #[cfg(soma_internal_resource_probe)]
    fn queued_payload(&self) -> (usize, usize) {
        (self.len(), self.capacity())
    }
}
