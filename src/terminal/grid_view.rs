//! The grid as the screen sees it: rows count from the top of the visible
//! area rather than from the oldest history line, and scrolling or clearing
//! the whole screen feeds the history.
//!
//! Arithmetic wraps as tmux's unsigned C does. The results are passed into
//! grid clear and move, which rely on that wrap; a row or count may already
//! be a wrapped coordinate.

use crate::platform::libc_bindings::{size_t, u_int};
use crate::terminal::colour::Colour;
use crate::terminal::grid::{
    Cell, Grid, GridFlags, grid_clear, grid_collect_history, grid_get_cell, grid_move_cells, grid_move_lines,
    grid_scroll_history, grid_scroll_history_region, grid_set_cell, grid_set_cells, grid_set_padding,
    grid_string_cells,
};

/// The grid row holding screen row `y`.
#[inline]
unsafe fn grid_row(grid: *mut Grid, y: u_int) -> u_int {
    // Wraps like C: history plus a screen row may already have wrapped.
    (*grid)
        .history_size
        .wrapping_add(y)
}

pub unsafe fn grid_view_get_cell(grid: *mut Grid, x: u_int, y: u_int, cell: *mut Cell) {
    grid_get_cell(grid, x, grid_row(grid, y), cell);
}

pub unsafe fn grid_view_set_cell(grid: *mut Grid, x: u_int, y: u_int, cell: *const Cell) {
    grid_set_cell(grid, x, grid_row(grid, y), cell);
}

pub unsafe fn grid_view_set_padding(grid: *mut Grid, x: u_int, y: u_int, background: Colour) {
    grid_set_padding(grid, x, grid_row(grid, y), background);
}

/// Writes `length` single-byte characters from `bytes` in `cell`'s style.
pub unsafe fn grid_view_set_cells(
    grid: *mut Grid,
    x: u_int,
    y: u_int,
    cell: *const Cell,
    bytes: *const ::core::ffi::c_char,
    length: size_t,
) {
    grid_set_cells(grid, x, grid_row(grid, y), cell, bytes, length);
}

/// Scrolls the screen into history up to its last used line, then clears
/// the rest of it.
pub unsafe fn grid_view_clear_history(grid: *mut Grid, background: Colour) {
    let used_lines = (0..(*grid).height)
        .rev()
        .find(|&y| {
            (*grid)
                .line(grid_row(grid, y))
                .used_cell_count()
                != 0
        })
        .map_or(0, |y| y + 1);
    if used_lines == 0 {
        grid_view_clear(grid, 0, 0, (*grid).width, (*grid).height, background);
        return;
    }

    for _ in 0..used_lines {
        grid_collect_history(grid, 0);
        grid_scroll_history(grid, background);
    }
    if used_lines < (*grid).height {
        grid_view_clear(grid, 0, 0, (*grid).width, (*grid).height - used_lines, background);
    }
    (*grid).history_scrolled = 0;
}

pub unsafe fn grid_view_clear(
    grid: *mut Grid,
    x: u_int,
    y: u_int,
    width: u_int,
    height: u_int,
    background: Colour,
) {
    grid_clear(grid, x, grid_row(grid, y), width, height, background);
}

/// Scrolls rows `upper..=lower` up one line. With history on, the line
/// leaving the top goes into history.
pub unsafe fn grid_view_scroll_region_up(grid: *mut Grid, upper: u_int, lower: u_int, background: Colour) {
    if !(*grid)
        .flags
        .contains(GridFlags::HISTORY)
    {
        let upper = grid_row(grid, upper);
        let lower = grid_row(grid, lower);
        // Wraps like C: the moved count is passed into grid_move_lines, which wraps.
        grid_move_lines(grid, upper, upper.wrapping_add(1), lower.wrapping_sub(upper), background);
        return;
    }

    // Collecting may drop history lines, so rows are converted afterwards.
    grid_collect_history(grid, 0);
    // Wraps like C: a zero-height screen's last row is the unsigned maximum.
    if upper == 0
        && lower
            == (*grid)
                .height
                .wrapping_sub(1)
    {
        grid_scroll_history(grid, background);
    } else {
        let upper = grid_row(grid, upper);
        let lower = grid_row(grid, lower);
        grid_scroll_history_region(grid, upper, lower, background);
    }
}

/// Scrolls rows `upper..=lower` down one line.
pub unsafe fn grid_view_scroll_region_down(grid: *mut Grid, upper: u_int, lower: u_int, background: Colour) {
    let upper = grid_row(grid, upper);
    let lower = grid_row(grid, lower);
    // Wraps like C: the moved count is passed into grid_move_lines, which wraps.
    grid_move_lines(grid, upper.wrapping_add(1), upper, lower.wrapping_sub(upper), background);
}

/// Inserts `count` blank lines at row `y`, pushing the lines below down and
/// off the bottom of the screen.
pub unsafe fn grid_view_insert_lines(grid: *mut Grid, y: u_int, count: u_int, background: Colour) {
    let y = grid_row(grid, y);
    let screen_end = grid_row(grid, (*grid).height);
    // Wraps like C: the destination and count are passed into grid_move_lines.
    grid_move_lines(
        grid,
        y.wrapping_add(count),
        y,
        screen_end
            .wrapping_sub(y)
            .wrapping_sub(count),
        background,
    );
}

/// Like [`grid_view_insert_lines`] inside a scroll region ending at `lower`.
pub unsafe fn grid_view_insert_lines_region(
    grid: *mut Grid,
    lower: u_int,
    y: u_int,
    count: u_int,
    background: Colour,
) {
    let lower = grid_row(grid, lower);
    let y = grid_row(grid, y);
    // Wraps like C: the kept count and clear range are passed into grid clear/move.
    let kept = lower
        .wrapping_add(1)
        .wrapping_sub(y)
        .wrapping_sub(count);
    grid_move_lines(
        grid,
        lower
            .wrapping_add(1)
            .wrapping_sub(kept),
        y,
        kept,
        background,
    );
    grid_clear(grid, 0, y.wrapping_add(kept), (*grid).width, count.wrapping_sub(kept), background);
}

/// Deletes `count` lines at row `y`, pulling the lines below up and clearing
/// the bottom of the screen.
pub unsafe fn grid_view_delete_lines(grid: *mut Grid, y: u_int, count: u_int, background: Colour) {
    let y = grid_row(grid, y);
    let screen_end = grid_row(grid, (*grid).height);
    // Wraps like C: the source and clear range are passed into grid clear/move.
    grid_move_lines(
        grid,
        y,
        y.wrapping_add(count),
        screen_end
            .wrapping_sub(y)
            .wrapping_sub(count),
        background,
    );
    grid_clear(grid, 0, screen_end.wrapping_sub(count), (*grid).width, count, background);
}

/// Like [`grid_view_delete_lines`] inside a scroll region ending at `lower`.
pub unsafe fn grid_view_delete_lines_region(
    grid: *mut Grid,
    lower: u_int,
    y: u_int,
    count: u_int,
    background: Colour,
) {
    let lower = grid_row(grid, lower);
    let y = grid_row(grid, y);
    // Wraps like C: the kept count and clear range are passed into grid clear/move.
    let kept = lower
        .wrapping_add(1)
        .wrapping_sub(y)
        .wrapping_sub(count);
    grid_move_lines(grid, y, y.wrapping_add(count), kept, background);
    grid_clear(grid, 0, y.wrapping_add(kept), (*grid).width, count.wrapping_sub(kept), background);
}

/// Inserts `count` blank cells at `x`, pushing the rest of the row right.
pub unsafe fn grid_view_insert_cells(grid: *mut Grid, x: u_int, y: u_int, count: u_int, background: Colour) {
    let y = grid_row(grid, y);
    let width = (*grid).width;
    // Wraps like C: a zero-width row's last column is the unsigned maximum.
    if x >= width.wrapping_sub(1) {
        grid_clear(grid, x, y, 1, 1, background);
        return;
    }
    // Wraps like C: the destination and count are passed into grid_move_cells.
    grid_move_cells(
        grid,
        x.wrapping_add(count),
        x,
        y,
        width
            .wrapping_sub(x)
            .wrapping_sub(count),
        background,
    );
}

/// Deletes `count` cells at `x`, pulling the rest of the row left.
pub unsafe fn grid_view_delete_cells(grid: *mut Grid, x: u_int, y: u_int, count: u_int, background: Colour) {
    let y = grid_row(grid, y);
    let width = (*grid).width;
    // Wraps like C: the source and clear start are passed into grid clear/move.
    grid_move_cells(
        grid,
        x,
        x.wrapping_add(count),
        y,
        width
            .wrapping_sub(x)
            .wrapping_sub(count),
        background,
    );
    grid_clear(grid, width.wrapping_sub(count), y, count, 1, background);
}

/// The text of `count` cells from (`x`, `y`) without escape sequences.
pub unsafe fn grid_view_string_cells(
    grid: *mut Grid,
    x: u_int,
    y: u_int,
    count: u_int,
) -> *mut ::core::ffi::c_char {
    grid_string_cells(grid, x, grid_row(grid, y), count, ::core::ptr::null_mut(), 0, ::core::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::grid::{grid_create, grid_default_cell, grid_destroy};
    use crate::terminal::utf8::Utf8Char;

    unsafe fn put(grid: *mut Grid, x: u_int, y: u_int, byte: u8) {
        let mut cell = grid_default_cell;
        cell.character = Utf8Char::from_byte(byte);
        grid_view_set_cell(grid, x, y, &cell);
    }

    unsafe fn character(grid: *mut Grid, x: u_int, y: u_int) -> u8 {
        let mut cell = Cell::default();
        grid_view_get_cell(grid, x, y, &mut cell);
        cell.character
            .first_byte()
    }

    #[test]
    fn clear_history_keeps_lines_up_to_the_last_used_one() {
        unsafe {
            let grid = grid_create(4, 4, 100);
            put(grid, 0, 0, b'a');
            put(grid, 1, 2, b'c');
            (*grid).history_scrolled = 5;

            grid_view_clear_history(grid, Colour::Default);

            // Rows 0..=2, blank row 1 included, went to history; the screen is blank.
            assert_eq!((*grid).history_size, 3);
            assert_eq!((*grid).history_scrolled, 0);
            let history_cell = |x, y| {
                let mut cell = Cell::default();
                grid_get_cell(grid, x, y, &mut cell);
                cell.character
                    .first_byte()
            };
            assert_eq!(history_cell(0, 0), b'a');
            assert_eq!(history_cell(1, 2), b'c');
            assert!((0..4).all(|y| (0..4).all(|x| character(grid, x, y) == b' ')));
            grid_destroy(grid);
        }
    }

    #[test]
    fn clear_history_of_a_blank_screen_only_clears_it() {
        unsafe {
            let grid = grid_create(4, 2, 100);
            grid_view_clear_history(grid, Colour::Default);
            assert_eq!((*grid).history_size, 0);
            grid_destroy(grid);
        }
    }
}
