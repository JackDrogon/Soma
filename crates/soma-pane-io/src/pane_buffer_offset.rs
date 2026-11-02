//! Modular byte offset into a pane's output buffer, shared by the pane and control-mode consumers.
//! Wraps modulo `usize`, unlike `PhysicalOffset`.

/// Absolute consumed-byte position of one pane-output consumer.
/// Mirrors `struct window_pane_offset`; counters wrap modulo `usize` and are interpreted
/// relative to the pane's buffer base, not as indexes into a particular allocation.
#[derive(Copy, Clone)]
pub struct PaneBufferOffset {
    used: usize,
}

impl PaneBufferOffset {
    /// Starts a consumer at the supplied modular absolute byte position.
    pub fn new(used: usize) -> Self {
        Self {
            used,
        }
    }

    /// Returns the consumer's modular absolute byte position.
    pub fn used(&self) -> usize {
        self.used
    }

    /// Replaces the consumer's position without advancing or consuming input.
    pub fn set_used(&mut self, used: usize) {
        self.used = used;
    }

    /// Ports `window_pane_update_used_data()`; advances by at most the supplied unread byte count.
    /// Uses the pane's modular absolute byte accounting without consuming endpoint ingress itself.
    pub fn advance(&mut self, unread: usize, size: usize) {
        self.used = self
            .used
            .wrapping_add(size.min(unread));
    }

    /// Bytes of an ingress buffer this consumer has passed, where `base` is the absolute position of its first
    /// byte. A consumer beyond the buffered bytes has passed all of them.
    pub fn consumed_in(self, base: usize, ingress_len: usize) -> usize {
        // Absolute counters wrap modulo `usize` while the consumer's distance from `base` stays valid.
        self.used
            .wrapping_sub(base)
            .min(ingress_len)
    }

    /// The suffix of `ingress` this consumer has not read (`window_pane_get_new_data()`).
    pub fn unread_in(self, base: usize, ingress: &[u8]) -> &[u8] {
        &ingress[self.consumed_in(base, ingress.len())..]
    }

    /// Unread byte count in tmux's modular accounting, not clamped: the consumer must describe this buffer.
    pub fn unread_len(self, base: usize, ingress_len: usize) -> usize {
        ingress_len.wrapping_sub(
            self.used
                .wrapping_sub(base),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::PaneBufferOffset;

    /// A consumer's position is read relative to the buffer base, so the unread suffix starts where it stopped.
    #[test]
    fn unread_suffix_starts_at_the_consumer_relative_to_the_base() {
        let ingress = b"ab\0\xffcd";
        let consumer = PaneBufferOffset::new(102);
        assert_eq!(consumer.consumed_in(100, ingress.len()), 2);
        assert_eq!(consumer.unread_in(100, ingress), b"\0\xffcd");
        assert_eq!(consumer.unread_len(100, ingress.len()), 4);
    }

    /// Counters that wrapped past `usize::MAX` still measure the same distance from the base.
    #[test]
    fn wrapped_counters_keep_their_distance_from_the_base() {
        let ingress = b"xyz";
        let consumer = PaneBufferOffset::new(1);
        let base = usize::MAX - 1;
        assert_eq!(consumer.consumed_in(base, ingress.len()), 3);
        assert_eq!(consumer.unread_in(base, ingress), b"");
        assert_eq!(consumer.unread_len(base, ingress.len()), 0);
        assert_eq!(PaneBufferOffset::new(base).unread_in(base, ingress), b"xyz");
    }

    /// A consumer past the buffered bytes reads nothing; the unclamped count shows how far past it is.
    #[test]
    fn consumer_past_the_buffer_reads_nothing() {
        let consumer = PaneBufferOffset::new(10);
        assert_eq!(consumer.consumed_in(0, 3), 3);
        assert_eq!(consumer.unread_in(0, b"abc"), b"");
        assert_eq!(consumer.unread_len(0, 3), 3usize.wrapping_sub(10));
        assert_eq!(consumer.unread_in(0, b""), b"");
    }

    /// Advancing never passes the unread count, whatever size the caller offers.
    #[test]
    fn advance_is_bounded_by_the_unread_count() {
        let mut consumer = PaneBufferOffset::new(usize::MAX);
        consumer.advance(2, 5);
        assert_eq!(consumer.used(), 1);
        consumer.advance(4, 3);
        assert_eq!(consumer.used(), 4);
    }
}
