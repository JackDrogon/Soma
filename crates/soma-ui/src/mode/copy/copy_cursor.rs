use bstr::BStr;
use soma_emulator::grid::grid::Grid;
use soma_emulator::grid::grid_reader::GridReader;
use soma_emulator::grid::line::LineFlags;
use soma_kernel::geometry::Point;
use soma_kernel::option_choices::ModeKeys;

use super::copy_mode_state::CopyModeState;
use super::copy_render_state::{
    window_copy_cursor_line_active, window_copy_redraw_lines_ctx, window_copy_redraw_screen_ctx,
};
use super::copy_view::write_pane;
use super::interaction::CopyRecentreTarget;
use crate::mode::mode_ctx::ModeCtx;

/// A character, logical-line or word motion to evaluate against the backing grid.
/// Word separators are borrowed only for evaluation; this value neither owns state nor applies movement.
#[derive(Clone, Copy, Debug)]
pub enum CopyMotion<'a> {
    /// Moves to the preceding character, crossing row boundaries when permitted.
    Left,
    /// Moves to the following character using the requested row-end policy.
    Right {
        /// Allow traversal of the full row for rectangular selection rather than stopping at used text.
        all: bool,
    },
    /// Moves to the beginning of the logical line, including wrapped continuations.
    LineStart,
    /// Moves to the logical line's end using selection and key-mode limits.
    LineEnd,
    /// Moves backward to the line's first non-whitespace character.
    Indentation,
    /// Finds the next word boundary using the supplied separator bytes.
    NextWord(&'a BStr),
    /// Finds the next word end using the supplied separators and Vi or Emacs endpoint rules.
    NextWordEnd(&'a BStr),
    /// Finds the preceding word boundary with an explicit starting-word policy.
    PreviousWord {
        /// Byte set used to distinguish word boundaries during the scan.
        separators: &'a BStr,
        /// Treat the cursor as already in a word when choosing the preceding boundary.
        already: bool,
    },
}

/// A computed cursor destination and the scrolling/redraw work needed to make it visible.
/// Mirrors the decisions in `window_copy_acquire_cursor_up()` and `window_copy_acquire_cursor_down()`;
/// callers scroll first, then install the viewport-relative cursor and synchronize selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyCursorMove {
    /// Destination column in backing-grid cells, before any line-number gutter is added.
    pub column: u32,
    /// Viewport-relative row after the requested scrolling has been applied.
    pub row: u32,
    /// Whether required scrolling moves toward earlier backing rows rather than newer ones.
    pub upward: bool,
    /// Number of single-row scroll steps required before installing the destination.
    pub scroll_count: u32,
    /// First viewport row to repaint if selection synchronization requires it.
    pub redraw_start: u32,
    /// Number of viewport rows to repaint starting at `redraw_start`.
    pub redraw_count: u32,
}

/// A vertical step's required action: scroll at an edge or apply a viewport-relative cursor destination.
/// Evaluation may restore the preferred column for scrolling, but the caller performs rendering and selection work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyVerticalMove {
    /// The move reaches a viewport edge and requires scrolling before cursor placement.
    Scroll,
    /// Installs the given column and viewport-relative row without scrolling.
    Cursor(u32, u32),
}

/// Cursor and display facts returned after a pure cursor update, before any output or style evaluation.
pub(super) struct CopyCursorUpdate {
    pub previous: (u32, u32),
    pub position: Point,
    pub screen_width: u32,
    pub visible_column: u32,
    pub line_numbers_active: bool,
    pub line_number_width: u32,
    pub selection_active: bool,
    pub line_selection_active: bool,
}

/// The viewport-relative cursor, history offset and preferred column retained across vertical moves.
/// Mirrors `cx`, `cy`, `oy`, `lastcx` and `lastsx` in `struct window_copy_mode_data`.
/// With a valid viewport, the absolute row is history size minus offset plus the visible row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CopyCursor {
    position: Point,
    /// Rows scrolled back from the live screen; zero selects the newest viewport.
    history_offset: u32,
    last_column: u32,
    last_width: u32,
}

impl CopyCursor {
    /// Cursor cell relative to the current viewport; the column may be the position after the row.
    pub(crate) fn position(&self) -> Point {
        self.position
    }

    /// Mutably borrow viewport coordinates; the caller must maintain grid bounds and synchronize selection.
    pub fn position_mut(&mut self) -> &mut Point {
        &mut self.position
    }

    /// Number of rows scrolled back from live output; zero is the newest viewport.
    pub(crate) fn history_offset(&self) -> u32 {
        self.history_offset
    }

    /// Set the viewport's history offset without moving or validating the cursor.
    /// The caller supplies an offset consistent with its backing grid and handles selection/redraw.
    pub(super) fn scroll_to_offset(&mut self, offset: u32) {
        self.history_offset = offset;
    }

    /// Restore a previously captured cursor and history offset together, without drawing or clamping.
    /// The caller is responsible for their relationship to the backing grid.
    pub fn restore_view(&mut self, position: Point, offset: u32) {
        self.position = position;
        self.history_offset = offset;
    }

    /// Preferred column and the text width when remembered, used to recover after shorter vertical rows.
    pub(super) fn desired_column(&self) -> (u32, u32) {
        (self.last_column, self.last_width)
    }

    /// Remember the preferred column and row width only when the cursor is not at the current line end.
    /// Keeping the previous pair at line end lets vertical moves recover a column after a short line.
    /// State portion of `window_copy_cursor_up()` and `window_copy_cursor_down()`.
    pub(super) fn remember_column(&mut self, line_length: u32) {
        if self
            .position
            .x
            != line_length
        {
            self.last_column = self
                .position
                .x;
            self.last_width = line_length;
        }
    }

    /// Capture a non-line-end column if needed, then restore the preferred column before scrolling.
    /// Requires a history offset valid for `grid`; the new row's line-end clamp is decided after scrolling.
    pub(super) fn restore_column(&mut self, grid: &Grid) {
        self.remember_column(
            grid.line_length(
                self.visible_row(
                    grid,
                    self.position
                        .y,
                ),
            ),
        );
        self.position
            .x = self.last_column;
    }

    /// Translate a viewport-relative row to an absolute backing-grid row without changing state.
    /// Requires `history_offset` not to exceed the grid's history size.
    pub(super) fn visible_row(&self, grid: &Grid, row: u32) -> u32 {
        grid.history_size() - self.history_offset + row
    }

    /// Move to an absolute grid position, scrolling only when it falls outside the current viewport.
    /// Requires a valid target row and nonempty display; uses a quarter-height margin where possible.
    /// Returns whether the history offset changed; selection and drawing are left to the caller.
    /// State portion of `window_copy_scroll_to()`.
    pub(super) fn scroll_to(&mut self, grid: &Grid, x: u32, y: u32) -> bool {
        let old_scroll = self.history_offset;
        self.position
            .x = x;
        let view_top = grid.history_size() - self.history_offset;
        if y >= view_top && y < view_top + grid.height() {
            self.position
                .y = y - view_top;
            return false;
        }

        let gap = grid.height() / 4;
        let offset = if y < grid.height() {
            self.position
                .y = y;
            0
        } else if y > grid.history_size() + grid.height() - gap {
            self.position
                .y = y - grid.history_size();
            grid.history_size()
        } else {
            let offset = y + gap - grid.height();
            self.position
                .y = y - offset;
            offset
        };
        self.history_offset = grid.history_size() - offset;
        self.history_offset != old_scroll
    }

    /// Compute the next word-end position in absolute grid coordinates without moving the stored cursor.
    /// Requires a valid viewport; Vi steps off a non-whitespace cell before scanning and backs onto the last
    /// character, whereas Emacs retains the reader's endpoint. Port of `window_copy_cursor_next_word_end_pos()`.
    pub(super) fn next_word_end_position(&self, grid: &Grid, separators: &BStr, vi_mode: bool) -> (u32, u32) {
        let absolute_y = self.visible_row(
            grid,
            self.position
                .y,
        );
        let mut reader = GridReader::new(
            grid,
            self.position
                .x,
            absolute_y,
        );
        if vi_mode {
            if reader.in_set(GridReader::WHITESPACE) == 0 {
                reader.cursor_right(false, false, false);
            }
            reader.cursor_next_word_end(separators);
            reader.cursor_left(true);
        } else {
            reader.cursor_next_word_end(separators);
        }
        reader.cursor()
    }

    /// Compute the previous word boundary in absolute grid coordinates without mutating state.
    /// Requires a valid viewport; `already` controls the starting-word treatment and `stop_at_end_of_line`
    /// preserves Emacs line-end stopping. Port of `window_copy_cursor_previous_word_pos()`.
    pub(super) fn previous_word_position(
        &self,
        grid: &Grid,
        separators: &BStr,
        already: bool,
        stop_at_end_of_line: bool,
    ) -> (u32, u32) {
        let absolute_y = self.visible_row(
            grid,
            self.position
                .y,
        );
        let mut reader = GridReader::new(
            grid,
            self.position
                .x,
            absolute_y,
        );
        reader.cursor_previous_word(separators, already, stop_at_end_of_line);
        reader.cursor()
    }

    /// Choose the largest cursor column on an absolute row under the current key-mode rule.
    /// Emacs or `allow_one_more` permits the position after used text; Vi otherwise stops on its last character.
    /// Port of `window_copy_cursor_limit()`.
    pub(super) fn limit(grid: &Grid, row: u32, allow_one_more: bool, vi_mode: bool) -> u32 {
        if allow_one_more || !vi_mode {
            grid.line_length(row)
        } else {
            grid.line_limit(row)
        }
    }

    /// Evaluate a logical-grid motion and return the viewport acquisition work without modifying state.
    /// Requires the cursor and history offset to describe this grid; wrapped rows and character padding
    /// are handled by the grid reader. Vi endpoint limits do not constrain rectangular line-end motion.
    /// Contains the movement portions of tmux's `window_copy_cursor_*()` character, line and word routines.
    pub(super) fn cursor_motion(
        &self,
        grid: &Grid,
        motion: CopyMotion<'_>,
        vi_mode: bool,
        has_rectangle_selection: bool,
    ) -> CopyCursorMove {
        let mut reader = GridReader::new(
            grid,
            self.position
                .x,
            self.visible_row(
                grid,
                self.position
                    .y,
            ),
        );
        let upward = match motion {
            CopyMotion::Left => {
                reader.cursor_left(true);
                true
            }
            CopyMotion::Right {
                all,
            } => {
                reader.cursor_right(true, all, !vi_mode);
                false
            }
            CopyMotion::LineStart => {
                reader.cursor_start_of_line(true);
                true
            }
            CopyMotion::LineEnd => {
                reader.cursor_end_of_line(true, has_rectangle_selection);
                let (column, row) = reader.cursor();
                let column = if has_rectangle_selection {
                    column
                } else {
                    Self::limit(grid, row, false, vi_mode)
                };
                return self.acquire_cursor(grid, column, row, false);
            }
            CopyMotion::Indentation => {
                reader.cursor_back_to_indentation();
                true
            }
            CopyMotion::NextWord(separators) => {
                reader.cursor_next_word(separators);
                false
            }
            CopyMotion::NextWordEnd(separators) => {
                let (column, row) = self.next_word_end_position(grid, separators, vi_mode);
                return self.acquire_cursor(grid, column, row, false);
            }
            CopyMotion::PreviousWord {
                separators,
                already,
            } => {
                let (column, row) = self.previous_word_position(grid, separators, already, !vi_mode);
                return self.acquire_cursor(grid, column, row, true);
            }
        };
        let (column, row) = reader.cursor();
        self.acquire_cursor(grid, column, row, upward)
    }

    /// Turn an absolute destination into a viewport cursor, required scroll count and selection repaint range.
    /// `upward` must agree with the destination's direction from the current cursor; no state is changed.
    /// Port of `window_copy_acquire_cursor_up()` and `window_copy_acquire_cursor_down()`.
    pub(super) fn acquire_cursor(&self, grid: &Grid, column: u32, row: u32, upward: bool) -> CopyCursorMove {
        let view_top = grid.history_size() - self.history_offset;
        let (row, scroll_count, redraw_start, redraw_count) = if upward {
            if row < view_top {
                let scroll = view_top - row;
                (
                    0,
                    scroll,
                    0,
                    (self
                        .position
                        .y
                        + scroll
                        + 1)
                    .min(grid.height()),
                )
            } else {
                let row = row - view_top;
                (
                    row,
                    0,
                    row,
                    self.position
                        .y
                        - row
                        + 1,
                )
            }
        } else {
            let row = row - view_top;
            // The copied backing grid can have zero rows after trimming trailing blanks.
            let last_row = grid
                .height()
                .wrapping_sub(1);
            if row > last_row {
                let scroll = row - last_row;
                let start = self
                    .position
                    .y
                    .saturating_sub(scroll);
                (last_row, scroll, start, grid.height() - start)
            } else {
                (
                    row,
                    0,
                    self.position
                        .y,
                    row - self
                        .position
                        .y
                        + 1,
                )
            }
        };
        CopyCursorMove {
            column,
            row,
            upward,
            scroll_count,
            redraw_start,
            redraw_count,
        }
    }

    /// Store a viewport-relative cursor, clamping its column only for visible nonrectangular rows.
    /// Returns the previous cursor pair for drawing decisions; the caller supplies the display height
    /// and performs selection and TTY updates. State portion of `window_copy_update_cursor()`.
    pub(super) fn update_cursor(
        &mut self,
        grid: &Grid,
        mut column: u32,
        row: u32,
        vi_mode: bool,
        rectangle: bool,
        height: u32,
    ) -> (u32, u32) {
        if !rectangle && row < height {
            column = column.min(Self::limit(grid, self.visible_row(grid, row), false, vi_mode));
        }
        let previous = (
            self.position
                .x,
            self.position
                .y,
        );
        self.position
            .x = column;
        self.position
            .y = row;
        previous
    }

    /// Compute a one-row cursor compensation for scroll-only Vi motion without changing state.
    /// Requires a positive display height; returns `None` when the compensating step would cross its edge.
    /// Cursor-compensation portion of `window_copy_cursor_up()` and `window_copy_cursor_down()`.
    pub(super) fn scroll_cursor(&self, upward: bool, height: u32) -> Option<(u32, u32)> {
        if upward
            && self
                .position
                .y
                < height - 1
        {
            Some((
                self.position
                    .x,
                self.position
                    .y
                    + 1,
            ))
        } else if !upward
            && self
                .position
                .y
                > 0
        {
            Some((
                self.position
                    .x,
                self.position
                    .y
                    - 1,
            ))
        } else {
            None
        }
    }

    /// Decide between scrolling and a one-row cursor move after the preferred column has been prepared.
    /// Requires a positive display height; scrolling restores the preferred column unless selection is
    /// rectangular. Cursor results are not stored here. State portion of `window_copy_cursor_up()` and
    /// `window_copy_cursor_down()`.
    pub(super) fn vertical_move(
        &mut self,
        upward: bool,
        scroll_only: bool,
        has_rectangle_selection: bool,
        height: u32,
    ) -> CopyVerticalMove {
        let at_edge = if upward {
            self.position
                .y
                == 0
        } else {
            self.position
                .y
                == height - 1
        };
        let column = if has_rectangle_selection {
            self.position
                .x
        } else {
            self.last_column
        };
        if scroll_only || at_edge {
            self.position
                .x = column;
            CopyVerticalMove::Scroll
        } else {
            CopyVerticalMove::Cursor(
                column,
                if upward {
                    self.position
                        .y
                        - 1
                } else {
                    self.position
                        .y
                        + 1
                },
            )
        }
    }

    /// Compute the affected viewport row range after a vertical step has updated the cursor.
    /// Requires a positive display height; downward motion at row zero returns `None`, while upward
    /// motion at the bottom needs only one row. Does not redraw or mutate state.
    pub(super) fn vertical_redraw(&self, upward: bool, height: u32) -> Option<(u32, u32)> {
        if upward {
            Some((
                self.position
                    .y,
                if self
                    .position
                    .y
                    == height - 1
                {
                    1
                } else {
                    2
                },
            ))
        } else if self
            .position
            .y
            > 0
        {
            Some((
                self.position
                    .y
                    - 1,
                2,
            ))
        } else {
            None
        }
    }

    /// Propose a line-end correction after vertical movement when the old width or new line requires it.
    /// Requires a valid grid viewport; `None` means the stored column can be retained. The caller applies
    /// any correction only for nonrectangular selection and then updates drawing.
    pub(super) fn vertical_correction(&self, grid: &Grid) -> Option<(u32, u32)> {
        let line_length = grid.line_length(
            self.visible_row(
                grid,
                self.position
                    .y,
            ),
        );
        (self
            .position
            .x
            >= self.last_width
            && self
                .position
                .x
                != line_length
            || self
                .position
                .x
                > line_length)
            .then_some((
                line_length,
                self.position
                    .y,
            ))
    }

    /// Move to column zero on the requested top/middle/bottom visible row without scrolling or drawing.
    /// Requires a positive display height; the caller updates selection and requests a redraw.
    pub(super) fn move_to_visible_line(&mut self, target: CopyRecentreTarget, height: u32) {
        self.position
            .x = 0;
        let last_row = height - 1;
        self.position
            .y = match target {
            CopyRecentreTarget::Top => 0,
            CopyRecentreTarget::Middle => last_row / 2,
            CopyRecentreTarget::Bottom => last_row,
        };
    }

    /// Move to the oldest backing row or the newest viewport's last row and return the previous offset.
    /// Requires a positive display height; bottom motion respects the Vi line-end limit.
    /// State portion of `window_copy_cmd_history_top()` and `window_copy_cmd_history_bottom()`.
    pub(super) fn move_to_history_edge(&mut self, grid: &Grid, top: bool, vi_mode: bool, height: u32) -> u32 {
        let old_scroll = self.history_offset;
        self.move_to_visible_line(
            if top {
                CopyRecentreTarget::Top
            } else {
                CopyRecentreTarget::Bottom
            },
            height,
        );
        if top {
            self.history_offset = grid.history_size();
        } else {
            self.position
                .x = Self::limit(
                grid,
                grid.history_size()
                    + self
                        .position
                        .y,
                false,
                vi_mode,
            );
            self.history_offset = 0;
        }
        old_scroll
    }

    /// Restore the same absolute cursor row after recenter scrolling has changed the history offset.
    /// `old_row` and `old_scroll` must be captured before that scroll; no drawing or selection work is done.
    /// State portion of `window_copy_cmd_recentre_top_bottom()`.
    pub(super) fn restore_recentred_cursor(&mut self, old_row: u32, old_scroll: u32) {
        self.position
            .y = if self.history_offset >= old_scroll {
            old_row + (self.history_offset - old_scroll)
        } else {
            old_row - (old_scroll - self.history_offset)
        };
    }

    /// Find a paragraph boundary by skipping empty rows and then nonempty rows in the requested direction.
    /// Requires a valid viewport and positive height; returns an absolute row with column zero backward
    /// or that row's line end forward. Port of `window_copy_previous_paragraph()` and `window_copy_next_paragraph()`.
    pub(super) fn paragraph_position(&self, grid: &Grid, forward: bool, height: u32) -> (u32, u32) {
        let mut row = self.visible_row(
            grid,
            self.position
                .y,
        );
        if !forward {
            while row > 0 && grid.line_length(row) == 0 {
                row -= 1;
            }
            while row > 0 && grid.line_length(row) > 0 {
                row -= 1;
            }
            return (0, row);
        }
        let last_row = grid.history_size() + height - 1;
        while row < last_row && grid.line_length(row) == 0 {
            row += 1;
        }
        while row < last_row && grid.line_length(row) > 0 {
            row += 1;
        }
        (grid.line_length(row), row)
    }

    /// Set the history offset from a goto-line number without changing the visible cursor.
    /// Absolute input is one-based and clamped to history plus its first live row; relative input is an
    /// offset, with negative/out-of-range values selecting oldest history. State portion of `window_copy_goto_line()`.
    pub(super) fn goto_line(&mut self, grid: &Grid, line: i32, absolute: bool) {
        let history_size = grid.history_size();
        self.history_offset = if absolute {
            let line = if line <= 0 {
                1
            } else {
                (line as u32).min(history_size + 1)
            };
            history_size - (line - 1)
        } else if line < 0 || line as u32 > history_size {
            history_size
        } else {
            line as u32
        };
    }

    /// Move to the next/previous shell prompt or output-start row, excluding the current row.
    /// Uses absolute grid flags, sets column zero and adjusts the viewport on success; returns `false`
    /// without mutation when no row matches. Port of `window_copy_cursor_prompt()`.
    pub(super) fn move_to_prompt(&mut self, grid: &Grid, forward: bool, start_output: bool) -> bool {
        let flag = if start_output {
            LineFlags::START_OUTPUT
        } else {
            LineFlags::START_PROMPT
        };
        let row = self.visible_row(
            grid,
            self.position
                .y,
        );
        let matched = if forward {
            // Copy-mode -s can trim every visible blank line, leaving no final row.
            let last_row = (grid.history_size() + grid.height()).wrapping_sub(1);
            if row >= last_row {
                return false;
            }
            (row + 1..=last_row).find(|&row| {
                grid.line(row)
                    .flags()
                    .contains(flag)
            })
        } else {
            (0..row)
                .rev()
                .find(|&row| {
                    grid.line(row)
                        .flags()
                        .contains(flag)
                })
        };
        let Some(row) = matched else { return false };
        self.position
            .x = 0;
        if row > grid.history_size() {
            self.position
                .y = row - grid.history_size();
            self.history_offset = 0;
        } else {
            self.position
                .y = 0;
            self.history_offset = grid.history_size() - row;
        }
        true
    }
}

/// Apply a viewport-relative cursor with key-mode limits, then render its gutter-adjusted position.
/// Requires live initialized copy state and a window; selection, line numbers, cursor-line styling and
/// the column-after-screen sentinel determine whether to move the TTY cursor or repaint rows/full screen.
/// State borrows end before writer callbacks. Port of `window_copy_update_cursor()`.
pub fn window_copy_update_cursor_ctx(context: &mut ModeCtx<'_>, cursor_x: u32, cursor_y: u32) {
    // Step 1: clamp and snapshot the new position before releasing state for writer callbacks.
    let owner = context.window_owner();
    let input = context.input();
    let vi_mode = ModeKeys::from(
        input
            .options(owner)
            .number(b"mode-keys"),
    ) == ModeKeys::Vi;
    let state = context.state::<CopyModeState>();
    let CopyCursorUpdate {
        previous: (old_cursor_x, old_cursor_y),
        screen_width,
        position,
        visible_column: visible_cursor_x,
        line_numbers_active,
        line_number_width,
        selection_active,
        line_selection_active,
    } = {
        let mut data = state.borrow_mut();
        data.prepare_cursor_update(cursor_x, cursor_y, vi_mode, input.options(owner))
    };

    // Step 2: a numbered gutter may shift content, so repaint before considering a cursor-only write.
    if line_numbers_active {
        if selection_active || line_selection_active || old_cursor_y != position.y {
            window_copy_redraw_screen_ctx(context);
            return;
        }
        let content_width = if line_number_width >= screen_width {
            1
        } else {
            screen_width - line_number_width
        };
        if old_cursor_x >= content_width || position.x >= content_width {
            window_copy_redraw_screen_ctx(context);
            return;
        }
        write_pane(context, |_, writer| {
            writer.cursor_move(Some(visible_cursor_x), Some(position.y), false);
        });
        return;
    }

    // Step 3: repaint changed cursor-line/sentinel cells before emitting the ordinary TTY cursor move.
    if old_cursor_y != position.y && window_copy_cursor_line_active(input.options(owner)) {
        window_copy_redraw_lines_ctx(context, old_cursor_y, 1);
        window_copy_redraw_lines_ctx(context, position.y, 1);
        return;
    }
    if old_cursor_x == screen_width {
        window_copy_redraw_lines_ctx(context, old_cursor_y, 1);
    }
    if position.x == screen_width {
        window_copy_redraw_lines_ctx(context, position.y, 1);
        return;
    }
    write_pane(context, |_, writer| {
        writer.cursor_move(Some(visible_cursor_x), Some(position.y), false);
    });
}
#[cfg(test)]
mod tests {
    use bstr::ByteSlice;
    use soma_kernel::cell::Cell;
    use soma_text::utf8::utf8_char::Utf8Char;

    use super::super::interaction::CopyLineSelection;
    use super::super::test_fixtures;
    use super::super::test_fixtures::{history_grid, write_grid_cell, write_grid_text};
    use super::*;
    use crate::test_fixtures::standalone_grid;

    mod character_boundaries {
        use super::*;

        /// Given a double-width character, when moving right, then padding is skipped; moving left first
        /// backs off the current padding and then moves one column, matching the grid reader's ordering.
        #[test]
        fn wide_character_motion_skips_padding() {
            // Given
            let (_core, mut state) = test_fixtures::copy_state(6, 2);
            let mut grid = test_fixtures::text_grid(6, b"a  b  c     ");
            write_grid_cell(
                &mut grid,
                1,
                0,
                &Cell {
                    character: Utf8Char::from_parts("世".as_bytes(), 2),
                    ..Cell::default()
                },
            );
            state
                .cursor_mut()
                .position_mut()
                .x = 1;

            // When / Then
            let right = state.cursor_motion(
                &grid,
                CopyMotion::Right {
                    all: false,
                },
                false,
            );
            assert_eq!((right.column, right.row), (3, 0));
            state
                .cursor_mut()
                .position_mut()
                .x = 3;
            let left = state.cursor_motion(&grid, CopyMotion::Left, false);
            assert_eq!((left.column, left.row), (2, 0));
            state
                .cursor_mut()
                .position_mut()
                .x = 2;
            let left = state.cursor_motion(&grid, CopyMotion::Left, false);
            assert_eq!((left.column, left.row), (0, 0));
            state
                .cursor_mut()
                .position_mut()
                .x = 0;
            let left = state.cursor_motion(&grid, CopyMotion::Left, false);
            assert_eq!((left.column, left.row, left.scroll_count), (0, 0, 0));
        }
    }

    #[test]
    fn character_and_line_motions_keep_wrapped_history_coordinates() {
        let (_core, mut state) = test_fixtures::copy_state(6, 3);
        let mut grid = history_grid(6, 3, 2);
        write_grid_text(&mut grid, 1, b"  abcd");
        write_grid_text(&mut grid, 2, b"ef");
        grid.line_mut(1)
            .insert_flags(LineFlags::WRAPPED);
        state
            .cursor_mut()
            .position_mut()
            .x = 1;
        let movement = state.cursor_motion(&grid, CopyMotion::LineStart, false);
        assert_eq!((movement.column, movement.row, movement.scroll_count), (0, 0, 1));
        let movement = state.cursor_motion(&grid, CopyMotion::Indentation, false);
        assert_eq!((movement.column, movement.row, movement.scroll_count), (2, 0, 1));
        state
            .cursor_mut()
            .position_mut()
            .x = 0;
        let movement = state.cursor_motion(&grid, CopyMotion::Left, false);
        assert_eq!((movement.column, movement.row, movement.scroll_count), (6, 0, 1));
        let movement = state.cursor_motion(&grid, CopyMotion::LineEnd, true);
        assert_eq!((movement.column, movement.row), (1, 0));
        state
            .cursor_mut()
            .position_mut()
            .x = 1;
        let movement = state.cursor_motion(
            &grid,
            CopyMotion::Right {
                all: false,
            },
            true,
        );
        assert_eq!((movement.column, movement.row), (0, 1));
        let movement = state.cursor_motion(
            &grid,
            CopyMotion::Right {
                all: false,
            },
            false,
        );
        assert_eq!((movement.column, movement.row), (2, 0));
        let movement = state.cursor_motion(
            &grid,
            CopyMotion::Right {
                all: true,
            },
            true,
        );
        assert_eq!((movement.column, movement.row), (2, 0));
    }

    #[test]
    fn word_motions_preserve_separators_and_key_mode_endpoints() {
        let (_core, mut state) = test_fixtures::copy_state(12, 3);
        let mut grid = standalone_grid(12, 3, 0);
        write_grid_text(&mut grid, 0, b"foo,,bar baz");
        // A trailing tab survives `line_length` (only spaces are trimmed), so emacs keys stop at the line end.
        write_grid_text(&mut grid, 1, b"end\t");
        let separators = b",".as_bstr();
        for (motion, vi_mode, expected) in [
            (CopyMotion::NextWord(separators), false, (3, 0)),
            (CopyMotion::NextWord(b"".as_bstr()), false, (9, 0)),
            (CopyMotion::NextWordEnd(separators), false, (3, 0)),
            (CopyMotion::NextWordEnd(separators), true, (2, 0)),
        ] {
            let movement = state.cursor_motion(&grid, motion, vi_mode);
            assert_eq!((movement.column, movement.row), expected);
        }
        state
            .cursor_mut()
            .position_mut()
            .y = 2;
        let motion = CopyMotion::PreviousWord {
            separators,
            already: true,
        };
        let emacs = state.cursor_motion(&grid, motion, false);
        let vi = state.cursor_motion(&grid, motion, true);
        assert_eq!((emacs.column, emacs.row), (4, 1));
        assert_eq!((vi.column, vi.row), (0, 1));
    }

    #[test]
    fn cursor_acquisition_limits_scrolling_and_redraw_ranges() {
        let (_core, mut state) = test_fixtures::copy_state(8, 3);
        let grid = history_grid(8, 3, 4);
        state.scroll_to_offset(2);
        state
            .cursor_mut()
            .position_mut()
            .y = 1;
        assert_eq!(
            state.acquire_cursor(&grid, 3, 0, true),
            CopyCursorMove {
                column: 3,
                row: 0,
                upward: true,
                scroll_count: 2,
                redraw_start: 0,
                redraw_count: 3,
            }
        );
        assert_eq!(
            state.acquire_cursor(&grid, 3, 6, false),
            CopyCursorMove {
                column: 3,
                row: 2,
                upward: false,
                scroll_count: 2,
                redraw_start: 0,
                redraw_count: 3,
            }
        );
        let movement = state.acquire_cursor(&grid, 3, 4, false);
        assert_eq!((movement.row, movement.redraw_start, movement.redraw_count), (2, 1, 2));
    }

    #[test]
    fn cursor_update_clamps_except_for_rectangles_and_offscreen_rows() {
        let (_core, mut state) = test_fixtures::copy_state(8, 3);
        let mut grid = standalone_grid(8, 3, 0);
        write_grid_text(&mut grid, 1, b"abc");
        test_fixtures::install_backing(&mut state, &grid);
        assert_eq!(state.update_cursor(8, 1, true), (0, 0));
        assert_eq!(
            state
                .cursor()
                .position(),
            Point {
                x: 2,
                y: 1
            }
        );
        state.update_cursor(8, 1, false);
        assert_eq!(
            state
                .cursor()
                .position()
                .x,
            3
        );
        state
            .selection_mut()
            .mode_mut()
            .rectangle = true;
        state.update_cursor(8, 1, true);
        assert_eq!(
            state
                .cursor()
                .position()
                .x,
            8
        );
        state
            .selection_mut()
            .mode_mut()
            .rectangle = false;
        state.update_cursor(8, 3, true);
        assert_eq!(
            state
                .cursor()
                .position(),
            Point {
                x: 8,
                y: 3
            }
        );
    }

    #[test]
    fn vertical_motions_retain_desired_column_and_line_selection_rules() {
        let (_core, mut state) = test_fixtures::copy_state(8, 3);
        let mut grid = standalone_grid(8, 3, 0);
        write_grid_text(&mut grid, 0, b"abcd");
        write_grid_text(&mut grid, 1, b"x");
        test_fixtures::install_backing(&mut state, &grid);
        state
            .cursor_mut()
            .position_mut()
            .x = 3;
        assert_eq!(state.prepare_vertical_move(false), (false, false));
        assert_eq!(
            state
                .cursor()
                .desired_column(),
            (3, 4)
        );
        assert_eq!(state.vertical_move(false, false, false), CopyVerticalMove::Cursor(3, 1));
        state.update_cursor(3, 1, false);
        assert_eq!(state.vertical_correction(&grid), None);
        assert_eq!(state.scroll_cursor(true), Some((1, 2)));
        assert_eq!(state.vertical_redraw(false), Some((0, 2)));
        state
            .cursor_mut()
            .position_mut()
            .x = 4;
        assert_eq!(state.vertical_correction(&grid), Some((1, 1)));
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::LeftRight;
        state
            .selection_mut()
            .restore_endpoints(
                Point {
                    x: 0,
                    y: 1,
                },
                Point::default(),
            );
        assert!(state.should_swap_line_end(&grid, true));
        assert_eq!(state.line_selection_cursor(&grid), Some((1, 1)));
        state
            .selection_mut()
            .mode_mut()
            .rectangle = true;
        assert_eq!(state.line_selection_cursor(&grid), Some((8, 1)));
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::RightLeft;
        state
            .selection_mut()
            .restore_endpoints(
                Point {
                    x: 0,
                    y: 1,
                },
                Point {
                    x: 0,
                    y: 1,
                },
            );
        assert!(state.should_swap_line_end(&grid, false));
        assert_eq!(state.line_selection_cursor(&grid), Some((0, 1)));
        state
            .cursor_mut()
            .position_mut()
            .y = 2;
        state
            .cursor_mut()
            .position_mut()
            .x = 7;
        assert_eq!(state.vertical_move(false, false, true), CopyVerticalMove::Scroll);
        assert_eq!(
            state
                .cursor()
                .position()
                .x,
            7
        );
        state
            .cursor_mut()
            .position_mut()
            .y = 0;
        assert_eq!(state.vertical_move(true, true, false), CopyVerticalMove::Scroll);
        assert_eq!(
            state
                .cursor()
                .position()
                .x,
            3
        );
        assert_eq!(state.scroll_cursor(false), None);
        assert_eq!(state.vertical_redraw(false), None);
    }

    #[test]
    fn history_and_visible_line_motions_keep_vi_end_clamping() {
        let (_core, mut state) = test_fixtures::copy_state(8, 3);
        let mut grid = history_grid(8, 3, 2);
        write_grid_text(&mut grid, 4, b"abc");
        test_fixtures::install_backing(&mut state, &grid);
        state.scroll_to_offset(1);
        assert_eq!(state.move_to_history_edge(false, true), (1, None));
        assert_eq!(
            (
                state
                    .cursor()
                    .position()
                    .x,
                state
                    .cursor()
                    .position()
                    .y,
                state
                    .cursor()
                    .history_offset()
            ),
            (2, 2, 0)
        );
        state.move_to_history_edge(false, false);
        assert_eq!(
            state
                .cursor()
                .position()
                .x,
            3
        );
        state.move_to_history_edge(true, false);
        assert_eq!(
            (
                state
                    .cursor()
                    .position()
                    .x,
                state
                    .cursor()
                    .position()
                    .y,
                state
                    .cursor()
                    .history_offset()
            ),
            (0, 0, 2)
        );
        for (target, row) in
            [(CopyRecentreTarget::Bottom, 2), (CopyRecentreTarget::Middle, 1), (CopyRecentreTarget::Top, 0)]
        {
            state.move_to_visible_line(target);
            assert_eq!(
                (
                    state
                        .cursor()
                        .position()
                        .x,
                    state
                        .cursor()
                        .position()
                        .y,
                    state
                        .cursor()
                        .history_offset()
                ),
                (0, row, 2)
            );
        }
    }

    #[test]
    fn recentre_cycles_and_preserves_absolute_cursor_when_scroll_is_clamped() {
        let (_core, mut state) = test_fixtures::copy_state(8, 5);
        let grid = history_grid(8, 5, 10);
        test_fixtures::install_backing(&mut state, &grid);
        state.scroll_to_offset(4);
        state
            .cursor_mut()
            .position_mut()
            .y = 1;
        assert_eq!(state.recentre_scroll(), (false, 1));
        state.scroll_to_offset(5);
        state.restore_recentred_cursor(1, 4);
        assert_eq!(
            state
                .cursor()
                .position()
                .y,
            2
        );
        assert_eq!(state.recentre_scroll(), (true, 2));
        state.scroll_to_offset(3);
        state.restore_recentred_cursor(2, 5);
        assert_eq!(
            state
                .cursor()
                .position()
                .y,
            0
        );
        assert_eq!(state.recentre_scroll(), (false, 4));
        state.scroll_to_offset(5);
        state.restore_recentred_cursor(0, 3);
        assert_eq!(
            state
                .cursor()
                .position()
                .y,
            2
        );
        assert_eq!(state.recentre_scroll(), (false, 0));
        state
            .cursor_mut()
            .position_mut()
            .y = 3;
        assert_eq!(state.recentre_scroll(), (true, 1));
        assert_eq!(state.recentre_scroll(), (true, 3));
    }

    #[test]
    fn paragraph_and_prompt_positions_preserve_history_coordinates() {
        let (_core, mut state) = test_fixtures::copy_state(8, 4);
        let mut grid = history_grid(8, 4, 2);
        write_grid_cell(
            &mut grid,
            0,
            2,
            &Cell {
                character: Utf8Char::from_byte(b'x'),
                ..Cell::default()
            },
        );
        write_grid_cell(
            &mut grid,
            0,
            3,
            &Cell {
                character: Utf8Char::from_byte(b'y'),
                ..Cell::default()
            },
        );
        grid.line_mut(1)
            .insert_flags(LineFlags::START_PROMPT);
        grid.line_mut(5)
            .insert_flags(LineFlags::START_OUTPUT);
        assert_eq!(state.paragraph_position(&grid, false), (0, 1));
        assert_eq!(state.paragraph_position(&grid, true), (0, 4));
        test_fixtures::install_backing(&mut state, &grid);
        assert!(state.move_to_prompt(false, false));
        assert_eq!(
            (
                state
                    .cursor()
                    .position()
                    .x,
                state
                    .cursor()
                    .position()
                    .y,
                state
                    .cursor()
                    .history_offset()
            ),
            (0, 0, 1)
        );
        assert!(state.move_to_prompt(true, true));
        assert_eq!(
            (
                state
                    .cursor()
                    .position()
                    .x,
                state
                    .cursor()
                    .position()
                    .y,
                state
                    .cursor()
                    .history_offset()
            ),
            (0, 3, 0)
        );
        assert!(!state.move_to_prompt(true, true));
    }

    #[test]
    fn goto_line_clamps_absolute_and_relative_lines() {
        let grid = history_grid(8, 4, 2);
        let (_core, mut state) = test_fixtures::backed_state(&grid);
        for (line, absolute, expected) in
            [(-1, true, 2), (2, true, 1), (99, true, 0), (-1, false, 2), (1, false, 1)]
        {
            state.goto_line(line, absolute);
            assert_eq!(
                state
                    .cursor()
                    .history_offset(),
                expected
            );
        }
    }
}
