//! The bytes flowing through each pane: its terminal and pipe-pane endpoints, the consumers' positions in the
//! shared ingress buffer, and size changes waiting for the terminal. Records are keyed by `PaneKey`; who runs
//! behind the pane is `soma-pane-process`'s concern.

/// Consumed-byte offsets into a pane's shared ingress buffer.
pub mod pane_buffer_offset;
/// A pane's terminal and pipe endpoints, ingress offsets and pending resizes.
pub mod pane_io;
/// Size changes queued for a pane's terminal.
pub mod pane_resizes;
/// The role's per-pane stream records behind their borrow cell.
pub mod pane_streams;
