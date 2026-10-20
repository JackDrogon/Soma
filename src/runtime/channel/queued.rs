/// What a message adds to the payload census while it waits in a channel.
///
/// A message whose bytes are already counted elsewhere -- by a witness the
/// payload carries, or by an owner that tracks its own submitted bytes --
/// reports only what that other counter cannot see, which is usually nothing
/// at all.
pub trait Queued {
    /// Bytes this message owns that nothing else reports, and the storage
    /// behind them.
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
