use super::*;
use crate::command::target_finder::TargetFinder;

/// Selection flags copied into command and render decisions without retaining a state borrow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct CopySelectionMode {
    pub(super) dragging: CopyCursorDrag,
    pub(super) line: CopyLineSelection,
    pub(super) rectangle: bool,
    pub(super) unit: CopySelectionUnit,
}

/// Absolute selection endpoints, unit anchors and the separators used by word selection.
#[derive(Default)]
pub(super) struct CopySelection {
    start: Point,
    end: Point,
    original_start: Point,
    original_end: Point,
    anchor: Point,
    mode: CopySelectionMode,
    separators: Option<Box<BString>>,
}

impl CopySelection {
    pub(super) fn start(&self) -> Point {
        self.start
    }
    pub(super) fn end(&self) -> Point {
        self.end
    }
    pub(super) fn original_start(&self) -> Point {
        self.original_start
    }
    pub(super) fn original_start_mut(&mut self) -> &mut Point {
        &mut self.original_start
    }
    pub(super) fn original_end(&self) -> Point {
        self.original_end
    }
    pub(super) fn original_end_mut(&mut self) -> &mut Point {
        &mut self.original_end
    }
    pub(super) fn anchor(&self) -> Point {
        self.anchor
    }
    pub(super) fn anchor_mut(&mut self) -> &mut Point {
        &mut self.anchor
    }
    pub(super) fn mode(&self) -> CopySelectionMode {
        self.mode
    }
    pub(super) fn mode_mut(&mut self) -> &mut CopySelectionMode {
        &mut self.mode
    }
    pub(super) fn separators(&self) -> Option<&BString> {
        self.separators
            .as_deref()
    }

    pub(super) fn set_word_separators(&mut self, separators: BString) {
        match &mut self.separators {
            Some(saved) => **saved = separators,
            None => self.separators = Some(Box::new(separators)),
        }
    }

    pub(super) fn start_at(&mut self, position: Point) {
        self.start = position;
        self.end = position;
        self.mode
            .dragging = CopyCursorDrag::EndSelection;
    }

    pub(super) fn restore_endpoints(&mut self, start: Point, end: Point) {
        self.start = start;
        self.end = end;
    }

    pub(super) fn project(
        &self,
        screen: &Screen,
        screen_top: u32,
        mut x: u32,
        mut y: u32,
    ) -> (CopyRelativePosition, u32, u32) {
        let screen_grid = screen.grid();
        let relative_position;
        if y < screen_top {
            relative_position = CopyRelativePosition::Above;
            if !self
                .mode
                .rectangle
            {
                x = 0;
            }
            y = 0;
        } else if y >= screen_top + screen_grid.height() {
            relative_position = CopyRelativePosition::Below;
            if !self
                .mode
                .rectangle
            {
                x = screen_grid.width() - 1;
            }
            y = screen_grid.height() - 1;
        } else {
            relative_position = CopyRelativePosition::OnScreen;
            y -= screen_top;
        }
        (relative_position, x, y)
    }

    pub(super) fn synchronize_cursor_end(
        &mut self,
        cursor: &CopyCursor,
        grid: &Grid,
        vi_mode: bool,
        mut begin: bool,
        no_reset: bool,
    ) {
        let mut x = cursor
            .position()
            .x;
        let mut y = cursor.visible_row(
            grid,
            cursor
                .position()
                .y,
        );
        match self
            .mode
            .unit
        {
            CopySelectionUnit::Word => {
                let separators = self
                    .separators
                    .as_deref()
                    .expect("word selection has separators");
                if !no_reset {
                    begin = false;
                    if self
                        .anchor
                        .y
                        > y
                        || self
                            .anchor
                            .y
                            == y
                            && self
                                .anchor
                                .x
                                > x
                    {
                        (x, y) = cursor.previous_word_position(grid, separators.as_bstr(), false, true);
                        begin = true;
                        self.end = self.original_end;
                    } else {
                        if x >= grid.line_length(y) || grid.in_set(x + 1, y, GridReader::WHITESPACE) == 0 {
                            (x, y) = cursor.next_word_end_position(grid, separators.as_bstr(), vi_mode);
                        }
                        self.start = self.original_start;
                    }
                }
            }
            CopySelectionUnit::Line => {
                if !no_reset {
                    begin = false;
                    if self
                        .anchor
                        .y
                        > y
                    {
                        x = 0;
                        begin = true;
                        self.end = self.original_end;
                    } else {
                        if y < self
                            .original_end
                            .y
                        {
                            y = self
                                .original_end
                                .y;
                        }
                        x = grid.line_length(y);
                        self.start = self.original_start;
                    }
                }
            }
            CopySelectionUnit::Char => {}
        }
        if begin {
            self.start = Point {
                x,
                y,
            };
        } else {
            self.end = Point {
                x,
                y,
            };
        }
    }

    pub(super) fn synchronize_cursor(
        &mut self,
        cursor: &CopyCursor,
        grid: &Grid,
        vi_mode: bool,
        no_reset: bool,
    ) {
        match self
            .mode
            .dragging
        {
            CopyCursorDrag::EndSelection => self.synchronize_cursor_end(cursor, grid, vi_mode, false, no_reset),
            CopyCursorDrag::StartSelection => self.synchronize_cursor_end(cursor, grid, vi_mode, true, no_reset),
            CopyCursorDrag::None => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LineSelectionUpdate {
    pub(super) cursor: Option<(u32, u32)>,
    pub(super) update_selection: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VisibleSelection {
    pub(super) start: (u32, u32),
    pub(super) end: (u32, u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MouseSelectionStart {
    pub(super) cursor: (u32, u32),
    pub(super) unit: CopySelectionUnit,
    pub(super) endpoint: Option<CopyCursorDrag>,
}

impl CopySelection {
    pub(super) fn synchronize_selection(
        &mut self,
        screen: &mut Screen,
        cursor: &CopyCursor,
        grid: &Grid,
        vi_mode: bool,
        no_reset: bool,
    ) -> Option<VisibleSelection> {
        self.synchronize_cursor(cursor, grid, vi_mode, no_reset);
        let screen_top = grid.history_size() - cursor.history_offset();
        let (start_position, start_x, start_y) = self.project(
            screen,
            screen_top,
            self.start
                .x,
            self.start
                .y,
        );
        let (end_position, end_x, end_y) = self.project(
            screen,
            screen_top,
            self.end
                .x,
            self.end
                .y,
        );
        if start_position == end_position && start_position != CopyRelativePosition::OnScreen {
            if let Some(selection) = screen.selection_mut() {
                selection.hidden = true;
            }
            return None;
        }
        Some(VisibleSelection {
            start: (start_x, start_y),
            end: (end_x, end_y),
        })
    }

    pub(super) fn apply_selection(
        &mut self,
        screen: &mut Screen,
        cursor: &CopyCursor,
        selection: Selection,
        may_redraw: bool,
    ) -> Option<(u32, u32)> {
        let start_y = selection.start_y;
        let end_y = selection.end_y;
        screen.set_selection(Some(selection));
        if !self
            .mode
            .rectangle
            || !may_redraw
        {
            return None;
        }
        let fixed_y = if self
            .mode
            .dragging
            == CopyCursorDrag::EndSelection
        {
            start_y
        } else {
            end_y
        };
        let first_y = fixed_y.min(
            cursor
                .position()
                .y,
        );
        Some((
            first_y,
            fixed_y.max(
                cursor
                    .position()
                    .y,
            ) - first_y
                + 1,
        ))
    }

    pub(super) fn start_mouse_selection(
        &mut self,
        grid: &Grid,
        view: &CopyCursor,
        cursor: (u32, u32),
        selection_position: Option<(bool, bool)>,
    ) -> MouseSelectionStart {
        let endpoint = match selection_position {
            Some((true, _)) => Some(CopyCursorDrag::StartSelection),
            Some((_, true)) => Some(CopyCursorDrag::EndSelection),
            Some((false, false)) => Some(CopyCursorDrag::None),
            None => None,
        };
        let (column, row) = cursor;
        if matches!(endpoint, Some(CopyCursorDrag::StartSelection | CopyCursorDrag::EndSelection))
            || endpoint.is_none()
            || column
                < self
                    .original_start
                    .x
            || column
                > self
                    .original_end
                    .x
            || view.visible_row(grid, row)
                != self
                    .original_start
                    .y
        {
            self.mode
                .line = CopyLineSelection::None;
            self.mode
                .unit = CopySelectionUnit::Char;
        }
        MouseSelectionStart {
            cursor,
            unit: self
                .mode
                .unit,
            endpoint,
        }
    }

    pub(super) fn word_drag_cursor(&self, cursor: &CopyCursor, grid: &Grid) -> Option<(u32, u32)> {
        let separators = self.separators()?;
        let (column, row) = cursor.previous_word_position(grid, separators.as_bstr(), false, true);
        // A word beginning on a prior wrapped row lies above the visible screen.
        Some((column, row.wrapping_sub(grid.history_size() - cursor.history_offset())))
    }

    pub(super) fn drag_edge(mouse_y: u32, height: u32) -> Option<bool> {
        if mouse_y == 0 {
            Some(true)
        } else if mouse_y == height - 1 {
            Some(false)
        } else {
            None
        }
    }

    pub(super) fn drag_scroll_direction(
        &self,
        cursor: &CopyCursor,
        old_cursor: (u32, u32),
        mouse_y: u32,
        height: u32,
    ) -> Option<bool> {
        if old_cursor.1
            != cursor
                .position()
                .y
            || old_cursor.0
                == cursor
                    .position()
                    .x
        {
            Self::drag_edge(mouse_y, height)
        } else {
            None
        }
    }

    pub(super) fn clear_selection(
        &mut self,
        screen: &mut Screen,
        cursor: &CopyCursor,
        grid: &Grid,
        vi_mode: bool,
    ) -> Option<(u32, u32)> {
        screen.set_selection(None);
        self.mode
            .dragging = CopyCursorDrag::None;
        self.mode
            .line = CopyLineSelection::None;
        self.mode
            .unit = CopySelectionUnit::Char;
        let absolute_y = cursor.visible_row(
            grid,
            cursor
                .position()
                .y,
        );
        let cursor_limit = CopyCursor::limit(
            grid,
            absolute_y,
            self.mode
                .rectangle,
            vi_mode,
        );
        (cursor
            .position()
            .x
            > cursor_limit)
            .then_some((
                cursor_limit,
                cursor
                    .position()
                    .y,
            ))
    }

    pub(super) fn other_end(
        &mut self,
        screen: &Screen,
        cursor: &mut CopyCursor,
        grid: &Grid,
        vi_mode: bool,
    ) -> bool {
        if screen
            .selection()
            .is_none()
            && self
                .mode
                .line
                == CopyLineSelection::None
        {
            return false;
        }
        self.mode
            .line = match self
            .mode
            .line
        {
            CopyLineSelection::LeftRight => CopyLineSelection::RightLeft,
            CopyLineSelection::RightLeft => CopyLineSelection::LeftRight,
            CopyLineSelection::None => CopyLineSelection::None,
        };
        self.mode
            .dragging = match self
            .mode
            .dragging
        {
            CopyCursorDrag::None | CopyCursorDrag::StartSelection => CopyCursorDrag::EndSelection,
            CopyCursorDrag::EndSelection => CopyCursorDrag::StartSelection,
        };
        let (x, y) = if self
            .mode
            .dragging
            == CopyCursorDrag::StartSelection
        {
            (
                self.start
                    .x,
                self.start
                    .y,
            )
        } else {
            (
                self.end
                    .x,
                self.end
                    .y,
            )
        };
        cursor
            .position_mut()
            .x = x;
        let height = screen
            .grid()
            .height();
        let top = grid.history_size() - cursor.history_offset();
        if y < top {
            cursor.scroll_to_offset(grid.history_size() - y);
            cursor
                .position_mut()
                .y = 0;
        } else if y > top + height {
            // A retained endpoint after history trimming can lie beyond the new grid end.
            cursor.scroll_to_offset((grid.history_size() + height - 1).wrapping_sub(y));
            cursor
                .position_mut()
                .y = height - 1;
        } else {
            cursor
                .position_mut()
                .y = y - top;
        }
        let limit = CopyCursor::limit(
            grid,
            cursor.visible_row(
                grid,
                cursor
                    .position()
                    .y,
            ),
            self.mode
                .rectangle,
            vi_mode,
        );
        cursor
            .position_mut()
            .x = cursor
            .position()
            .x
            .min(limit);
        true
    }

    pub(super) fn set_rectangle(
        &mut self,
        cursor: &CopyCursor,
        grid: &Grid,
        enabled: bool,
        vi_mode: bool,
    ) -> Option<(u32, u32)> {
        self.mode
            .rectangle = enabled;
        let limit = CopyCursor::limit(
            grid,
            cursor.visible_row(
                grid,
                cursor
                    .position()
                    .y,
            ),
            enabled,
            vi_mode,
        );
        (cursor
            .position()
            .x
            > limit)
            .then_some((
                limit,
                cursor
                    .position()
                    .y,
            ))
    }

    pub(super) fn select_line_unit(
        &mut self,
        screen: &Screen,
        cursor: &CopyCursor,
        grid: &Grid,
        vi_mode: bool,
    ) -> Option<LineSelectionUpdate> {
        self.mode
            .unit = CopySelectionUnit::Line;
        screen.selection()?;
        let fixed = if self
            .mode
            .dragging
            == CopyCursorDrag::StartSelection
        {
            (
                self.end
                    .x,
                self.end
                    .y,
            )
        } else {
            (
                self.start
                    .x,
                self.start
                    .y,
            )
        };
        let (start, end) = if (
            self.end
                .y,
            self.end
                .x,
        ) < (
            self.start
                .y,
            self.start
                .x,
        ) {
            (
                (
                    self.end
                        .x,
                    self.end
                        .y,
                ),
                (
                    self.start
                        .x,
                    self.start
                        .y,
                ),
            )
        } else {
            (
                (
                    self.start
                        .x,
                    self.start
                        .y,
                ),
                (
                    self.end
                        .x,
                    self.end
                        .y,
                ),
            )
        };
        let mut reader = GridReader::new(grid, start.0, start.1);
        reader.cursor_start_of_line(true);
        let (start_x, start_y) = reader.cursor();
        let mut reader = GridReader::new(grid, end.0, end.1);
        reader.cursor_end_of_line(true, false);
        let (end_x, end_y) = reader.cursor();
        self.mode
            .rectangle = false;
        let start = Point {
            x: start_x,
            y: start_y,
        };
        let end = Point {
            x: end_x,
            y: end_y,
        };
        self.restore_endpoints(start, end);
        self.original_start = start;
        self.original_end = end;
        self.anchor = Point {
            x: fixed.0,
            y: fixed.1,
        };
        let cursor_y = cursor.visible_row(
            grid,
            cursor
                .position()
                .y,
        );
        let cursor = if self
            .mode
            .dragging
            != CopyCursorDrag::None
            && (
                cursor_y,
                cursor
                    .position()
                    .x,
            ) < (fixed.1, fixed.0)
        {
            self.mode
                .line = CopyLineSelection::RightLeft;
            self.mode
                .dragging = CopyCursorDrag::StartSelection;
            Some((start_x, start_y))
        } else {
            self.mode
                .line = CopyLineSelection::LeftRight;
            if self
                .mode
                .dragging
                == CopyCursorDrag::None
            {
                None
            } else {
                self.mode
                    .dragging = CopyCursorDrag::EndSelection;
                Some((CopyCursor::limit(grid, end_y, false, vi_mode), end_y))
            }
        };
        Some(LineSelectionUpdate {
            cursor,
            update_selection: self
                .mode
                .dragging
                == CopyCursorDrag::None,
        })
    }
}

pub(super) fn window_copy_handle_drag_deadline(context: &mut ModeCtx<'_>) {
    /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
    if !window_copy_mode_is_current(context) {
        return;
    }
    let state = context.state::<CopyModeState>();
    let direction = {
        let data = state.borrow();
        CopySelection::drag_edge(
            data.position()
                .y,
            data.screen()
                .grid()
                .height(),
        )
    };
    if let Some(upward) = direction {
        window_copy_arm_deadline_ctx(context, DeadlineKind::CopyDrag);
        window_copy_cursor_vertical(context, upward, true);
    }
}
pub(super) fn window_copy_cmd_begin_selection(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    if let Some(mouse) = command_state
        .mouse
        .as_deref_mut()
    {
        window_copy_start_drag(context.core(), command_state.client, mouse);
        return CopyCommandAction::Move;
    }
    {
        let mut state = command_state
            .state
            .borrow_mut();
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::None;
        state
            .selection_mut()
            .mode_mut()
            .unit = CopySelectionUnit::Char;
    }
    window_copy_start_selection_ctx(context);
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_stop_selection(
    _context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut state = command_state
        .state
        .borrow_mut();
    state
        .selection_mut()
        .mode_mut()
        .dragging = CopyCursorDrag::None;
    state
        .selection_mut()
        .mode_mut()
        .line = CopyLineSelection::None;
    state
        .selection_mut()
        .mode_mut()
        .unit = CopySelectionUnit::Char;
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_clear_selection(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_other_end(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let repeat = context.prefix();
    command_state
        .state
        .borrow_mut()
        .selection_mut()
        .mode_mut()
        .unit = CopySelectionUnit::Char;
    if !repeat.is_multiple_of(2) {
        CopyCtx::new(context).copy_other_end();
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_selection_mode(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &command_state.wargs;
    let selection_mode = arguments.string(0);
    if selection_mode.is_none()
        || selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"char"))
        || selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"c"))
    {
        command_state
            .state
            .borrow_mut()
            .selection_mut()
            .mode_mut()
            .unit = CopySelectionUnit::Char;
        return CopyCommandAction::Move;
    }
    if selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"word"))
        || selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"w"))
    {
        let owner = OptionOwner::Session(
            command_state
                .session
                .expect("word selection has a session"),
        );
        let separators = option_string(context.core(), owner, b"word-separators");
        let mut data = command_state
            .state
            .borrow_mut();
        data.selection_mut()
            .set_word_separators(separators);
        data.selection_mut()
            .mode_mut()
            .unit = CopySelectionUnit::Word;
        return CopyCommandAction::Move;
    }
    if selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"line"))
        || selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"l"))
    {
        let vi_mode =
            ModeKeys::from(option_number(context.core(), context.window_owner(), b"mode-keys")) == ModeKeys::Vi;
        let update = {
            let mut data = command_state
                .state
                .borrow_mut();
            data.select_line_unit(vi_mode)
        };
        let Some(update) = update else {
            return CopyCommandAction::Move;
        };
        if let Some((column, row)) = update.cursor {
            window_copy_scroll_to_ctx(context, column, row, 1);
        }
        if update.update_selection {
            window_copy_set_selection_ctx(context, false, false);
        }
        return CopyCommandAction::Redraw;
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_rectangle_on(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    command_state
        .state
        .borrow_mut()
        .selection_mut()
        .mode_mut()
        .line = CopyLineSelection::None;
    CopyCtx::new(context).copy_rectangle(true);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_rectangle_off(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    command_state
        .state
        .borrow_mut()
        .selection_mut()
        .mode_mut()
        .line = CopyLineSelection::None;
    CopyCtx::new(context).copy_rectangle(false);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_rectangle_toggle(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let enabled = {
        let mut state = command_state
            .state
            .borrow_mut();
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::None;
        !state
            .selection()
            .mode()
            .rectangle
    };
    CopyCtx::new(context).copy_rectangle(enabled);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_select_line(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut prefix = context.prefix();
    {
        let mut data = command_state
            .state
            .borrow_mut();
        data.selection_mut()
            .mode_mut()
            .line = CopyLineSelection::LeftRight;
        data.selection_mut()
            .mode_mut()
            .rectangle = false;
        data.selection_mut()
            .mode_mut()
            .unit = CopySelectionUnit::Line;
        data.selection_mut()
            .anchor_mut()
            .x = data
            .position()
            .x;
        let backing = data.backing();
        let absolute_row = data.visible_row(
            backing.grid(),
            data.position()
                .y,
        );
        data.selection_mut()
            .anchor_mut()
            .y = absolute_row;
    }
    window_copy_cursor_start_of_line(context);
    {
        let mut data = command_state
            .state
            .borrow_mut();
        let backing = data.backing();
        let absolute_row = data.visible_row(
            backing.grid(),
            data.position()
                .y,
        );
        data.selection_mut()
            .original_start_mut()
            .x = data
            .position()
            .x;
        data.selection_mut()
            .original_start_mut()
            .y = absolute_row;
        data.selection_mut()
            .original_end_mut()
            .y = data
            .selection()
            .original_start()
            .y;
    }
    window_copy_start_selection_ctx(context);
    window_copy_cursor_end_of_line(context);
    {
        let mut data = command_state
            .state
            .borrow_mut();
        let backing = data.backing();
        let absolute_row = data.visible_row(
            backing.grid(),
            data.position()
                .y,
        );
        let line_length = backing
            .grid()
            .line_length(absolute_row);
        data.selection_mut()
            .original_end_mut()
            .y = absolute_row;
        data.selection_mut()
            .original_end_mut()
            .x = line_length;
    }
    while prefix > 1 {
        window_copy_cursor_vertical(context, false, false);
        window_copy_cursor_end_of_line(context);
        prefix -= 1;
    }
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_select_word(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let owner = OptionOwner::Session(
        command_state
            .session
            .expect("word selection has a session"),
    );
    let separators = option_string(context.core(), owner, b"word-separators");
    {
        let mut data = command_state
            .state
            .borrow_mut();
        data.selection_mut()
            .mode_mut()
            .line = CopyLineSelection::LeftRight;
        data.selection_mut()
            .mode_mut()
            .rectangle = false;
        data.selection_mut()
            .mode_mut()
            .unit = CopySelectionUnit::Word;
        data.selection_mut()
            .anchor_mut()
            .x = data
            .position()
            .x;
        let backing = data.backing();
        let absolute_row = data.visible_row(
            backing.grid(),
            data.position()
                .y,
        );
        data.selection_mut()
            .anchor_mut()
            .y = absolute_row;
        // Selection synchronization reads the separators as soon as the selection starts.
        data.selection_mut()
            .set_word_separators(separators.clone());
    }
    window_copy_cursor_previous_word(context, separators.as_bstr(), false);
    let (column, row) = {
        let mut data = command_state
            .state
            .borrow_mut();
        let backing = data.backing();
        let row = data.visible_row(
            backing.grid(),
            data.position()
                .y,
        );
        data.selection_mut()
            .original_start_mut()
            .x = data
            .position()
            .x;
        data.selection_mut()
            .original_start_mut()
            .y = row;
        (
            data.position()
                .x,
            row,
        )
    };
    window_copy_start_selection_ctx(context);
    let (next_word_end, cursor_y) = {
        let data = command_state
            .state
            .borrow();
        let backing = data.backing();
        let grid = backing.grid();
        let mut next_column = column + 1;
        let mut next_row = row;
        if grid
            .line(next_row)
            .flags()
            .contains(LineFlags::WRAPPED)
            && next_column > grid.width() - 1
        {
            next_column = 0;
            next_row += 1;
        }
        (
            column >= grid.line_length(row) || grid.in_set(next_column, next_row, GridReader::WHITESPACE) == 0,
            data.position()
                .y,
        )
    };
    if next_word_end {
        window_copy_cursor_next_word_end(context, separators.as_bstr(), true);
    } else {
        window_copy_update_cursor_ctx(context, column, cursor_y);
        if window_copy_update_selection_ctx(context, true, true) {
            let cursor_y = command_state
                .state
                .borrow()
                .position()
                .y;
            window_copy_redraw_lines_ctx(context, cursor_y, 1);
        }
    }
    {
        let mut data = command_state
            .state
            .borrow_mut();
        let backing = data.backing();
        let absolute_row = data.visible_row(
            backing.grid(),
            data.position()
                .y,
        );
        data.selection_mut()
            .original_end_mut()
            .x = data
            .position()
            .x;
        data.selection_mut()
            .original_end_mut()
            .y = absolute_row;
        if data
            .selection()
            .anchor()
            .y
            > data
                .selection()
                .original_end()
                .y
        {
            data.selection_mut()
                .anchor_mut()
                .y = data
                .selection()
                .original_end()
                .y;
            data.selection_mut()
                .anchor_mut()
                .x = data
                .selection()
                .original_end()
                .x;
        } else if data
            .selection()
            .anchor()
            .x
            > data
                .selection()
                .original_end()
                .x
        {
            data.selection_mut()
                .anchor_mut()
                .x = data
                .selection()
                .original_end()
                .x;
        }
    }
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_start_selection_ctx(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    {
        let mut data = state.borrow_mut();
        data.start_selection();
    }
    window_copy_set_selection_ctx(context, true, false);
}

pub(super) fn window_copy_update_selection_ctx(
    context: &mut ModeCtx<'_>,
    may_redraw: bool,
    no_reset: bool,
) -> bool {
    /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
    let state = context.state::<CopyModeState>();
    let has_selection = {
        let data = state.borrow();
        data.screen()
            .selection()
            .is_some()
            || data
                .selection()
                .mode()
                .line
                != CopyLineSelection::None
    };
    if !has_selection {
        return false;
    }
    window_copy_set_selection_ctx(context, may_redraw, no_reset)
}

pub(super) fn window_copy_update_selection_view_ctx(
    context: &mut ModeCtx<'_>,
    may_redraw: bool,
    no_reset: bool,
) -> bool {
    /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
    let state = context.state::<CopyModeState>();
    let (dragging, endpoints) = {
        let data = state.borrow();
        (
            data.selection()
                .mode()
                .dragging
                != CopyCursorDrag::None,
            (
                data.selection()
                    .start(),
                data.selection()
                    .end(),
            ),
        )
    };
    if dragging {
        return window_copy_update_selection_ctx(context, may_redraw, no_reset);
    }
    let changed = window_copy_update_selection_ctx(context, may_redraw, true);
    if !window_copy_mode_is_current(context) {
        return changed;
    }
    let mut data = state.borrow_mut();
    data.selection_mut()
        .restore_endpoints(endpoints.0, endpoints.1);
    changed
}

pub(super) fn window_copy_set_selection_ctx(
    context: &mut ModeCtx<'_>,
    may_redraw: bool,
    no_reset: bool,
) -> bool {
    let owner = context.window_owner();
    let core = context.core();
    let state = context.state::<CopyModeState>();
    let vi_mode = ModeKeys::from(option_number(core, owner, b"mode-keys")) == ModeKeys::Vi;
    let visible = {
        let mut data = state.borrow_mut();
        data.synchronize_selection(vi_mode, no_reset)
    };
    let Some(mut visible) = visible else {
        return false;
    };

    let mut cell = Cell::default();
    let mut format = FormatTree::new_with_defaults(core, None, None, None, None, Some(context.pane_key()));
    cell.apply_style(core.options(owner), b"copy-mode-selection-style", Some(&mut format));
    cell.flags
        .insert(CellFlags::NO_PALETTE);
    if !window_copy_mode_is_current(context) {
        return false;
    }

    let clip_x = {
        let data = state.borrow();
        let backing = data.backing();
        let grid = backing.grid();
        let screen_width = data
            .screen()
            .grid()
            .width();
        let mut clip_x = data.line_number_width(grid, core, owner);
        if clip_x >= screen_width {
            clip_x = screen_width - 1;
        }
        if data.line_numbers_active(core, owner) {
            visible
                .start
                .0 = data.cursor_offset(
                grid,
                core,
                owner,
                visible
                    .start
                    .0,
                screen_width,
            );
            visible
                .end
                .0 = data.cursor_offset(
                grid,
                core,
                owner,
                visible
                    .end
                    .0,
                screen_width,
            );
        }
        clip_x
    };
    let redraw = state
        .borrow_mut()
        .apply_selection(visible, cell, clip_x, may_redraw);
    if let Some((first_y, line_count)) = redraw {
        window_copy_redraw_lines_ctx(context, first_y, line_count);
    }
    true
}
pub(super) fn window_copy_clear_selection_ctx(context: &mut ModeCtx<'_>) {
    let vi_mode =
        ModeKeys::from(option_number(context.core(), context.window_owner(), b"mode-keys")) == ModeKeys::Vi;
    let state = context.state::<CopyModeState>();
    let cursor = {
        let mut data = state.borrow_mut();
        data.clear_selection(vi_mode)
    };
    if let Some((cursor_x, cursor_y)) = cursor {
        window_copy_update_cursor_ctx(context, cursor_x, cursor_y);
    }
}
pub(super) fn mouse_target_mode(pane: &Pane) -> Option<ModeId> {
    let descriptor = pane.current_mode_descriptor()?;
    if !ptr::eq(descriptor, &WINDOW_COPY_MODE) && !ptr::eq(descriptor, &WINDOW_VIEW_MODE) {
        return None;
    }
    pane.current_mode_id()
}

pub fn window_copy_start_drag(core: &CoreState, client: Option<ClientKey>, mouse: &mut MouseEvent) {
    let Some(client) = client else { return };
    let target = core.with_registry(|registry| TargetFinder::new(registry).mouse_pane_target(mouse));
    let Some((pane, _, _)) = target else {
        return;
    };
    let target = core.with_registry(|registry| {
        let pane = registry.pane(pane)?;
        Some((pane.model_key(), mouse_target_mode(pane)?, pane.mouse_position(mouse, true)?))
    });
    let Some((pane, mode_id, (column, row))) = target else {
        return;
    };
    core.with_registry_mut(|registry| {
        let client = registry
            .client_mut(client)
            .expect("drag client is registered");
        client
            .tty_mut()
            .set_drag_update(Some(window_copy_drag_update));
        client
            .tty_mut()
            .set_drag_release(Some(window_copy_drag_release));
    });
    core.modes()
        .with_mode(mode_id, |context| {
            CopyCtx::new(context).copy_start_drag(column, row);
        });
    window_copy_drag_update_for_pane(core, pane, mouse);
}

fn window_copy_drag_update_for_pane(core: &CoreState, pane: PaneKey, mouse: &MouseEvent) {
    let target = core.with_registry(|registry| {
        let pane = registry.pane(pane)?;
        Some((mouse_target_mode(pane)?, pane.mouse_position(mouse, false)))
    });
    let Some((mode, position)) = target else { return };
    core.disarm(mode.deadline_owner(), DeadlineKind::CopyDrag);
    let Some((column, row)) = position else { return };
    core.modes()
        .with_mode(mode, |context| CopyCtx::new(context).copy_drag_update(column, row));
}

pub(super) fn window_copy_drag_update(core: &CoreState, _client: ClientKey, mouse: &MouseEvent) {
    let target = core.with_registry(|registry| TargetFinder::new(registry).mouse_pane_target(mouse));
    let Some((pane, _, _)) = target else {
        return;
    };
    window_copy_drag_update_for_pane(core, pane, mouse);
}

pub(super) fn window_copy_drag_release(core: &CoreState, _client: ClientKey, mouse: &MouseEvent) {
    let target = core.with_registry(|registry| TargetFinder::new(registry).mouse_pane_target(mouse));
    let Some((pane, _, _)) = target else {
        return;
    };
    let mode = core.with_registry(|registry| mouse_target_mode(registry.pane(pane)?));
    let Some(mode) = mode else { return };
    window_copy_dispatch(core, mode, |context| {
        let state = context.state::<CopyModeState>();
        let line_numbers_active = state
            .borrow()
            .line_numbers_active(core, context.window_owner());
        if line_numbers_active {
            window_copy_drag_update_for_pane(core, pane, mouse);
            if !window_copy_mode_is_current(context) {
                return;
            }
        }
        state
            .borrow_mut()
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::None;
        core.disarm(mode.deadline_owner(), DeadlineKind::CopyDrag);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::grid::test_support::standalone_grid;

    mod mouse_mode_target {
        use super::*;
        use crate::terminal::input::test_support::PaneFixture;

        /// Given a pane, when copy and view modes are entered and reset, then mouse targeting follows only live modes.
        #[test]
        fn copy_and_view_targets_disappear_on_reset() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            for descriptor in [&WINDOW_COPY_MODE, &WINDOW_VIEW_MODE] {
                assert_eq!(
                    core.with_registry(|registry| mouse_target_mode(
                        registry
                            .pane(pane)
                            .unwrap()
                    )),
                    None
                );
                // When
                let mut arguments = Args::default();
                assert!(
                    core.modes()
                        .set_pane(pane, Some(pane), descriptor, None, None, Some(&mut arguments))
                );
                // Then
                let target = core.with_registry(|registry| {
                    mouse_target_mode(
                        registry
                            .pane(pane)
                            .unwrap(),
                    )
                });
                assert!(target.is_some(), "copy/view mode has no mouse target");
                core.modes()
                    .reset_pane(pane);
                assert_eq!(
                    core.with_registry(|registry| mouse_target_mode(
                        registry
                            .pane(pane)
                            .unwrap()
                    )),
                    None
                );
            }
        }
    }

    mod endpoint_boundaries {
        use super::*;

        /// Given a selection starting in history, when the dragged cursor moves, then only that endpoint moves
        /// and rectangle projection preserves the original columns above and below the view.
        #[test]
        fn history_endpoints_follow_drag_and_rectangle_projection() {
            // Given
            let (_core, mut state) = state::test_support::copy_state(8, 3);
            let mut grid = standalone_grid(8, 7, 0);
            grid.set_history_size(4);
            grid.set_height(3);
            state::test_support::install_backing(&mut state, &grid);
            state.scroll_to_offset(2);
            *state
                .cursor_mut()
                .position_mut() = Point {
                x: 3,
                y: 1,
            };
            state.start_selection();

            // When
            *state
                .cursor_mut()
                .position_mut() = Point {
                x: 6,
                y: 2,
            };
            let _ = state.synchronize_selection(false, false);

            // Then
            assert_eq!(
                (
                    state
                        .selection()
                        .start(),
                    state
                        .selection()
                        .end()
                ),
                (
                    Point {
                        x: 3,
                        y: 3
                    },
                    Point {
                        x: 6,
                        y: 4
                    }
                )
            );
            state
                .selection_mut()
                .mode_mut()
                .dragging = CopyCursorDrag::None;
            state
                .selection_mut()
                .restore_endpoints(
                    Point {
                        x: 3,
                        y: 0,
                    },
                    Point {
                        x: 6,
                        y: 6,
                    },
                );
            state
                .selection_mut()
                .mode_mut()
                .rectangle = true;
            assert_eq!(
                state.synchronize_selection(false, false),
                Some(VisibleSelection {
                    start: (3, 0),
                    end: (6, 2),
                })
            );
            state
                .selection_mut()
                .mode_mut()
                .rectangle = false;
            assert_eq!(
                state.synchronize_selection(false, false),
                Some(VisibleSelection {
                    start: (0, 0),
                    end: (7, 2),
                })
            );
        }
    }

    #[test]
    fn selection_projection_hides_offscreen_endpoints_and_clips_crossing_rows() {
        let (_core, mut state) = state::test_support::copy_state(8, 4);
        let mut grid = standalone_grid(8, 10, 0);
        grid.set_history_size(6);
        grid.set_height(4);
        state::test_support::install_backing(&mut state, &grid);
        state.scroll_to_offset(2);
        state
            .selection_mut()
            .restore_endpoints(
                Point {
                    x: 2,
                    y: 1,
                },
                Point {
                    x: 6,
                    y: 3,
                },
            );
        state.apply_selection(
            VisibleSelection {
                start: (2, 0),
                end: (6, 1),
            },
            Cell::default(),
            0,
            false,
        );
        assert_eq!(state.synchronize_selection(false, false), None);
        assert!(
            state
                .screen()
                .selection()
                .unwrap()
                .hidden
        );
        state
            .selection_mut()
            .restore_endpoints(
                Point {
                    x: 2,
                    y: 1,
                },
                Point {
                    x: 6,
                    y: 9,
                },
            );
        assert_eq!(
            state.synchronize_selection(false, false),
            Some(VisibleSelection {
                start: (0, 0),
                end: (7, 3)
            })
        );
        state
            .selection_mut()
            .mode_mut()
            .rectangle = true;
        assert_eq!(
            state.synchronize_selection(false, false),
            Some(VisibleSelection {
                start: (2, 0),
                end: (6, 3)
            })
        );
    }

    #[test]
    fn rectangle_redraw_follows_the_fixed_endpoint_after_cursor_synchronization() {
        let (_core, mut state) = state::test_support::copy_state(8, 4);
        state
            .selection_mut()
            .start_at(Point {
                x: 1,
                y: 0,
            });
        *state
            .cursor_mut()
            .position_mut() = Point {
            x: 5,
            y: 3,
        };
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::EndSelection;
        state
            .selection_mut()
            .mode_mut()
            .rectangle = true;
        let visible = state
            .synchronize_selection(false, false)
            .unwrap();
        assert_eq!(visible.end, (5, 3));
        assert_eq!(state.apply_selection(visible, Cell::default(), 2, true), Some((0, 4)));
        assert_eq!(
            state
                .screen()
                .selection()
                .unwrap()
                .clip_x,
            2
        );
        assert!(
            !state
                .screen()
                .selection()
                .unwrap()
                .hidden
        );
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::StartSelection;
        state
            .cursor_mut()
            .position_mut()
            .y = 1;
        let visible = state
            .synchronize_selection(false, false)
            .unwrap();
        assert_eq!(visible.start, (5, 1));
        assert_eq!(state.apply_selection(visible, Cell::default(), 0, true), Some((1, 3)));
        assert_eq!(state.apply_selection(visible, Cell::default(), 0, false), None);
    }

    #[test]
    fn mouse_drag_selects_nearest_endpoint_or_starts_a_new_selection() {
        let (core, mut state) = state::test_support::copy_state(8, 4);
        let grid = standalone_grid(8, 4, 0);
        state
            .selection_mut()
            .restore_endpoints(
                Point {
                    x: 1,
                    y: 1,
                },
                Point {
                    x: 6,
                    y: 1,
                },
            );
        state.apply_selection(
            VisibleSelection {
                start: (1, 1),
                end: (6, 1),
            },
            Cell::default(),
            0,
            false,
        );
        state
            .selection_mut()
            .mode_mut()
            .unit = CopySelectionUnit::Word;
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::LeftRight;
        let position = state.mouse_selection_position(&grid, &core, OptionOwner::Global, 2, 1);
        let start = state.start_mouse_selection((2, 1), position);
        assert_eq!(start.cursor, (2, 1));
        assert_eq!(start.endpoint, Some(CopyCursorDrag::StartSelection));
        assert_eq!(start.unit, CopySelectionUnit::Char);
        assert_eq!(
            state
                .selection()
                .mode()
                .line,
            CopyLineSelection::None
        );
        let position = state.mouse_selection_position(&grid, &core, OptionOwner::Global, 5, 1);
        let end = state.start_mouse_selection((5, 1), position);
        assert_eq!(end.endpoint, Some(CopyCursorDrag::EndSelection));
        let position = state.mouse_selection_position(&grid, &core, OptionOwner::Global, 7, 3);
        let outside = state.start_mouse_selection((7, 3), position);
        assert_eq!(outside.endpoint, None);
        *state
            .cursor_mut()
            .position_mut() = Point {
            x: outside
                .cursor
                .0,
            y: outside
                .cursor
                .1,
        };
        state.start_selection();
        assert_eq!(
            (
                state
                    .selection()
                    .start(),
                state
                    .selection()
                    .end()
            ),
            (
                Point {
                    x: 7,
                    y: 3
                },
                Point {
                    x: 7,
                    y: 3
                }
            )
        );
        assert_eq!(
            state
                .selection()
                .mode()
                .dragging,
            CopyCursorDrag::EndSelection
        );
    }

    #[test]
    fn drag_scroll_repeats_at_edges_but_not_after_horizontal_motion() {
        let (_core, mut state) = state::test_support::copy_state(8, 4);
        *state
            .cursor_mut()
            .position_mut() = Point {
            x: 2,
            y: 0,
        };
        assert_eq!(state.drag_scroll_direction((2, 0), 0, 4), Some(true));
        assert_eq!(state.drag_scroll_direction((1, 0), 0, 4), None);
        state
            .cursor_mut()
            .position_mut()
            .y = 3;
        assert_eq!(state.drag_scroll_direction((1, 0), 3, 4), Some(false));
        state
            .cursor_mut()
            .position_mut()
            .y = 2;
        assert_eq!(state.drag_scroll_direction((2, 3), 2, 4), None);
        assert_eq!(state.word_drag_cursor(&standalone_grid(8, 4, 0)), None);
    }

    #[test]
    fn line_selection_expands_reversed_endpoints_across_wrapped_rows() {
        let mut grid = standalone_grid(4, 2, 0);
        for row in 0..2 {
            for column in 0..4 {
                grid.set_cell(
                    column,
                    row,
                    &Cell {
                        character: Utf8Char::from_byte(b'x'),
                        ..Cell::default()
                    },
                );
            }
        }
        grid.line_mut(0)
            .insert_flags(LineFlags::WRAPPED);
        let (_core, mut state) = state::test_support::backed_state(&grid);
        state
            .cursor_mut()
            .position_mut()
            .x = 1;
        state
            .selection_mut()
            .restore_endpoints(
                Point {
                    x: 2,
                    y: 1,
                },
                Point {
                    x: 1,
                    y: 0,
                },
            );
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::EndSelection;
        state
            .selection_mut()
            .mode_mut()
            .rectangle = true;
        assert_eq!(state.select_line_unit(true), None);
        assert_eq!(
            state
                .selection()
                .mode()
                .unit,
            CopySelectionUnit::Line
        );
        state
            .screen_mut()
            .set_selection(Some(Selection {
                hidden: false,
                rectangle: true,
                mode_keys: ModeKeys::Vi,
                start_x: 2,
                start_y: 1,
                end_x: 1,
                end_y: 0,
                clip_x: 0,
                cell: Cell::default(),
            }));
        assert_eq!(
            state.select_line_unit(true),
            Some(LineSelectionUpdate {
                cursor: Some((0, 0)),
                update_selection: false,
            })
        );
        assert_eq!(
            (
                state
                    .selection()
                    .start(),
                state
                    .selection()
                    .end()
            ),
            (
                Point {
                    x: 0,
                    y: 0
                },
                Point {
                    x: 4,
                    y: 1
                }
            )
        );
        assert_eq!(
            state
                .selection()
                .anchor(),
            Point {
                x: 2,
                y: 1
            }
        );
        assert_eq!(
            state
                .selection()
                .mode()
                .line,
            CopyLineSelection::RightLeft
        );
        assert_eq!(
            state
                .selection()
                .mode()
                .dragging,
            CopyCursorDrag::StartSelection
        );
        assert!(
            !state
                .selection()
                .mode()
                .rectangle
        );
    }

    #[test]
    fn switching_selection_end_preserves_direction_and_history() {
        let (_core, mut state) = state::test_support::copy_state(8, 4);
        let mut grid = standalone_grid(8, 6, 0);
        grid.set_history_size(2);
        grid.set_height(4);
        state::test_support::install_backing(&mut state, &grid);
        state
            .selection_mut()
            .restore_endpoints(
                Point {
                    x: 3,
                    y: 1,
                },
                Point {
                    x: 7,
                    y: 4,
                },
            );
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::LeftRight;
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::EndSelection;
        assert!(state.other_end(true));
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
        assert_eq!(
            state
                .selection()
                .mode()
                .line,
            CopyLineSelection::RightLeft
        );
        assert_eq!(
            state
                .selection()
                .mode()
                .dragging,
            CopyCursorDrag::StartSelection
        );
        assert!(state.other_end(false));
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
            (0, 3, 1)
        );
        assert_eq!(
            state
                .selection()
                .mode()
                .line,
            CopyLineSelection::LeftRight
        );
    }

    #[test]
    fn rectangle_mode_returns_correction_without_moving_cursor() {
        let mut grid = standalone_grid(8, 2, 0);
        grid.set_cell(
            0,
            1,
            &Cell {
                character: Utf8Char::from_byte(b'x'),
                ..Cell::default()
            },
        );
        let (_core, mut state) = state::test_support::backed_state(&grid);
        *state
            .cursor_mut()
            .position_mut() = Point {
            x: 5,
            y: 1,
        };
        assert_eq!(state.set_rectangle(true, true), Some((1, 1)));
        assert!(
            state
                .selection()
                .mode()
                .rectangle
        );
        assert_eq!(state.set_rectangle(false, true), Some((0, 1)));
        assert!(
            !state
                .selection()
                .mode()
                .rectangle
        );
        assert_eq!(
            state
                .cursor()
                .position()
                .x,
            5
        );
    }

    #[test]
    fn clear_selection_resets_units_and_returns_cursor_correction() {
        let backing = standalone_grid(4, 2, 0);
        let (_core, mut state) = state::test_support::backed_state(&backing);
        *state
            .cursor_mut()
            .position_mut() = Point {
            x: 3,
            y: 1,
        };
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::StartSelection;
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::RightLeft;
        state
            .selection_mut()
            .mode_mut()
            .unit = CopySelectionUnit::Word;
        state
            .screen_mut()
            .set_selection(Some(Selection {
                hidden: false,
                rectangle: false,
                mode_keys: ModeKeys::Vi,
                start_x: 0,
                start_y: 0,
                end_x: 3,
                end_y: 1,
                clip_x: 0,
                cell: Cell::default(),
            }));
        assert_eq!(state.clear_selection(true), Some((0, 1)));
        assert!(
            state
                .screen()
                .selection()
                .is_none()
        );
        assert_eq!(
            state
                .selection()
                .mode()
                .dragging,
            CopyCursorDrag::None
        );
        assert_eq!(
            state
                .selection()
                .mode()
                .line,
            CopyLineSelection::None
        );
        assert_eq!(
            state
                .selection()
                .mode()
                .unit,
            CopySelectionUnit::Char
        );
        state
            .cursor_mut()
            .position_mut()
            .x = 0;
        assert_eq!(state.clear_selection(false), None);
    }
}
