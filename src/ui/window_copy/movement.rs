use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) enum CopyMotion<'a> {
    Left,
    Right {
        all: bool,
    },
    LineStart,
    LineEnd,
    Indentation,
    NextWord(&'a BStr),
    NextWordEnd(&'a BStr),
    PreviousWord {
        separators: &'a BStr,
        already: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CopyCursorMove {
    pub(super) column: u32,
    pub(super) row: u32,
    pub(super) upward: bool,
    pub(super) scroll_count: u32,
    pub(super) redraw_start: u32,
    pub(super) redraw_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CopyVerticalMove {
    Scroll,
    Cursor(u32, u32),
}

/// The visible cursor, history offset and desired column retained across vertical moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct CopyCursor {
    position: Point,
    history_offset: u32,
    last_column: u32,
    last_width: u32,
}

impl CopyCursor {
    pub(super) fn position(&self) -> Point {
        self.position
    }

    pub(super) fn position_mut(&mut self) -> &mut Point {
        &mut self.position
    }

    pub(super) fn history_offset(&self) -> u32 {
        self.history_offset
    }

    pub(super) fn scroll_to_offset(&mut self, offset: u32) {
        self.history_offset = offset;
    }

    pub(super) fn restore_view(&mut self, position: Point, offset: u32) {
        self.position = position;
        self.history_offset = offset;
    }

    pub(super) fn desired_column(&self) -> (u32, u32) {
        (self.last_column, self.last_width)
    }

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

    pub(super) fn visible_row(&self, grid: &Grid, row: u32) -> u32 {
        grid.history_size() - self.history_offset + row
    }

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

    pub(super) fn limit(grid: &Grid, row: u32, allow_one_more: bool, vi_mode: bool) -> u32 {
        if allow_one_more || !vi_mode {
            grid.line_length(row)
        } else {
            grid.line_limit(row)
        }
    }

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

    pub(super) fn acquire_cursor(&self, grid: &Grid, column: u32, row: u32, upward: bool) -> CopyCursorMove {
        let view_top = grid.history_size() - self.history_offset;
        let (row, scroll_count, redraw_start, redraw_count) = if upward {
            if row < view_top {
                (0, view_top - row, 0, 1)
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
                (last_row, row - last_row, last_row, 1)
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

    pub(super) fn restore_recentred_cursor(&mut self, old_row: u32, old_scroll: u32) {
        self.position
            .y = if self.history_offset >= old_scroll {
            old_row + (self.history_offset - old_scroll)
        } else {
            old_row - (old_scroll - self.history_offset)
        };
    }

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

pub(super) fn window_copy_cmd_back_to_indentation(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_motion(CopyMotion::Indentation, false);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_bottom_line(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    {
        let mut state = command
            .state
            .borrow_mut();
        state.move_to_visible_line(CopyRecentreTarget::Bottom);
    }
    window_copy_update_selection_ctx(context, true, false);
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_cursor_down(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        window_copy_cursor_vertical(context, false, false);
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_cursor_down_and_cancel(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    let repeat_count = context.prefix();
    let old_row = command
        .state
        .borrow()
        .position()
        .y;
    for _ in 0..repeat_count {
        window_copy_cursor_vertical(context, false, false);
    }
    let state = command
        .state
        .borrow();
    if old_row
        == state
            .position()
            .y
        && state.history_offset() == 0
    {
        return CopyCommandAction::Cancel;
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_cursor_left(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        CopyCtx::new(context).copy_motion(CopyMotion::Left, false);
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_cursor_right(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        let rectangle_selection = {
            let state = command
                .state
                .borrow();
            state
                .screen()
                .selection()
                .is_some()
                && state
                    .selection()
                    .mode()
                    .rectangle
        };
        CopyCtx::new(context).copy_motion(
            CopyMotion::Right {
                all: rectangle_selection,
            },
            false,
        );
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_cursor_up(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        window_copy_cursor_vertical(context, true, false);
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_centre_vertical(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    let middle_row = context
        .core()
        .with_registry(|registry| {
            registry
                .pane(context.pane_key())
                .expect("mode pane is registered")
                .size()
                .height
                / 2
        });
    let cursor_x = command
        .state
        .borrow()
        .position()
        .x;
    window_copy_update_cursor_ctx(context, cursor_x, middle_row);
    window_copy_update_selection_ctx(context, true, false);
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_centre_horizontal(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    let middle_column = context
        .core()
        .with_registry(|registry| {
            registry
                .pane(context.pane_key())
                .expect("mode pane is registered")
                .size()
                .width
                / 2
        });
    let cursor_y = command
        .state
        .borrow()
        .position()
        .y;
    window_copy_update_cursor_ctx(context, middle_column, cursor_y);
    window_copy_update_selection_ctx(context, true, false);
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_end_of_line(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cursor_end_of_line(context);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_history_bottom(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_history_edge(false);
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_history_top(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_history_edge(true);
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_middle_line(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    {
        let mut state = command
            .state
            .borrow_mut();
        state.move_to_visible_line(CopyRecentreTarget::Middle);
    }
    window_copy_update_selection_ctx(context, true, false);
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_previous_matching_bracket(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut prefix = context.prefix();
    while prefix != 0 {
        let movement = {
            let data = cs
                .state
                .borrow();
            let backing = data.backing();
            data.previous_matching_bracket(backing.grid())
        };
        match movement {
            MatchingBracketMove::Position(column, row) => window_copy_scroll_to_ctx(context, column, row, 0),
            MatchingBracketMove::PreviousWord => {
                window_copy_cursor_previous_word(context, b"}])".as_bstr(), true)
            }
            MatchingBracketMove::None => {}
            MatchingBracketMove::NextWordEnd | MatchingBracketMove::ViClosing(_, _) => {
                unreachable!("previous bracket search returned a forward movement")
            }
        }
        prefix -= 1;
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_next_matching_bracket(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut prefix = context.prefix();
    while prefix != 0 {
        let movement = {
            let data = cs
                .state
                .borrow();
            let backing = data.backing();
            data.next_matching_bracket(backing.grid())
        };
        match movement {
            MatchingBracketMove::Position(column, row) => window_copy_scroll_to_ctx(context, column, row, 0),
            MatchingBracketMove::NextWordEnd => {
                window_copy_cursor_next_word_end(context, b"{[(".as_bstr(), false)
            }
            MatchingBracketMove::ViClosing(saved_column, saved_row) => {
                let (column, row) = {
                    let data = cs
                        .state
                        .borrow();
                    let backing = data.backing();
                    (
                        data.position()
                            .x,
                        data.visible_row(
                            backing.grid(),
                            data.position()
                                .y,
                        ),
                    )
                };
                window_copy_scroll_to_ctx(context, column, row, 0);
                window_copy_cmd_previous_matching_bracket(context, cs);
                let still_on_closing = {
                    let data = cs
                        .state
                        .borrow();
                    let backing = data.backing();
                    let grid = backing.grid();
                    let column = data
                        .position()
                        .x;
                    let row = data.visible_row(
                        grid,
                        data.position()
                            .y,
                    );
                    let cell = grid.cell(column, row);
                    cell.character
                        .len()
                        == 1
                        && !cell
                            .flags
                            .contains(CellFlags::PADDING)
                        && b"}])".contains(
                            &cell
                                .character
                                .first_byte(),
                        )
                };
                if still_on_closing {
                    window_copy_scroll_to_ctx(context, saved_column, saved_row, 0);
                }
                break;
            }
            MatchingBracketMove::None => {}
            MatchingBracketMove::PreviousWord => {
                unreachable!("next bracket search returned a backward movement")
            }
        }
        prefix -= 1;
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_next_paragraph(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        CopyCtx::new(context).copy_paragraph(true);
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_next_space(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        CopyCtx::new(context).copy_motion(CopyMotion::NextWord(b"".as_bstr()), false);
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_next_space_end(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        window_copy_cursor_next_word_end(context, b"".as_bstr(), false);
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_next_word(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    let repeat_count = context.prefix();
    let owner = OptionOwner::Session(
        command
            .session
            .expect("word motion has a session"),
    );
    let separators = option_string(context.core(), owner, b"word-separators");
    for _ in 0..repeat_count {
        CopyCtx::new(context).copy_motion(CopyMotion::NextWord(separators.as_bstr()), false);
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_next_word_end(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    let repeat_count = context.prefix();
    let owner = OptionOwner::Session(
        command
            .session
            .expect("word motion has a session"),
    );
    let separators = option_string(context.core(), owner, b"word-separators");
    for _ in 0..repeat_count {
        window_copy_cursor_next_word_end(context, separators.as_bstr(), false);
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_previous_paragraph(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        CopyCtx::new(context).copy_paragraph(false);
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_previous_space(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        window_copy_cursor_previous_word(context, b"".as_bstr(), true);
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_previous_word(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    let repeat_count = context.prefix();
    let owner = OptionOwner::Session(
        command
            .session
            .expect("word motion has a session"),
    );
    let separators = option_string(context.core(), owner, b"word-separators");
    for _ in 0..repeat_count {
        window_copy_cursor_previous_word(context, separators.as_bstr(), true);
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_start_of_line(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cursor_start_of_line(context);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_top_line(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    {
        let mut state = command
            .state
            .borrow_mut();
        state.move_to_visible_line(CopyRecentreTarget::Top);
    }
    window_copy_update_selection_ctx(context, true, false);
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_goto_line(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &command.wargs;
    let line = arguments
        .string(0)
        .expect("goto-line has one argument");
    if !line.is_empty() {
        CopyCtx::new(context).copy_goto_line(line);
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_next_prompt(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &command.wargs;
    CopyCtx::new(context).copy_prompt(true, arguments.flag_count(b'o') != 0);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_previous_prompt(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &command.wargs;
    CopyCtx::new(context).copy_prompt(false, arguments.flag_count(b'o') != 0);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_recentre_top_bottom(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    let (cursor_y, old_scroll, scroll_up, count) = {
        let mut data = command
            .state
            .borrow_mut();
        let (scroll_up, count) = data.recentre_scroll();
        (
            data.position()
                .y,
            data.history_offset(),
            scroll_up,
            count,
        )
    };
    if count != 0 {
        window_copy_scroll_lines(context, scroll_up, count);
    }
    command
        .state
        .borrow_mut()
        .restore_recentred_cursor(cursor_y, old_scroll);
    window_copy_update_selection_view_ctx(context, false, false);
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_scroll_to_ctx(context: &mut ModeCtx<'_>, column: u32, row: u32, no_redraw: i32) {
    let state = context.state::<CopyModeState>();
    let (scroll_changed, search_regex) = {
        let mut data = state.borrow_mut();
        let scroll_changed = data.scroll_to(column, row);
        let search_regex = if no_redraw == 0 {
            data.search()
                .rescan_regex()
        } else {
            None
        };
        (scroll_changed, search_regex)
    };
    if let Some(search_regex) = search_regex {
        window_copy_search_marks_ctx(context, None, search_regex, true);
        if !window_copy_mode_is_current(context) {
            return;
        }
    }
    window_copy_update_selection_ctx(context, true, false);
    if scroll_changed {
        context
            .core()
            .panes()
            .show_scrollbar(context.pane_key(), true);
    }
    if no_redraw == 0 {
        window_copy_redraw_screen_ctx(context);
    }
}

pub(super) fn window_copy_update_cursor_ctx(context: &mut ModeCtx<'_>, cursor_x: u32, cursor_y: u32) {
    let owner = context.window_owner();
    let core = context.core();
    let vi_mode = ModeKeys::from(option_number(core, owner, b"mode-keys")) == ModeKeys::Vi;
    let state = context.state::<CopyModeState>();
    let (
        old_cursor_x,
        old_cursor_y,
        screen_width,
        new_cursor_x,
        new_cursor_y,
        visible_cursor_x,
        line_numbers_active,
        line_number_width,
        selection_active,
        line_selection_active,
    ) = {
        let mut data = state.borrow_mut();
        let screen_width = data
            .screen()
            .grid()
            .width();
        let (old_cursor_x, old_cursor_y) = data.update_cursor(cursor_x, cursor_y, vi_mode);
        let backing_grid = data
            .backing()
            .grid();
        let line_numbers_active = data.line_numbers_active(core, owner);
        let line_number_width = data.line_number_width(backing_grid, core, owner);
        let visible_cursor_x = data.cursor_offset(
            backing_grid,
            core,
            owner,
            data.position()
                .x,
            screen_width,
        );
        (
            old_cursor_x,
            old_cursor_y,
            screen_width,
            data.position()
                .x,
            data.position()
                .y,
            visible_cursor_x,
            line_numbers_active,
            line_number_width,
            data.screen()
                .selection()
                .is_some(),
            data.selection()
                .mode()
                .line
                != CopyLineSelection::None,
        )
    };

    if line_numbers_active {
        if selection_active || line_selection_active || old_cursor_y != new_cursor_y {
            window_copy_redraw_screen_ctx(context);
            return;
        }
        let content_width = if line_number_width >= screen_width {
            1
        } else {
            screen_width - line_number_width
        };
        if old_cursor_x >= content_width || new_cursor_x >= content_width {
            window_copy_redraw_screen_ctx(context);
            return;
        }
        CopyCtx::new(context).write_pane(|_, writer| {
            writer.cursor_move(Some(visible_cursor_x), Some(new_cursor_y), false);
        });
        return;
    }

    if old_cursor_y != new_cursor_y && window_copy_cursor_line_active(core, owner) {
        window_copy_redraw_lines_ctx(context, old_cursor_y, 1);
        window_copy_redraw_lines_ctx(context, new_cursor_y, 1);
        return;
    }
    if old_cursor_x == screen_width {
        window_copy_redraw_lines_ctx(context, old_cursor_y, 1);
    }
    if new_cursor_x == screen_width {
        window_copy_redraw_lines_ctx(context, new_cursor_y, 1);
        return;
    }
    CopyCtx::new(context).write_pane(|_, writer| {
        writer.cursor_move(Some(visible_cursor_x), Some(new_cursor_y), false);
    });
}
pub(super) fn window_copy_cursor_start_of_line(context: &mut ModeCtx<'_>) {
    /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
    CopyCtx::new(context).copy_motion(CopyMotion::LineStart, false);
}
pub(super) fn window_copy_cursor_end_of_line(context: &mut ModeCtx<'_>) {
    /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
    CopyCtx::new(context).copy_motion(CopyMotion::LineEnd, false);
}

pub(super) fn window_copy_cursor_vertical(context: &mut ModeCtx<'_>, upward: bool, scroll_only: bool) {
    let vi_mode = {
        // SAFETY: the active mode keeps its pane and window live for these option reads.

        ModeKeys::from(option_number(context.core(), context.window_owner(), b"mode-keys")) == ModeKeys::Vi
    };
    let state = context.state::<CopyModeState>();
    let (has_rectangle_selection, swap_end) = {
        let mut data = state.borrow_mut();
        data.prepare_vertical_move(upward)
    };
    if swap_end {
        CopyCtx::new(context).copy_other_end();
    }

    if scroll_only && vi_mode {
        let cursor = state
            .borrow()
            .scroll_cursor(upward);
        if let Some((cursor_x, cursor_y)) = cursor {
            window_copy_update_cursor_ctx(context, cursor_x, cursor_y);
        }
    }

    let movement = state
        .borrow_mut()
        .vertical_move(upward, scroll_only, has_rectangle_selection);
    let needs_redraw = match movement {
        CopyVerticalMove::Scroll => {
            window_copy_scroll_lines(context, !upward, 1);
            scroll_only
        }
        CopyVerticalMove::Cursor(column, row) => {
            window_copy_update_cursor_ctx(context, column, row);
            window_copy_update_selection_ctx(context, true, false)
        }
    };
    if needs_redraw {
        let redraw = state
            .borrow()
            .vertical_redraw(upward);
        if let Some((start, count)) = redraw {
            window_copy_redraw_lines_ctx(context, start, count);
        }
    }

    if !has_rectangle_selection {
        let correction = {
            let data = state.borrow();
            // SAFETY: the mode owns the backing screen throughout this state borrow.
            let backing = data.backing();
            data.vertical_correction(backing.grid())
        };
        if let Some((cursor_x, cursor_y)) = correction {
            window_copy_update_cursor_ctx(context, cursor_x, cursor_y);
            if window_copy_update_selection_ctx(context, true, false) {
                let cursor_y = state
                    .borrow()
                    .position()
                    .y;
                window_copy_redraw_lines_ctx(context, cursor_y, 1);
            }
        }
    }
    let line_selection_cursor = {
        let data = state.borrow();
        // SAFETY: the mode owns the backing screen throughout this state borrow.
        let backing = data.backing();
        data.line_selection_cursor(backing.grid())
    };
    if let Some((cursor_x, cursor_y)) = line_selection_cursor {
        window_copy_update_cursor_ctx(context, cursor_x, cursor_y);
        if window_copy_update_selection_ctx(context, true, false) {
            let cursor_y = state
                .borrow()
                .position()
                .y;
            window_copy_redraw_lines_ctx(context, cursor_y, 1);
        }
    }
}
pub(super) fn window_copy_cursor_next_word_end(context: &mut ModeCtx<'_>, separators: &BStr, no_reset: bool) {
    /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
    CopyCtx::new(context).copy_motion(CopyMotion::NextWordEnd(separators), no_reset);
}
pub(super) fn window_copy_cursor_previous_word(context: &mut ModeCtx<'_>, separators: &BStr, already: bool) {
    /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
    CopyCtx::new(context).copy_motion(
        CopyMotion::PreviousWord {
            separators,
            already,
        },
        false,
    );
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::grid::test_support::standalone_grid;

    mod character_boundaries {
        use super::*;

        /// Given a double-width character, when moving right, then padding is skipped; moving left first
        /// backs off the current padding and then moves one column, matching the grid reader's ordering.
        #[test]
        fn wide_character_motion_skips_padding() {
            // Given
            let (_core, mut state) = state::test_support::copy_state(6, 2);
            let mut grid = grid_text::test_support::text_grid(6, b"a  b  c     ");
            grid.set_cell(
                1,
                0,
                &Cell {
                    character: Utf8Char::from_parts("世".as_bytes(), 2),
                    ..Cell::default()
                },
            );
            grid.set_cell(
                2,
                0,
                &Cell {
                    flags: CellFlags::PADDING,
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

    fn put_text(grid: &mut Grid, row: u32, text: &[u8]) {
        for (column, &byte) in (0..).zip(text) {
            grid.set_cell(
                column,
                row,
                &Cell {
                    character: Utf8Char::from_byte(byte),
                    ..Cell::default()
                },
            );
        }
    }

    #[test]
    fn character_and_line_motions_keep_wrapped_history_coordinates() {
        let (_core, mut state) = state::test_support::copy_state(6, 3);
        let mut grid = standalone_grid(6, 5, 0);
        grid.set_history_size(2);
        grid.set_height(3);
        put_text(&mut grid, 1, b"  abcd");
        put_text(&mut grid, 2, b"ef");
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
        let (_core, mut state) = state::test_support::copy_state(12, 3);
        let mut grid = standalone_grid(12, 3, 0);
        put_text(&mut grid, 0, b"foo,,bar baz");
        // A trailing tab survives `line_length` (only spaces are trimmed), so emacs keys stop at the line end.
        put_text(&mut grid, 1, b"end\t");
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
        let (_core, mut state) = state::test_support::copy_state(8, 3);
        let mut grid = standalone_grid(8, 7, 0);
        grid.set_history_size(4);
        grid.set_height(3);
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
                redraw_count: 1,
            }
        );
        assert_eq!(
            state.acquire_cursor(&grid, 3, 6, false),
            CopyCursorMove {
                column: 3,
                row: 2,
                upward: false,
                scroll_count: 2,
                redraw_start: 2,
                redraw_count: 1,
            }
        );
        let movement = state.acquire_cursor(&grid, 3, 4, false);
        assert_eq!((movement.row, movement.redraw_start, movement.redraw_count), (2, 1, 2));
    }

    #[test]
    fn cursor_update_clamps_except_for_rectangles_and_offscreen_rows() {
        let (_core, mut state) = state::test_support::copy_state(8, 3);
        let mut grid = standalone_grid(8, 3, 0);
        put_text(&mut grid, 1, b"abc");
        state::test_support::install_backing(&mut state, &grid);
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
        let (_core, mut state) = state::test_support::copy_state(8, 3);
        let mut grid = standalone_grid(8, 3, 0);
        put_text(&mut grid, 0, b"abcd");
        put_text(&mut grid, 1, b"x");
        state::test_support::install_backing(&mut state, &grid);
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
        let (_core, mut state) = state::test_support::copy_state(8, 3);
        let mut grid = standalone_grid(8, 5, 0);
        grid.set_history_size(2);
        grid.set_height(3);
        put_text(&mut grid, 4, b"abc");
        state::test_support::install_backing(&mut state, &grid);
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
        let (_core, mut state) = state::test_support::copy_state(8, 5);
        let mut grid = standalone_grid(8, 15, 0);
        grid.set_history_size(10);
        grid.set_height(5);
        state::test_support::install_backing(&mut state, &grid);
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
        let (_core, mut state) = state::test_support::copy_state(8, 4);
        let mut grid = standalone_grid(8, 6, 0);
        grid.set_history_size(2);
        grid.set_height(4);
        grid.set_cell(
            0,
            2,
            &Cell {
                character: Utf8Char::from_byte(b'x'),
                ..Cell::default()
            },
        );
        grid.set_cell(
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
        state::test_support::install_backing(&mut state, &grid);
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
        let mut grid = standalone_grid(8, 6, 0);
        grid.set_history_size(2);
        grid.set_height(4);
        let (_core, mut state) = state::test_support::backed_state(&grid);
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
