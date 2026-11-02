use soma_cell::cell::Cell;
use soma_grid::hyperlinks::Hyperlinks;
use soma_grid::line::LineFlags;

use crate::screen::screen::Screen;
use crate::screen_output::ScreenAppearance;

/// Read-only screen facts needed by `tty_draw_line()`, from a live screen or owned dispatch snapshot.
/// Row coordinates exclude history; snapshot callers must restrict queries to captured rows.
pub trait DrawingSource {
    /// Screen columns available to drawing and wrap calculations.
    fn width(&self) -> u32;
    /// Decodes a cell at visible coordinates using this source's character table.
    fn cell(&self, column: u32, row: u32) -> Cell;
    /// Number of stored cells in a visible row, excluding implicit trailing default cells.
    fn stored_cell_count(&self, row: u32) -> u32;
    /// Row metadata, including whether text wraps to the next visible row.
    fn line_flags(&self, row: u32) -> LineFlags;
    /// Applies selection style to a cell, or returns `None` when no shown selection supplies a style.
    fn selected_cell(&self, source: &Cell) -> Option<Cell>;
    /// Live hyperlink registry, if available; owned snapshots use a separate style handle instead.
    fn hyperlinks(&self) -> Option<&Hyperlinks>;
    /// Captured cursor/default-mode facts, or `None` for an uninitialized drawing snapshot.
    fn mode(&self) -> Option<ScreenAppearance>;
}

impl DrawingSource for Screen {
    fn width(&self) -> u32 {
        self.grid()
            .width()
    }

    fn cell(&self, column: u32, row: u32) -> Cell {
        self.grid()
            .view_cell(column, row)
    }

    fn stored_cell_count(&self, row: u32) -> u32 {
        let grid = self.grid();
        grid.line(grid.history_size() + row)
            .stored_cell_count()
    }

    fn line_flags(&self, row: u32) -> LineFlags {
        let grid = self.grid();
        grid.line(grid.history_size() + row)
            .flags()
    }

    fn selected_cell(&self, source: &Cell) -> Option<Cell> {
        self.selection()
            .and_then(|selection| selection.selected_cell(source))
    }

    fn hyperlinks(&self) -> Option<&Hyperlinks> {
        self.hyperlinks()
    }

    fn mode(&self) -> Option<ScreenAppearance> {
        Some(ScreenAppearance::from(self))
    }
}
