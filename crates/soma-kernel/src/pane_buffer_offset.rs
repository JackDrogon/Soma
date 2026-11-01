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
}
