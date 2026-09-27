//! The grid as the screen sees it: rows count from the top of the visible
//! area rather than from the oldest history line, and scrolling or clearing
//! the whole screen feeds the history.
//!
//! Scroll-region clear counts can wrap when the kept part exceeds the requested count.
use crate::terminal::colour::Colour;
use crate::terminal::grid::{
    Cell, Grid, GridFlags, grid_clear, grid_collect_history, grid_get_cell, grid_move_cells, grid_move_lines,
    grid_scroll_history, grid_scroll_history_region, grid_set_cell, grid_set_cells, grid_set_padding,
    grid_string_cells,
};
use std::ptr;

/// The grid row holding screen row `y`.
#[inline]
unsafe fn grid_row(grid: *mut Grid, y: u32) -> u32 {
    // A cursor row from screen_write can be UINT_MAX; C adds history modulo u32.
    (*grid)
        .history_size
        .wrapping_add(y)
}

pub unsafe fn grid_view_get_cell(grid: *mut Grid, x: u32, y: u32, cell: *mut Cell) {
    grid_get_cell(grid, x, grid_row(grid, y), cell);
}

pub unsafe fn grid_view_set_cell(grid: *mut Grid, x: u32, y: u32, cell: *const Cell) {
    grid_set_cell(grid, x, grid_row(grid, y), cell);
}

pub unsafe fn grid_view_set_padding(grid: *mut Grid, x: u32, y: u32, background: Colour) {
    grid_set_padding(grid, x, grid_row(grid, y), background);
}

/// Writes `length` single-byte characters from `bytes` in `cell`'s style.
pub unsafe fn grid_view_set_cells(
    grid: *mut Grid,
    x: u32,
    y: u32,
    cell: *const Cell,
    bytes: *const ::core::ffi::c_char,
    length: usize,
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

pub unsafe fn grid_view_clear(grid: *mut Grid, x: u32, y: u32, width: u32, height: u32, background: Colour) {
    grid_clear(grid, x, grid_row(grid, y), width, height, background);
}

/// Scrolls rows `upper..=lower` up one line. With history on, the line
/// leaving the top goes into history.
pub unsafe fn grid_view_scroll_region_up(grid: *mut Grid, upper: u32, lower: u32, background: Colour) {
    if !(*grid)
        .flags
        .contains(GridFlags::HISTORY)
    {
        let upper = grid_row(grid, upper);
        let lower = grid_row(grid, lower);
        grid_move_lines(grid, upper, upper + 1, lower - upper, background);
        return;
    }

    // Collecting may drop history lines, so rows are converted afterwards.
    grid_collect_history(grid, 0);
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
pub unsafe fn grid_view_scroll_region_down(grid: *mut Grid, upper: u32, lower: u32, background: Colour) {
    let upper = grid_row(grid, upper);
    let lower = grid_row(grid, lower);
    grid_move_lines(grid, upper + 1, upper, lower - upper, background);
}

/// Inserts `count` blank lines at row `y`, pushing the lines below down and
/// off the bottom of the screen.
pub unsafe fn grid_view_insert_lines(grid: *mut Grid, y: u32, count: u32, background: Colour) {
    let y = grid_row(grid, y);
    let screen_end = grid_row(grid, (*grid).height);
    grid_move_lines(grid, y + count, y, screen_end - y - count, background);
}

/// Like [`grid_view_insert_lines`] inside a scroll region ending at `lower`.
pub unsafe fn grid_view_insert_lines_region(
    grid: *mut Grid,
    lower: u32,
    y: u32,
    count: u32,
    background: Colour,
) {
    let lower = grid_row(grid, lower);
    let y = grid_row(grid, y);
    let region_end = lower + 1;
    let kept = region_end - y - count;
    grid_move_lines(grid, region_end - kept, y, kept, background);
    // When kept > count, C's wrapped clear count leaves the loop empty but unmarks the preceding line.
    grid_clear(grid, 0, y + kept, (*grid).width, count.wrapping_sub(kept), background);
}

/// Deletes `count` lines at row `y`, pulling the lines below up and clearing
/// the bottom of the screen.
pub unsafe fn grid_view_delete_lines(grid: *mut Grid, y: u32, count: u32, background: Colour) {
    let y = grid_row(grid, y);
    let screen_end = grid_row(grid, (*grid).height);
    grid_move_lines(grid, y, y + count, screen_end - y - count, background);
    grid_clear(grid, 0, screen_end - count, (*grid).width, count, background);
}

/// Like [`grid_view_delete_lines`] inside a scroll region ending at `lower`.
pub unsafe fn grid_view_delete_lines_region(
    grid: *mut Grid,
    lower: u32,
    y: u32,
    count: u32,
    background: Colour,
) {
    let lower = grid_row(grid, lower);
    let y = grid_row(grid, y);
    let region_end = lower + 1;
    let kept = region_end - y - count;
    grid_move_lines(grid, y, y + count, kept, background);
    // When kept > count, C's wrapped clear count leaves the loop empty but unmarks the preceding line.
    grid_clear(grid, 0, y + kept, (*grid).width, count.wrapping_sub(kept), background);
}

/// Inserts `count` blank cells at `x`, pushing the rest of the row right.
pub unsafe fn grid_view_insert_cells(grid: *mut Grid, x: u32, y: u32, count: u32, background: Colour) {
    let y = grid_row(grid, y);
    let width = (*grid).width;
    if x >= width - 1 {
        grid_clear(grid, x, y, 1, 1, background);
        return;
    }
    grid_move_cells(grid, x + count, x, y, width - x - count, background);
}

/// Deletes `count` cells at `x`, pulling the rest of the row left.
pub unsafe fn grid_view_delete_cells(grid: *mut Grid, x: u32, y: u32, count: u32, background: Colour) {
    let y = grid_row(grid, y);
    let width = (*grid).width;
    grid_move_cells(grid, x, x + count, y, width - x - count, background);
    grid_clear(grid, width - count, y, count, 1, background);
}

/// The text of `count` cells from (`x`, `y`) without escape sequences.
pub unsafe fn grid_view_string_cells(grid: *mut Grid, x: u32, y: u32, count: u32) -> *mut ::core::ffi::c_char {
    grid_string_cells(grid, x, grid_row(grid, y), count, ptr::null_mut(), 0, ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::grid::{LineFlags, grid_create, grid_default_cell, grid_destroy};
    use crate::terminal::utf8::Utf8Char;

    unsafe fn put(grid: *mut Grid, x: u32, y: u32, byte: u8) {
        let mut cell = grid_default_cell;
        cell.character = Utf8Char::from_byte(byte);
        grid_view_set_cell(grid, x, y, &cell);
    }

    unsafe fn character(grid: *mut Grid, x: u32, y: u32) -> u8 {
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

    #[test]
    fn region_clear_with_underflowed_count_only_unmarks_preceding_wrap() {
        unsafe {
            let grid = grid_create(4, 5, 0);
            for (y, byte) in b"abcde"
                .iter()
                .enumerate()
            {
                put(grid, 0, y as u32, *byte);
            }
            (*grid)
                .line_mut(4)
                .flags
                .insert(LineFlags::WRAPPED);
            grid_view_delete_lines_region(grid, 4, 0, 1, Colour::Default);
            assert!(
                !(*grid)
                    .line(3)
                    .flags
                    .contains(LineFlags::WRAPPED)
            );
            assert_eq!(character(grid, 0, 0), b'b');
            assert_eq!(character(grid, 0, 3), b'e');
            assert_eq!(character(grid, 0, 4), b' ');
            grid_destroy(grid);
        }
    }
}
