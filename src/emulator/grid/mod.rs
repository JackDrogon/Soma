//! Grid storage, history, reflow and text capture, corresponding to tmux `grid.c`.
//! Rows count from the oldest history line; visible coordinates are handled by
//! Grid's view operations. Lines own packed and extended cells while grids share
//! the role's character registry and mutable width policy.

mod grid;
mod grid_reader;
mod history_clock;
mod line;
mod packed_cell;

pub use grid::GridStringFlags;
pub use grid::{Grid, GridFlags, HISTORY_CELL_BYTES, HISTORY_EXTENDED_CELL_BYTES, HISTORY_LINE_BYTES};
pub use grid_reader::GridReader;
pub use history_clock::HistoryClock;
pub use line::{Line, LineFlags, Osc133Marks};
pub use packed_cell::PackedCell;

pub use crate::emulator::screen::Screen;
