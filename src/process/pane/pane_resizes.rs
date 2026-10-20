//! Pending PTY size transitions and FIFO coalescing, independent of model and screen state.

/// A pane size transition waiting to be applied to the PTY.
/// Mirrors `struct window_pane_resize`, retaining old and new cell dimensions until dequeued.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneResize {
    width: u32,
    height: u32,
    old_width: u32,
    old_height: u32,
}

impl PaneResize {
    /// Captures the new and previous cell dimensions without resizing a screen or PTY.
    #[inline]
    pub fn new(width: u32, height: u32, old_width: u32, old_height: u32) -> Self {
        Self {
            width,
            height,
            old_width,
            old_height,
        }
    }

    /// Returns the new pane size.
    #[inline]
    pub fn size(self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Returns the pane size before this transition.
    #[inline]
    pub fn old_size(self) -> (u32, u32) {
        (self.old_width, self.old_height)
    }
}
