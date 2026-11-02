//! Who runs behind each pane: the program's identity and exit state, retained across exit and respawn.
//! Records are keyed by `PaneKey`; the pane's bytes are `soma-pane-io`'s, its model and screen live elsewhere.

/// The pane program's identity and exit state.
pub mod pane_process;
/// The role's per-pane process records behind their borrow cell.
pub mod pane_processes;
