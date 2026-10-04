//! The grid as the screen sees it: rows count from the top of the visible
//! area rather than from the oldest history line, and scrolling or clearing
//! the whole screen feeds the history.
//!
//! Scroll-region clear counts can wrap when the kept part exceeds the requested count.
use crate::app::core::CoreState;
use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, Grid, GridFlags, GridStringFlags};

impl Grid {
    /// The cell at visible coordinate (`x`, `y`).
    pub(crate) fn view_cell(&self, x: u32, y: u32) -> Cell {
        self.cell(x, self.view_row(y))
    }

    /// The text of `count` cells from (`x`, `y`) without escape sequences.
    pub(crate) fn view_string_cells(&self, x: u32, y: u32, count: u32) -> Vec<u8> {
        self.string_cells(x, self.view_row(y), count, None, GridStringFlags::empty(), None)
    }

    /// Stores `cell` at visible coordinate (`x`, `y`).
    pub(crate) fn view_set_cell(&mut self, x: u32, y: u32, cell: &Cell) {
        let row = self.view_row(y);
        self.set_cell(x, row, cell);
    }

    /// Stores padding at visible coordinate (`x`, `y`).
    pub(crate) fn view_set_padding(&mut self, x: u32, y: u32, background: Colour) {
        let row = self.view_row(y);
        self.set_padding(x, row, background);
    }

    /// Writes the single-byte characters from `bytes` in `cell`'s style.
    pub(crate) fn view_set_cells(&mut self, x: u32, y: u32, cell: &Cell, bytes: &[u8]) {
        self.set_cells(x, self.view_row(y), cell, bytes);
    }

    /// Scrolls the screen into history up to its last used line, then clears the rest of it.
    pub(crate) fn view_clear_history(&mut self, core: &CoreState, background: Colour) {
        let used_lines = (0..self.height)
            .rev()
            .find(|&y| {
                self.line(self.view_row(y))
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
        self.clear(x, self.view_row(y), width, height, background);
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
            let upper = self.view_row(upper);
            let lower = self.view_row(lower);
            self.move_lines(upper, upper + 1, lower - upper, background);
            return;
        }

        // Collecting may drop history lines, so rows are converted afterwards.
        self.collect_history(false);
        // Zero-row screens use UINT_MAX as their lower scroll bound, matching screen reinitialization.
        if upper == 0
            && lower
                == self
                    .height
                    .wrapping_sub(1)
        {
            self.scroll_history(core, background);
        } else {
            let upper = self.view_row(upper);
            let lower = self.view_row(lower);
            self.scroll_history_region(core, upper, lower, background);
        }
    }

    /// Scrolls rows `upper..=lower` down one line.
    pub(crate) fn view_scroll_region_down(&mut self, upper: u32, lower: u32, background: Colour) {
        let upper = self.view_row(upper);
        let lower = self.view_row(lower);
        self.move_lines(upper + 1, upper, lower - upper, background);
    }

    /// Inserts `count` blank lines at row `y`, pushing the lines below off the screen.
    pub(crate) fn view_insert_lines(&mut self, y: u32, count: u32, background: Colour) {
        let y = self.view_row(y);
        let screen_end = self.view_row(self.height);
        self.move_lines(y + count, y, screen_end - y - count, background);
    }

    /// Like [`Self::view_insert_lines`] inside a scroll region ending at `lower`.
    pub(crate) fn view_insert_lines_region(&mut self, lower: u32, y: u32, count: u32, background: Colour) {
        let lower = self.view_row(lower);
        let y = self.view_row(y);
        let region_end = lower + 1;
        let kept = region_end - y - count;
        self.move_lines(region_end - kept, y, kept, background);
        // When kept > count, C's wrapped clear count leaves the loop empty but unmarks the preceding line.
        self.clear(0, y + kept, self.width, count.wrapping_sub(kept), background);
    }

    /// Deletes `count` lines at row `y`, pulling the lines below up and clearing the bottom.
    pub(crate) fn view_delete_lines(&mut self, y: u32, count: u32, background: Colour) {
        let y = self.view_row(y);
        let screen_end = self.view_row(self.height);
        self.move_lines(y, y + count, screen_end - y - count, background);
        self.clear(0, screen_end - count, self.width, count, background);
    }

    /// Like [`Self::view_delete_lines`] inside a scroll region ending at `lower`.
    pub(crate) fn view_delete_lines_region(&mut self, lower: u32, y: u32, count: u32, background: Colour) {
        let lower = self.view_row(lower);
        let y = self.view_row(y);
        let region_end = lower + 1;
        let kept = region_end - y - count;
        self.move_lines(y, y + count, kept, background);
        // When kept > count, C's wrapped clear count leaves the loop empty but unmarks the preceding line.
        self.clear(0, y + kept, self.width, count.wrapping_sub(kept), background);
    }

    /// Inserts `count` blank cells at `x`, pushing the rest of the row right.
    pub(crate) fn view_insert_cells(&mut self, x: u32, y: u32, count: u32, background: Colour) {
        let y = self.view_row(y);
        let width = self.width;
        if x >= width - 1 {
            self.clear(x, y, 1, 1, background);
            return;
        }
        self.move_cells(x + count, x, y, width - x - count, background);
    }

    /// Deletes `count` cells at `x`, pulling the rest of the row left.
    pub(crate) fn view_delete_cells(&mut self, x: u32, y: u32, count: u32, background: Colour) {
        let y = self.view_row(y);
        let width = self.width;
        self.move_cells(x, x + count, y, width - x - count, background);
        self.clear(width - count, y, count, 1, background);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::grid::test_support::standalone_grid;
    use crate::terminal::grid::{GRID_DEFAULT_CELL, LineFlags};
    use crate::terminal::utf8::Utf8Char;

    fn put(grid: &mut Grid, x: u32, y: u32, byte: u8) {
        let mut cell = GRID_DEFAULT_CELL;
        cell.character = Utf8Char::from_byte(byte);
        grid.view_set_cell(x, y, &cell);
    }

    fn character(grid: &Grid, x: u32, y: u32) -> u8 {
        grid.view_cell(x, y)
            .character
            .first_byte()
    }

    mod visible_rows {
        use super::*;

        /// Given history above a visible row, when deleting its cells, then only visible text shifts.
        #[test]
        fn cell_deletion_keeps_history_and_visible_offsets_separate() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut grid = standalone_grid(5, 2, 10);
            grid.view_set_cells(0, 0, &GRID_DEFAULT_CELL, b"old");
            grid.view_set_cells(0, 1, &GRID_DEFAULT_CELL, b"abcde");
            grid.view_scroll_region_up(&core, 0, 1, Colour::Default);

            // When
            grid.view_delete_cells(1, 0, 2, Colour::Default);

            // Then
            assert_eq!(grid.view_string_cells(0, 0, 5), b"ade  ", "visible deletion changed");
            assert_eq!(
                grid.string_cells(0, 0, 3, None, crate::terminal::grid::GridStringFlags::empty(), None),
                b"old",
                "history changed"
            );
        }

        /// Given history above the screen, when a visible cell changes, then the history stays untouched.
        #[test]
        fn visible_coordinates_skip_history() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut grid = standalone_grid(4, 2, 10);
            put(&mut grid, 0, 0, b'h');
            put(&mut grid, 0, 1, b'v');
            grid.view_scroll_region_up(&core, 0, 1, Colour::Default);

            // When
            put(&mut grid, 1, 0, b'x');

            // Then
            assert_eq!(grid.history_size(), 1, "one row entered history");
            assert_eq!(
                grid.cell(0, 0)
                    .character
                    .first_byte(),
                b'h',
                "history changed"
            );
            assert_eq!(grid.view_string_cells(0, 0, 2), b"vx", "visible row shifted");
            assert_eq!(character(&grid, 0, 1), b' ', "new bottom row was not cleared");
        }
    }

    #[test]
    fn clear_history_keeps_lines_up_to_the_last_used_one() {
        let _core = crate::app::core::test_support::test_core();
        let mut grid = standalone_grid(4, 4, 100);
        put(&mut grid, 0, 0, b'a');
        put(&mut grid, 1, 2, b'c');
        grid.set_history_scrolled(5);

        grid.view_clear_history(&_core, Colour::Default);

        // Rows 0..=2, blank row 1 included, went to history; the screen is blank.
        assert_eq!(grid.history_size(), 3);
        assert_eq!(grid.history_scrolled(), 0);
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
        let core = crate::app::core::test_support::test_core();
        let mut grid = standalone_grid(4, 2, 100);
        grid.view_clear_history(&core, Colour::Default);
        assert_eq!(grid.history_size(), 0);
    }

    #[test]
    fn region_clear_with_underflowed_count_only_unmarks_preceding_wrap() {
        let mut grid = standalone_grid(4, 5, 0);
        for (y, byte) in b"abcde"
            .iter()
            .enumerate()
        {
            put(&mut grid, 0, y as u32, *byte);
        }
        grid.line_mut(4)
            .insert_flags(LineFlags::WRAPPED);
        grid.view_delete_lines_region(4, 0, 1, Colour::Default);
        assert!(
            !grid
                .line(3)
                .flags()
                .contains(LineFlags::WRAPPED)
        );
        assert_eq!(character(&grid, 0, 0), b'b');
        assert_eq!(character(&grid, 0, 3), b'e');
        assert_eq!(character(&grid, 0, 4), b' ');
    }
}
