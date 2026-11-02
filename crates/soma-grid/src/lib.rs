//! Grid storage, history, reflow and text capture (tmux `grid.c`, `grid-reader.c`), and the OSC 8 hyperlink
//! registry its cells point into (tmux `hyperlinks.c`).
//!
//! Rows count from the oldest history line; visible coordinates are handled by Grid's view operations. Lines own
//! packed and extended cells while grids share the role's character registry and mutable width policy.

/// Grid storage, history, reflow and capture operations from tmux `grid.c`.
pub mod grid;
pub mod grid_reader;
/// Time samples used to stamp history lines relative to role startup.
pub mod history_clock;
pub mod hyperlinks;
/// Per-row cell storage and OSC 133 shell-integration marks.
pub mod line;
/// Compact stored cells and their references to per-line extended entries.
pub mod packed_cell;

#[cfg(test)]
mod test_fixtures;
