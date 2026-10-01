//! The grid as the screen sees it: rows count from the top of the visible
//! area rather than from the oldest history line, and scrolling or clearing
//! the whole screen feeds the history.
//!
//! Scroll-region clear counts can wrap when the kept part exceeds the requested count.
use crate::app::core::CoreState;
use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, Grid, GridFlags, GridStringFlags};

/// The grid row holding screen row `y`.
#[inline]
fn grid_row(grid: &Grid, y: u32) -> u32 {
    // A cursor row from screen_write can be UINT_MAX; C adds history modulo u32.
    grid.history_size
        .wrapping_add(y)
}

impl Grid {
    /// The cell at visible coordinate (`x`, `y`).
    pub(crate) fn view_cell(&self, x: u32, y: u32) -> Cell {
        self.cell(x, grid_row(self, y))
    }

    /// The text of `count` cells from (`x`, `y`) without escape sequences.
    pub(crate) fn view_string_cells(&self, x: u32, y: u32, count: u32) -> Vec<u8> {
        self.string_cells(x, grid_row(self, y), count, None, GridStringFlags::empty(), None)
    }

    /// Stores `cell` at visible coordinate (`x`, `y`).
    pub(crate) fn view_set_cell(&mut self, x: u32, y: u32, cell: &Cell) {
        let row = grid_row(self, y);
        self.set_cell(x, row, cell);
    }

    /// Stores padding at visible coordinate (`x`, `y`).
    pub(crate) fn view_set_padding(&mut self, x: u32, y: u32, background: Colour) {
        let row = grid_row(self, y);
        self.set_padding(x, row, background);
    }

    /// Writes the single-byte characters from `bytes` in `cell`'s style.
    pub(crate) fn view_set_cells(&mut self, x: u32, y: u32, cell: &Cell, bytes: &[u8]) {
        self.set_cells(x, grid_row(self, y), cell, bytes);
    }

    /// Scrolls the screen into history up to its last used line, then clears the rest of it.
    pub(crate) fn view_clear_history(&mut self, core: &CoreState, background: Colour) {
        let used_lines = (0..self.height)
            .rev()
            .find(|&y| {
                self.line(grid_row(self, y))
                    .used_cell_count()
                    != 0
            })
            .map_or(0, |y| y + 1);
        if used_lines == 0 {
            self.view_clear(0, 0, self.width, self.height, background);
            return;
        }

        for _ in 0..used_lines {
            self.collect_history(false);
            self.scroll_history(core, background);
        }
        if used_lines < self.height {
            self.view_clear(0, 0, self.width, self.height - used_lines, background);
        }
        self.history_scrolled = 0;
    }

    /// Clears a visible rectangle to `background`.
    pub(crate) fn view_clear(&mut self, x: u32, y: u32, width: u32, height: u32, background: Colour) {
        self.clear(x, grid_row(self, y), width, height, background);
    }

    /// Scrolls rows `upper..=lower` up one line, feeding history when enabled.
    pub(crate) fn view_scroll_region_up(
        &mut self,
        core: &CoreState,
        upper: u32,
        lower: u32,
        background: Colour,
    ) {
        if !self
            .flags
            .contains(GridFlags::HISTORY)
        {
            let upper = grid_row(self, upper);
            let lower = grid_row(self, lower);
            self.move_lines(upper, upper + 1, lower - upper, background);
            return;
        }

        // Collecting may drop history lines, so rows are converted afterwards.
        self.collect_history(false);
        if upper == 0
            && lower
                == self
                    .height
                    .wrapping_sub(1)
        {
            self.scroll_history(core, background);
        } else {
            let upper = grid_row(self, upper);
            let lower = grid_row(self, lower);
            self.scroll_history_region(core, upper, lower, background);
        }
    }

    /// Scrolls rows `upper..=lower` down one line.
    pub(crate) fn view_scroll_region_down(&mut self, upper: u32, lower: u32, background: Colour) {
        let upper = grid_row(self, upper);
        let lower = grid_row(self, lower);
        self.move_lines(upper + 1, upper, lower - upper, background);
    }

    /// Inserts `count` blank lines at row `y`, pushing the lines below off the screen.
    pub(crate) fn view_insert_lines(&mut self, y: u32, count: u32, background: Colour) {
        let y = grid_row(self, y);
        let screen_end = grid_row(self, self.height);
        self.move_lines(y + count, y, screen_end - y - count, background);
    }

    /// Like [`Self::view_insert_lines`] inside a scroll region ending at `lower`.
    pub(crate) fn view_insert_lines_region(&mut self, lower: u32, y: u32, count: u32, background: Colour) {
        let lower = grid_row(self, lower);
        let y = grid_row(self, y);
        let region_end = lower + 1;
        let kept = region_end - y - count;
        self.move_lines(region_end - kept, y, kept, background);
        // When kept > count, C's wrapped clear count leaves the loop empty but unmarks the preceding line.
        self.clear(0, y + kept, self.width, count.wrapping_sub(kept), background);
    }

    /// Deletes `count` lines at row `y`, pulling the lines below up and clearing the bottom.
    pub(crate) fn view_delete_lines(&mut self, y: u32, count: u32, background: Colour) {
        let y = grid_row(self, y);
        let screen_end = grid_row(self, self.height);
        self.move_lines(y, y + count, screen_end - y - count, background);
        self.clear(0, screen_end - count, self.width, count, background);
    }

    /// Like [`Self::view_delete_lines`] inside a scroll region ending at `lower`.
    pub(crate) fn view_delete_lines_region(&mut self, lower: u32, y: u32, count: u32, background: Colour) {
        let lower = grid_row(self, lower);
        let y = grid_row(self, y);
        let region_end = lower + 1;
        let kept = region_end - y - count;
        self.move_lines(y, y + count, kept, background);
        // When kept > count, C's wrapped clear count leaves the loop empty but unmarks the preceding line.
        self.clear(0, y + kept, self.width, count.wrapping_sub(kept), background);
    }

    /// Inserts `count` blank cells at `x`, pushing the rest of the row right.
    pub(crate) fn view_insert_cells(&mut self, x: u32, y: u32, count: u32, background: Colour) {
        let y = grid_row(self, y);
        let width = self.width;
        if x >= width - 1 {
            self.clear(x, y, 1, 1, background);
            return;
        }
        self.move_cells(x + count, x, y, width - x - count, background);
    }

    /// Deletes `count` cells at `x`, pulling the rest of the row left.
    pub(crate) fn view_delete_cells(&mut self, x: u32, y: u32, count: u32, background: Colour) {
        let y = grid_row(self, y);
        let width = self.width;
        self.move_cells(x, x + count, y, width - x - count, background);
        self.clear(width - count, y, count, 1, background);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::grid::{LineFlags, grid_default_cell};
    use crate::terminal::utf8::Utf8Char;

    fn put(grid: &mut Grid, x: u32, y: u32, byte: u8) {
        let mut cell = grid_default_cell;
        cell.character = Utf8Char::from_byte(byte);
        grid.view_set_cell(x, y, &cell);
    }

    fn character(grid: &Grid, x: u32, y: u32) -> u8 {
        grid.view_cell(x, y)
            .character
            .first_byte()
    }

    #[test]
    fn clear_history_keeps_lines_up_to_the_last_used_one() {
        let _core = crate::app::core::test_core();
        let mut grid = Grid::standalone(4, 4, 100);
        put(&mut grid, 0, 0, b'a');
        put(&mut grid, 1, 2, b'c');
        grid.history_scrolled = 5;

        grid.view_clear_history(&_core, Colour::Default);

        // Rows 0..=2, blank row 1 included, went to history; the screen is blank.
        assert_eq!(grid.history_size, 3);
        assert_eq!(grid.history_scrolled, 0);
        assert_eq!(
            grid.cell(0, 0)
                .character
                .first_byte(),
            b'a'
        );
        assert_eq!(
            grid.cell(1, 2)
                .character
                .first_byte(),
            b'c'
        );
        assert!((0..4).all(|y| (0..4).all(|x| character(&grid, x, y) == b' ')));
    }

    #[test]
    fn clear_history_of_a_blank_screen_only_clears_it() {
        let core = crate::app::core::test_core();
        let mut grid = Grid::standalone(4, 2, 100);
        grid.view_clear_history(&core, Colour::Default);
        assert_eq!(grid.history_size, 0);
    }

    #[test]
    fn region_clear_with_underflowed_count_only_unmarks_preceding_wrap() {
        let mut grid = Grid::standalone(4, 5, 0);
        for (y, byte) in b"abcde"
            .iter()
            .enumerate()
        {
            put(&mut grid, 0, y as u32, *byte);
        }
        grid.line_mut(4)
            .flags
            .insert(LineFlags::WRAPPED);
        grid.view_delete_lines_region(4, 0, 1, Colour::Default);
        assert!(
            !grid
                .line(3)
                .flags
                .contains(LineFlags::WRAPPED)
        );
        assert_eq!(character(&grid, 0, 0), b'b');
        assert_eq!(character(&grid, 0, 3), b'e');
        assert_eq!(character(&grid, 0, 4), b' ');
    }
}
