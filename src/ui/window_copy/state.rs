use super::*;

#[derive(Default)]
pub struct CopyModeState {
    pub screen: Screen,
    pub(super) backing: CopyBacking,
    pub backing_written: i32,
    pub ictx: Option<Box<InputParser>>,
    pub sync_added: u32,
    pub sync_collected: u32,
    pub sync_generation: u32,
    pub viewmode: i32,
    cursor: CopyCursor,
    selection: CopySelection,
    pub modekeys: i32,
    pub scroll_exit: bool,
    pub hide_position: i32,
    pub(super) line_numbers: CopyLineNumberOverride,
    pub recentre_state: CopyRecentreState,
    pub recentre_line: u32,
    jump: CopyJumpState,
    pub(super) searchtype: CopySearchOrJump,
    pub searchdirection: i32,
    pub searchregex: i32,
    pub(super) searchstr: Option<BString>,
    pub(super) searchmark: Option<Box<[u8]>>,
    pub searchcount: i32,
    pub searchmore: i32,
    pub searchall: i32,
    pub searchx: i32,
    pub searchy: i32,
    pub searcho: i32,
    pub searchgen: u8,
    pub timeout: i32,
    pub drag_deadline_order: Option<DeadlineDispatchOrder>,
    pub refresh_deadline_order: Option<DeadlineDispatchOrder>,
    pub refresh_active: i32,
}

impl CopyModeState {
    /// Installs the display and deadline orders with the common copy/view-mode search defaults.
    pub(super) fn new(screen: Screen, modekeys: i32, orders: [DeadlineDispatchOrder; 2]) -> Self {
        Self {
            screen,
            modekeys,
            drag_deadline_order: Some(orders[0]),
            refresh_deadline_order: Some(orders[1]),
            searchx: -1,
            searchy: -1,
            searcho: -1,
            searchall: 1,
            line_numbers: CopyLineNumberOverride::Configured,
            ..Self::default()
        }
    }

    /// Copies the source grid, preserving the cursor mapping through trimming and reflow.
    pub(super) fn clone_backing(
        &self,
        core: &CoreState,
        source: &Screen,
        trim: bool,
        track_cursor: bool,
    ) -> (CopyBacking, (u32, u32)) {
        let source_grid = source.grid();
        let hint = self
            .screen
            .grid();
        let mut rows = source_grid.history_size + source_grid.height;
        if trim {
            while rows > source_grid.history_size {
                let Some(line) = source_grid.peek_line(rows - 1) else {
                    break;
                };
                if line.used_cell_count() != 0 {
                    break;
                }
                rows -= 1;
            }
        }
        let mut destination = CopyBacking::default();
        destination.init(core, source_grid.width, rows, source_grid.history_limit);
        let height = rows - source_grid.history_size;
        {
            let grid = destination.grid_mut();
            grid.flags
                .insert(GridFlags::HISTORY);
            grid.duplicate_lines(0, source_grid, 0, rows);
            grid.height = height;
            grid.history_size = source_grid.history_size;
            grid.history_scrolled = source_grid.history_scrolled;
        }
        if height > 0 && source.cursor_y >= height {
            destination.cursor_x = 0;
            destination.cursor_y = height - 1;
        } else {
            destination.cursor_x = source.cursor_x;
            destination.cursor_y = source.cursor_y;
        }
        let mut cursor = (destination.cursor_x, source_grid.history_size + destination.cursor_y);
        let wrapped = if track_cursor && hint.width != source_grid.width {
            Some(
                destination
                    .grid()
                    .wrap_position(cursor.0, cursor.1),
            )
        } else {
            None
        };
        destination.resize_cursor(hint.width, hint.height, true, false, false);
        if let Some((x, y)) = wrapped {
            cursor = destination
                .grid()
                .unwrap_position(x, y);
        }
        (destination, cursor)
    }

    pub(super) fn cursor(&self) -> &CopyCursor {
        &self.cursor
    }

    pub(super) fn cursor_mut(&mut self) -> &mut CopyCursor {
        &mut self.cursor
    }

    pub(super) fn restore_scroll_column(&mut self) {
        self.cursor
            .restore_column(
                self.backing
                    .grid(),
            );
    }

    pub(super) fn position(&self) -> Point {
        self.cursor
            .position()
    }
    pub(super) fn history_offset(&self) -> u32 {
        self.cursor
            .history_offset()
    }

    pub(super) fn scroll_to_offset(&mut self, offset: u32) {
        self.cursor
            .scroll_to_offset(offset);
    }

    pub(super) fn selection(&self) -> &CopySelection {
        &self.selection
    }
    pub(super) fn selection_mut(&mut self) -> &mut CopySelection {
        &mut self.selection
    }

    pub(super) fn synchronize_selection(&mut self, vi_mode: bool, no_reset: bool) -> Option<VisibleSelection> {
        self.selection
            .synchronize_selection(
                &mut self.screen,
                &self.cursor,
                self.backing
                    .grid(),
                vi_mode,
                no_reset,
            )
    }

    pub(super) fn apply_selection(
        &mut self,
        visible: VisibleSelection,
        cell: Cell,
        clip_x: u32,
        may_redraw: bool,
    ) -> Option<(u32, u32)> {
        let selection = Selection {
            hidden: false,
            rectangle: self
                .selection
                .mode()
                .rectangle,
            mode_keys: ModeKeys::from(self.modekeys),
            start_x: visible
                .start
                .0,
            start_y: visible
                .start
                .1,
            end_x: visible
                .end
                .0,
            end_y: visible
                .end
                .1,
            clip_x,
            cell,
        };
        self.selection
            .apply_selection(&mut self.screen, &self.cursor, selection, may_redraw)
    }

    pub(super) fn start_mouse_selection(
        &mut self,
        cursor: (u32, u32),
        position: Option<(bool, bool)>,
    ) -> MouseSelectionStart {
        self.selection
            .start_mouse_selection(
                self.backing
                    .grid(),
                &self.cursor,
                cursor,
                position,
            )
    }

    pub(super) fn word_drag_cursor(&self, grid: &Grid) -> Option<(u32, u32)> {
        self.selection
            .word_drag_cursor(&self.cursor, grid)
    }

    pub(super) fn drag_scroll_direction(
        &self,
        old_cursor: (u32, u32),
        mouse_y: u32,
        height: u32,
    ) -> Option<bool> {
        self.selection
            .drag_scroll_direction(&self.cursor, old_cursor, mouse_y, height)
    }

    pub(super) fn clear_selection(&mut self, vi_mode: bool) -> Option<(u32, u32)> {
        self.selection
            .clear_selection(
                &mut self.screen,
                &self.cursor,
                self.backing
                    .grid(),
                vi_mode,
            )
    }

    pub(super) fn other_end(&mut self, vi_mode: bool) -> bool {
        self.selection
            .other_end(
                &self.screen,
                &mut self.cursor,
                self.backing
                    .grid(),
                vi_mode,
            )
    }

    pub(super) fn set_rectangle(&mut self, enabled: bool, vi_mode: bool) -> Option<(u32, u32)> {
        self.selection
            .set_rectangle(
                &self.cursor,
                self.backing
                    .grid(),
                enabled,
                vi_mode,
            )
    }

    pub(super) fn select_line_unit(&mut self, vi_mode: bool) -> Option<LineSelectionUpdate> {
        self.selection
            .select_line_unit(
                &self.screen,
                &self.cursor,
                self.backing
                    .grid(),
                vi_mode,
            )
    }

    pub(super) fn cursor_motion(&self, grid: &Grid, motion: CopyMotion<'_>, vi_mode: bool) -> CopyCursorMove {
        let rectangle = self
            .screen
            .sel
            .is_some()
            && self
                .selection()
                .mode()
                .rectangle;
        self.cursor
            .cursor_motion(grid, motion, vi_mode, rectangle)
    }

    pub(super) fn acquire_cursor(&self, grid: &Grid, column: u32, row: u32, upward: bool) -> CopyCursorMove {
        self.cursor
            .acquire_cursor(grid, column, row, upward)
    }

    pub(super) fn update_cursor(&mut self, column: u32, row: u32, vi_mode: bool) -> (u32, u32) {
        self.cursor
            .update_cursor(
                self.backing
                    .grid(),
                column,
                row,
                vi_mode,
                self.selection()
                    .mode()
                    .rectangle,
                self.screen
                    .grid()
                    .height,
            )
    }

    pub(super) fn should_swap_line_end(&self, grid: &Grid, upward: bool) -> bool {
        let row = self
            .cursor
            .visible_row(
                grid,
                self.cursor
                    .position()
                    .y,
            );
        if upward {
            self.selection()
                .mode()
                .line
                == CopyLineSelection::LeftRight
                && row
                    == self
                        .selection()
                        .start()
                        .y
        } else {
            self.selection()
                .mode()
                .line
                == CopyLineSelection::RightLeft
                && row
                    == self
                        .selection()
                        .end()
                        .y
        }
    }

    pub(super) fn prepare_vertical_move(&mut self, upward: bool) -> (bool, bool) {
        let grid = self
            .backing
            .grid();
        let rectangle = self
            .screen
            .sel
            .is_some()
            && self
                .selection()
                .mode()
                .rectangle;
        if !rectangle {
            let row = self
                .cursor
                .visible_row(
                    grid,
                    self.cursor
                        .position()
                        .y,
                );
            self.cursor
                .remember_column(grid.line_length(row));
        }
        (rectangle, self.should_swap_line_end(grid, upward))
    }

    pub(super) fn scroll_cursor(&self, upward: bool) -> Option<(u32, u32)> {
        self.cursor
            .scroll_cursor(
                upward,
                self.screen
                    .grid()
                    .height,
            )
    }

    pub(super) fn vertical_move(
        &mut self,
        upward: bool,
        scroll_only: bool,
        rectangle: bool,
    ) -> CopyVerticalMove {
        self.cursor
            .vertical_move(
                upward,
                scroll_only,
                rectangle,
                self.screen
                    .grid()
                    .height,
            )
    }

    pub(super) fn vertical_redraw(&self, upward: bool) -> Option<(u32, u32)> {
        self.cursor
            .vertical_redraw(
                upward,
                self.screen
                    .grid()
                    .height,
            )
    }

    pub(super) fn vertical_correction(&self, grid: &Grid) -> Option<(u32, u32)> {
        self.cursor
            .vertical_correction(grid)
    }

    pub(super) fn line_selection_cursor(&self, grid: &Grid) -> Option<(u32, u32)> {
        let position = self
            .cursor
            .position();
        match self
            .selection()
            .mode()
            .line
        {
            CopyLineSelection::LeftRight => {
                let column = if self
                    .selection()
                    .mode()
                    .rectangle
                {
                    grid.width
                } else {
                    grid.line_length(
                        self.cursor
                            .visible_row(grid, position.y),
                    )
                };
                Some((column, position.y))
            }
            CopyLineSelection::RightLeft => Some((0, position.y)),
            CopyLineSelection::None => None,
        }
    }

    pub(super) fn move_to_visible_line(&mut self, target: CopyRecentreTarget) {
        self.cursor
            .move_to_visible_line(
                target,
                self.screen
                    .grid()
                    .height,
            );
    }

    pub(super) fn move_to_history_edge(&mut self, top: bool, vi_mode: bool) -> (u32, Option<i32>) {
        let old_scroll = self
            .cursor
            .move_to_history_edge(
                self.backing
                    .grid(),
                top,
                vi_mode,
                self.screen
                    .grid()
                    .height,
            );
        let search_regex = (self
            .searchmark
            .is_some()
            && self.timeout == 0)
            .then_some(self.searchregex);
        (old_scroll, search_regex)
    }

    pub(super) fn recentre_scroll(&mut self) -> (bool, u32) {
        let grid = self
            .backing
            .grid();
        let position = self
            .cursor
            .position();
        let backing_row = self
            .cursor
            .visible_row(grid, position.y);
        if self.recentre_line != backing_row {
            self.recentre_state = CopyRecentreState::Middle;
            self.recentre_line = backing_row;
        }
        let last_row = self
            .screen
            .grid()
            .height
            - 1;
        let target_row = match self.recentre_state {
            CopyRecentreState::Middle => {
                self.recentre_state = CopyRecentreState::Top;
                last_row / 2
            }
            CopyRecentreState::Top => {
                self.recentre_state = CopyRecentreState::Bottom;
                0
            }
            CopyRecentreState::Bottom => {
                self.recentre_state = CopyRecentreState::Middle;
                last_row
            }
        };
        if position.y > target_row {
            (true, position.y - target_row)
        } else {
            (false, target_row - position.y)
        }
    }

    pub(super) fn restore_recentred_cursor(&mut self, old_row: u32, old_scroll: u32) {
        self.cursor
            .restore_recentred_cursor(old_row, old_scroll);
    }

    pub(super) fn paragraph_position(&self, grid: &Grid, forward: bool) -> (u32, u32) {
        self.cursor
            .paragraph_position(
                grid,
                forward,
                self.screen
                    .grid()
                    .height,
            )
    }

    pub(super) fn goto_line(&mut self, line: i32, absolute: bool) {
        self.cursor
            .goto_line(
                self.backing
                    .grid(),
                line,
                absolute,
            );
    }

    pub(super) fn move_to_prompt(&mut self, forward: bool, start_output: bool) -> bool {
        self.cursor
            .move_to_prompt(
                self.backing
                    .grid(),
                forward,
                start_output,
            )
    }

    pub(super) fn jump(&self) -> &CopyJumpState {
        &self.jump
    }

    pub(super) fn jump_mut(&mut self) -> &mut CopyJumpState {
        &mut self.jump
    }

    pub(super) fn jump_position(
        &self,
        grid: &Grid,
        target: &Utf8Char,
        jump: CopyJump,
        one_more: bool,
    ) -> Option<(u32, u32)> {
        let cursor = Point {
            x: self
                .position()
                .x,
            y: self.visible_row(
                grid,
                self.position()
                    .y,
            ),
        };
        self.jump
            .position(grid, cursor, target, jump, one_more)
    }

    pub(super) fn jump_movement(
        &self,
        grid: &Grid,
        target: &Utf8Char,
        jump: CopyJump,
        one_more: bool,
    ) -> Option<CopyCursorMove> {
        let (column, row) = self.jump_position(grid, target, jump, one_more)?;
        let upward = matches!(jump, CopyJump::Backward | CopyJump::ToBackward);
        Some(self.acquire_cursor(grid, column, row, upward))
    }
    #[inline]
    pub(super) fn visible_row(&self, grid: &Grid, row: u32) -> u32 {
        self.cursor
            .visible_row(grid, row)
    }

    pub(super) fn sync_snapshot(&mut self, source: &Grid) {
        self.sync_added = source.scroll_added;
        self.sync_collected = source.scroll_collected;
        self.sync_generation = source.scroll_generation;
    }

    pub(super) fn sync_backing(&mut self, source: &Screen) -> bool {
        let destination = &mut self.backing;
        let source_grid = source.grid();
        let old_history_size = destination
            .grid()
            .history_size;
        let new_history_size = source_grid.history_size;
        if source_grid.width
            != destination
                .grid()
                .width
            || source_grid.height
                != destination
                    .grid()
                    .height
            || source_grid.scroll_generation != self.sync_generation
        {
            return false;
        }

        // A long-lived pane can scroll through u32::MAX lines without resetting these counters.
        let added = source_grid
            .scroll_added
            .wrapping_sub(self.sync_added);
        let collected = source_grid
            .scroll_collected
            .wrapping_sub(self.sync_collected);
        if added > INT_MAX as u32
            || collected > INT_MAX as u32
            || collected > old_history_size
            || old_history_size + added - collected != new_history_size
        {
            return false;
        }

        let kept = old_history_size - collected;
        let destination_height = {
            let destination_grid = destination.grid_mut();
            if added == 0 && collected == 0 {
                destination_grid.duplicate_lines(
                    destination_grid.history_size,
                    source_grid,
                    source_grid.history_size,
                    source_grid.height,
                );
            } else {
                if collected > 0 {
                    // The old history size is still installed here because trimming relies on it.
                    destination_grid.trim_history(collected);
                }
                if new_history_size + source_grid.height != old_history_size + source_grid.height - collected {
                    destination_grid.set_line_count(new_history_size + source_grid.height);
                }
                destination_grid.history_size = new_history_size;
                if added > 0 {
                    destination_grid.duplicate_lines(kept, source_grid, kept, added);
                }
                destination_grid.duplicate_lines(
                    new_history_size,
                    source_grid,
                    new_history_size,
                    source_grid.height,
                );
            }
            destination_grid.history_scrolled = source_grid.history_scrolled;
            destination_grid.height
        };
        if destination_height > 0 && source.cursor_y >= destination_height {
            destination.cursor_x = 0;
            destination.cursor_y = destination_height - 1;
        } else {
            destination.cursor_x = source.cursor_x;
            destination.cursor_y = source.cursor_y;
        }
        true
    }

    pub(super) fn scroll_to(&mut self, x: u32, y: u32) -> bool {
        self.cursor
            .scroll_to(
                self.backing
                    .grid(),
                x,
                y,
            )
    }

    pub(super) fn visible_lines(&self, grid: &Grid) -> (u32, u32) {
        let mut start = grid.history_size - self.history_offset();
        while start > 0
            && grid
                .line(start - 1)
                .flags
                .contains(LineFlags::WRAPPED)
        {
            start -= 1;
        }
        (start, grid.history_size - self.history_offset() + grid.height)
    }

    pub(super) fn search_mark_index(&self, grid: &Grid, x: u32, y: u32) -> Option<u32> {
        let first_row = grid.history_size - self.history_offset();
        if y < first_row || grid.height == 0 || y - first_row >= grid.height {
            return None;
        }
        Some((y - first_row) * grid.width + x)
    }

    pub(super) fn move_after_search_mark(&self, grid: &Grid, x: &mut u32, y: &mut u32, wrap: bool) {
        let Some(start) = self.search_mark_index(grid, *x, *y) else {
            return;
        };
        let marks = self
            .searchmark
            .as_deref()
            .expect("search marks initialized");
        if marks[start as usize] == 0 {
            return;
        }

        while let Some(index) = self.search_mark_index(grid, *x, *y) {
            if marks[index as usize] != marks[start as usize] {
                break;
            }
            if !wrap && *x == grid.width - 1 && *y == grid.history_size + grid.height - 1 {
                break;
            }
            window_copy_move_right(grid, x, y, i32::from(wrap));
        }
    }

    pub(super) fn mark_search_match(&mut self, grid: &Grid, x: u32, y: u32, mut width: u32, regex: bool) -> u32 {
        let Some(start) = self.search_mark_index(grid, x, y) else {
            return width;
        };
        width = window_copy_clip_width(width, start, grid.width, grid.height);
        let mut marked_width = width;
        let mut index = start;
        let marks = self
            .searchmark
            .as_deref_mut()
            .expect("search marks initialized");
        while index < start + marked_width {
            if !regex {
                let cell = grid.cell(x + (index - start), y);
                if cell
                    .flags
                    .contains(CellFlags::TAB)
                {
                    marked_width += u32::from(
                        cell.character
                            .width()
                            - 1,
                    );
                }
                marked_width = window_copy_clip_width(marked_width, start, grid.width, grid.height);
            }
            if marks[index as usize] == 0 {
                marks[index as usize] = self.searchgen;
            }
            index += 1;
        }
        if self.searchgen == UCHAR_MAX as u8 {
            self.searchgen = 1;
        } else {
            self.searchgen += 1;
        }
        marked_width
    }

    fn search_match_bounds(&self, grid: &Grid, at: u32) -> (u32, u32) {
        let last = grid.height * grid.width - 1;
        let marks = self
            .searchmark
            .as_deref()
            .expect("search marks initialized");
        let mark = marks[at as usize];
        let mut start = at;
        let mut end = at;
        while start != 0 && marks[start as usize] == mark {
            start -= 1;
        }
        if marks[start as usize] != mark {
            start += 1;
        }
        while end != last && marks[end as usize] == mark {
            end += 1;
        }
        if marks[end as usize] != mark {
            end -= 1;
        }
        (start, end)
    }

    pub(super) fn search_match_at_cursor(&self, grid: &Grid) -> Option<BString> {
        let marks = self
            .searchmark
            .as_deref()?;
        let cursor_y = self.visible_row(
            grid,
            self.position()
                .y,
        );
        let mut at = self.search_mark_index(
            grid,
            self.position()
                .x,
            cursor_y,
        )?;
        if marks[at as usize] == 0 {
            if at == 0 {
                return None;
            }
            at -= 1;
            if marks[at as usize] == 0 {
                return None;
            }
        }

        let (start, end) = self.search_match_bounds(grid, at);
        let mut bytes = Vec::new();
        for index in start..=end {
            let row = index / grid.width;
            let column = index % grid.width;
            let cell = grid.cell(column, grid.history_size - self.history_offset() + row);
            if cell
                .flags
                .contains(CellFlags::TAB)
            {
                bytes.push(b'\t');
            } else if !cell
                .flags
                .contains(CellFlags::PADDING)
            {
                bytes.extend_from_slice(
                    cell.character
                        .as_bytes(),
                );
            }
        }
        if bytes.is_empty() { None } else { Some(bytes.into()) }
    }

    pub(super) fn line_number_mode(&self, core: &CoreState, owner: OptionOwner) -> CopyLineNumberMode {
        if self.line_numbers == CopyLineNumberOverride::Off {
            return CopyLineNumberMode::Off;
        }
        // C narrows the option to int before dispatching the mode.
        let mode = option_number(core, owner, b"copy-mode-line-numbers") as i32;
        if self.line_numbers == CopyLineNumberOverride::Forced && mode == CopyLineNumberMode::Off as i32 {
            return CopyLineNumberMode::Default;
        }
        match mode {
            0 => CopyLineNumberMode::Off,
            1 => CopyLineNumberMode::Default,
            2 => CopyLineNumberMode::Absolute,
            3 => CopyLineNumberMode::Relative,
            4 => CopyLineNumberMode::Hybrid,
            _ => crate::fatalx!("bad line number mode"),
        }
    }

    pub(super) fn line_numbers_are_absolute(&self, core: &CoreState, owner: OptionOwner) -> bool {
        match self.line_number_mode(core, owner) {
            CopyLineNumberMode::Absolute | CopyLineNumberMode::Relative | CopyLineNumberMode::Hybrid => true,
            CopyLineNumberMode::Off | CopyLineNumberMode::Default => false,
        }
    }

    pub(super) fn line_numbers_active(&self, core: &CoreState, owner: OptionOwner) -> bool {
        self.line_number_mode(core, owner) != CopyLineNumberMode::Off
    }

    pub(super) fn line_number_width(&self, grid: &Grid, core: &CoreState, owner: OptionOwner) -> u32 {
        if !self.line_numbers_active(core, owner) {
            return 0;
        }
        let mut lines = grid.history_size + grid.height + 1;
        let mut digits = 1;
        while lines >= 10 {
            lines /= 10;
            digits += 1;
        }
        digits.max(3) + 1
    }

    pub(super) fn cursor_offset(
        &self,
        grid: &Grid,
        core: &CoreState,
        owner: OptionOwner,
        cursor_x: u32,
        width: u32,
    ) -> u32 {
        let line_number_width = self.line_number_width(grid, core, owner);
        if line_number_width == 0 {
            return cursor_x;
        }
        let content_width = if line_number_width >= width {
            1
        } else {
            width - line_number_width
        };
        if cursor_x >= content_width {
            width - 1
        } else {
            line_number_width + cursor_x
        }
    }

    pub(super) fn cursor_unoffset(
        &self,
        grid: &Grid,
        core: &CoreState,
        owner: OptionOwner,
        visible_x: u32,
        width: u32,
    ) -> u32 {
        let line_number_width = self.line_number_width(grid, core, owner);
        if line_number_width == 0 {
            return visible_x;
        }
        let content_width = if line_number_width >= width {
            1
        } else {
            width - line_number_width
        };
        if visible_x < line_number_width {
            return 0;
        }
        (visible_x - line_number_width).min(content_width - 1)
    }

    pub(super) fn cursor_limit(&self, grid: &Grid, row: u32, allow_one_more: bool, vi_mode: bool) -> u32 {
        CopyCursor::limit(grid, row, allow_one_more, vi_mode)
    }

    pub(super) fn start_selection(&mut self) {
        let grid = self
            .backing
            .grid();
        let position = self
            .cursor
            .position();
        self.selection
            .start_at(Point {
                x: position.x,
                y: self
                    .cursor
                    .visible_row(grid, position.y),
            });
    }

    pub(super) fn set_mark(&mut self) {
        let grid = self
            .backing
            .grid();
        self.jump
            .set_mark(Point {
                x: self
                    .position()
                    .x,
                y: self.visible_row(
                    grid,
                    self.position()
                        .y,
                ),
            });
    }

    pub(super) fn jump_to_mark(&mut self) {
        let old_x = self
            .position()
            .x;
        let old_y = self.visible_row(
            self.backing
                .grid(),
            self.position()
                .y,
        );
        let mark = self
            .jump
            .exchange_mark(Point {
                x: old_x,
                y: old_y,
            });
        self.cursor_mut()
            .position_mut()
            .x = mark.x;
        let history_size = self
            .backing
            .grid()
            .history_size;
        if mark.y < history_size {
            self.cursor_mut()
                .position_mut()
                .y = 0;
            self.scroll_to_offset(history_size - mark.y);
        } else {
            self.cursor_mut()
                .position_mut()
                .y = mark.y - history_size;
            self.scroll_to_offset(0);
        }
    }

    pub(super) fn word_at(&self, core: &CoreState, grid: &Grid, x: u32, y: u32) -> Option<CString> {
        format_grid_word(core, grid, x, self.visible_row(grid, y))
    }

    pub(super) fn line_at(&self, grid: &Grid, y: u32) -> Option<CString> {
        format_grid_line(grid, self.visible_row(grid, y))
    }

    pub(super) fn hyperlink_at(&self, grid: &Grid, pane_screen: &Screen, x: u32, y: u32) -> Option<CString> {
        format_grid_hyperlink(grid, x, grid.history_size + y, pane_screen)
    }

    pub(super) fn mouse_selection_position(
        &self,
        grid: &Grid,
        core: &CoreState,
        owner: OptionOwner,
        x: u32,
        y: u32,
    ) -> Option<(bool, bool)> {
        self.screen
            .sel
            .as_ref()?;
        let screen_grid = self
            .screen
            .grid();
        let screen_width = screen_grid.width;
        let screen_top = grid.history_size - self.history_offset();
        let start_x = self.cursor_offset(
            grid,
            core,
            owner,
            self.selection()
                .start()
                .x,
            screen_width,
        );
        if self
            .selection()
            .start()
            .y
            >= screen_top
            && self
                .selection()
                .start()
                .y
                - screen_top
                < screen_grid.height
            && x == start_x
            && y == self
                .selection()
                .start()
                .y
                - screen_top
        {
            return Some((true, false));
        }
        let end_x = self.cursor_offset(
            grid,
            core,
            owner,
            self.selection()
                .end()
                .x,
            screen_width,
        );
        if self
            .selection()
            .end()
            .y
            >= screen_top
            && self
                .selection()
                .end()
                .y
                - screen_top
                < screen_grid.height
            && x == end_x
            && y == self
                .selection()
                .end()
                .y
                - screen_top
        {
            return Some((false, true));
        }
        let cursor_x = self.cursor_offset(
            grid,
            core,
            owner,
            self.position()
                .x,
            screen_width,
        );
        if (x != cursor_x
            || y != self
                .position()
                .y)
            && !self
                .screen
                .check_selection(x, y)
        {
            return None;
        }

        let mouse_x = self.cursor_unoffset(grid, core, owner, x, screen_width);
        let row_width = i128::from(screen_width) + 1;
        let mouse_position = (i128::from(screen_top) + i128::from(y)) * row_width + i128::from(mouse_x);
        let start_position = i128::from(
            self.selection()
                .start()
                .y,
        ) * row_width
            + i128::from(
                self.selection()
                    .start()
                    .x,
            );
        let end_position = i128::from(
            self.selection()
                .end()
                .y,
        ) * row_width
            + i128::from(
                self.selection()
                    .end()
                    .x,
            );
        let on_start = (mouse_position - start_position).abs() <= (mouse_position - end_position).abs();
        Some((on_start, !on_start))
    }

    pub(super) fn previous_matching_bracket(&self, grid: &Grid) -> MatchingBracketMove {
        const OPENING: &[u8; 3] = b"{[(";
        const CLOSING: &[u8; 3] = b"}])";

        let mut column = self
            .position()
            .x;
        let mut row = self.visible_row(
            grid,
            self.position()
                .y,
        );
        let mut line_length = grid.line_length(row);
        if line_length == 0 {
            return MatchingBracketMove::None;
        }
        let mut tried_previous_cell = false;
        loop {
            let cell = grid.cell(column, row);
            let closing_index = if cell
                .character
                .len()
                == 1
                && !cell
                    .flags
                    .contains(CellFlags::PADDING)
            {
                CLOSING
                    .iter()
                    .position(|byte| {
                        *byte
                            == cell
                                .character
                                .first_byte()
                    })
            } else {
                None
            };
            let Some(closing_index) = closing_index else {
                if self.modekeys != MODEKEY_EMACS {
                    return MatchingBracketMove::None;
                }
                if !tried_previous_cell && column > 0 {
                    column -= 1;
                    tried_previous_cell = true;
                    continue;
                }
                return MatchingBracketMove::PreviousWord;
            };

            let opening = OPENING[closing_index];
            let closing = CLOSING[closing_index];
            let mut depth = 1;
            loop {
                if column == 0 {
                    if row == 0 {
                        return MatchingBracketMove::None;
                    }
                    loop {
                        row -= 1;
                        line_length = grid.line_length(row);
                        if line_length != 0 || row == 0 {
                            break;
                        }
                    }
                    if line_length == 0 {
                        return MatchingBracketMove::None;
                    }
                    column = line_length - 1;
                } else {
                    column -= 1;
                }
                let cell = grid.cell(column, row);
                if cell
                    .character
                    .len()
                    == 1
                    && !cell
                        .flags
                        .contains(CellFlags::PADDING)
                {
                    let byte = cell
                        .character
                        .first_byte();
                    if byte == closing {
                        depth += 1;
                    } else if byte == opening {
                        depth -= 1;
                    }
                }
                if depth == 0 {
                    return MatchingBracketMove::Position(column, row);
                }
            }
        }
    }

    pub(super) fn next_matching_bracket(&self, grid: &Grid) -> MatchingBracketMove {
        const OPENING: &[u8; 3] = b"{[(";
        const CLOSING: &[u8; 3] = b"}])";

        let mut column = self
            .position()
            .x;
        let mut row = self.visible_row(
            grid,
            self.position()
                .y,
        );
        let mut line_length = grid.line_length(row);
        let last_row = grid.history_size + grid.height - 1;
        if line_length == 0 {
            return MatchingBracketMove::None;
        }
        let mut tried_next_cell = false;
        loop {
            let cell = grid.cell(column, row);
            let byte = (cell
                .character
                .len()
                == 1
                && !cell
                    .flags
                    .contains(CellFlags::PADDING))
            .then(|| {
                cell.character
                    .first_byte()
            });
            if self.modekeys == MODEKEY_VI && byte.is_some_and(|byte| CLOSING.contains(&byte)) {
                return MatchingBracketMove::ViClosing(
                    self.position()
                        .x,
                    self.visible_row(
                        grid,
                        self.position()
                            .y,
                    ),
                );
            }
            let opening_index = byte.and_then(|byte| {
                OPENING
                    .iter()
                    .position(|opening| *opening == byte)
            });
            let Some(opening_index) = opening_index else {
                if self.modekeys == MODEKEY_EMACS {
                    if !tried_next_cell && column <= line_length {
                        column += 1;
                        tried_next_cell = true;
                        continue;
                    }
                    return MatchingBracketMove::NextWordEnd;
                }
                if column > line_length {
                    if row == last_row {
                        return MatchingBracketMove::None;
                    }
                    let line = grid.line(row);
                    if !line
                        .flags
                        .contains(LineFlags::WRAPPED)
                        || line.stored_cell_count() > grid.width
                    {
                        return MatchingBracketMove::None;
                    }
                    column = 0;
                    row += 1;
                    line_length = grid.line_length(row);
                } else {
                    column += 1;
                }
                continue;
            };

            let opening = OPENING[opening_index];
            let closing = CLOSING[opening_index];
            let mut depth = 1;
            loop {
                if column > line_length {
                    if row == last_row {
                        return MatchingBracketMove::None;
                    }
                    column = 0;
                    row += 1;
                    line_length = grid.line_length(row);
                } else {
                    column += 1;
                }
                let cell = grid.cell(column, row);
                if cell
                    .character
                    .len()
                    == 1
                    && !cell
                        .flags
                        .contains(CellFlags::PADDING)
                {
                    let byte = cell
                        .character
                        .first_byte();
                    if byte == opening {
                        depth += 1;
                    } else if byte == closing {
                        depth -= 1;
                    }
                }
                if depth == 0 {
                    return MatchingBracketMove::Position(column, row);
                }
            }
        }
    }
}

pub(super) enum MatchingBracketMove {
    None,
    Position(u32, u32),
    PreviousWord,
    NextWordEnd,
    ViClosing(u32, u32),
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::CopyModeState;
    use crate::config::options::OptionDef;
    use std::rc::Rc;

    pub(crate) fn copy_state(width: u32, height: u32) -> (crate::app::core::CoreOwner, CopyModeState) {
        let core = crate::app::core::test_core();
        let definition = OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
        core.global_options()
            .borrow_mut()
            .set_default(&core, definition);
        let mut state = CopyModeState::default();
        state
            .screen
            .init(&core, width, height, 0);
        state
            .backing
            .init(&core, width, height, 0);
        (core, state)
    }

    /// Copies an existing algorithm fixture into the mode-owned backing, preserving all grid metadata.
    pub(crate) fn install_backing(state: &mut CopyModeState, source: &crate::terminal::grid::Grid) {
        let destination = state
            .backing
            .grid_mut();
        let rows = source.history_size + source.height;
        *destination = crate::terminal::grid::Grid::new(
            Rc::clone(source.utf8()),
            source.width,
            source.height,
            source.history_limit,
        );
        destination.set_line_count(rows);
        destination.history_size = source.history_size;
        destination.duplicate_lines(0, source, 0, rows);
        destination.history_scrolled = source.history_scrolled;
        destination.flags = source.flags;
        destination.scroll_added = source.scroll_added;
        destination.scroll_collected = source.scroll_collected;
        destination.scroll_generation = source.scroll_generation;
    }

    /// An otherwise empty algorithm state with an owned copy of a grid fixture.
    pub(crate) fn backed_state(
        source: &crate::terminal::grid::Grid,
    ) -> (crate::app::core::CoreOwner, CopyModeState) {
        let (core, mut state) = copy_state(source.width, source.height);
        state.screen = crate::terminal::screen::Screen::default();
        install_backing(&mut state, source);
        (core, state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod construction {
        use super::*;

        /// The fields shared by an empty state and a newly installed copy/view mode.
        fn assert_empty_components(state: &CopyModeState) {
            assert_eq!(
                state
                    .backing
                    .cursor_x,
                0
            );
            assert_eq!(
                state
                    .backing
                    .cursor_y,
                0
            );
            assert_eq!(state.backing_written, 0);
            assert!(
                state
                    .ictx
                    .is_none()
            );
            assert_eq!([state.sync_added, state.sync_collected, state.sync_generation], [0; 3]);
            assert_eq!(state.viewmode, 0);
            assert_eq!(
                state
                    .cursor()
                    .position(),
                Point::default()
            );
            assert_eq!(
                state
                    .cursor()
                    .history_offset(),
                0
            );
            assert_eq!(
                state
                    .cursor()
                    .desired_column(),
                (0, 0)
            );
            assert_eq!(
                state
                    .selection()
                    .start(),
                Point::default()
            );
            assert_eq!(
                state
                    .selection()
                    .end(),
                Point::default()
            );
            assert_eq!(
                state
                    .selection()
                    .original_start(),
                Point::default()
            );
            assert_eq!(
                state
                    .selection()
                    .original_end(),
                Point::default()
            );
            assert_eq!(
                state
                    .selection()
                    .anchor(),
                Point::default()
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
            assert!(
                !state
                    .selection()
                    .mode()
                    .rectangle
            );
            assert!(!state.scroll_exit);
            assert_eq!(state.hide_position, 0);
            assert_eq!(
                state
                    .selection()
                    .mode()
                    .unit,
                CopySelectionUnit::Char
            );
            assert_eq!(state.recentre_state, CopyRecentreState::Top);
            assert_eq!(state.recentre_line, 0);
            assert!(
                state
                    .selection()
                    .separators()
                    .is_none()
            );
            assert_eq!(
                state
                    .jump()
                    .repeat(false),
                None
            );
            assert_eq!(
                state
                    .jump()
                    .mark(),
                Point::default()
            );
            assert!(
                !state
                    .jump()
                    .mark_visible()
            );
            assert_eq!(state.searchdirection, 0);
            assert!(
                state
                    .searchmark
                    .is_none()
            );
            assert_eq!([state.searchcount, state.searchmore, state.timeout, state.refresh_active], [0; 4]);
            assert_eq!(state.searchgen, 0);
        }

        /// Given no mode resources, when defaulted, then every state field retains its empty value.
        #[test]
        fn defaults_keep_empty_components_and_zero_search_coordinates() {
            // Given / When
            let state = CopyModeState::default();

            // Then
            assert_empty_components(&state);
            assert_eq!(state.modekeys, 0);
            assert_eq!(state.line_numbers, CopyLineNumberOverride::Off);
            assert_eq!(state.searchtype, CopySearchOrJump::Off);
            assert_eq!(state.searchregex, 0);
            assert!(
                state
                    .searchstr
                    .is_none()
            );
            assert_eq!([state.searchx, state.searchy, state.searcho, state.searchall], [0; 4]);
            assert_eq!(state.drag_deadline_order, None);
            assert_eq!(state.refresh_deadline_order, None);
            assert_eq!(
                (
                    state
                        .screen
                        .cursor_x,
                    state
                        .screen
                        .cursor_y
                ),
                (0, 0)
            );
            assert!(
                state
                    .screen
                    .title
                    .is_empty()
            );
            assert!(
                state
                    .screen
                    .sel
                    .is_none()
            );
            assert!(
                state
                    .screen
                    .hyperlinks
                    .is_none()
            );
            assert!(
                state
                    .screen
                    .write_list
                    .is_empty()
            );
            assert!(
                state
                    .screen
                    .mode
                    .is_empty()
            );
        }

        /// Given the common mode initializer, when installed, then search sentinels differ from Default only
        /// where the initializer explicitly overrides them; the display and deadline orders are retained.
        #[test]
        fn mode_initialization_keeps_display_orders_and_search_sentinels() {
            // Given
            let (core, fixture) = test_support::copy_state(8, 4);
            let drag_order = core
                .allocate_deadline_order()
                .unwrap();
            let refresh_order = core
                .allocate_deadline_order()
                .unwrap();

            // When
            let state = CopyModeState::new(fixture.screen, MODEKEY_VI, [drag_order, refresh_order]);

            // Then
            assert_empty_components(&state);
            assert_eq!(state.modekeys, MODEKEY_VI);
            assert_eq!(state.line_numbers, CopyLineNumberOverride::Configured);
            assert_eq!(state.searchtype, CopySearchOrJump::Off);
            assert_eq!(state.searchregex, 0);
            assert!(
                state
                    .searchstr
                    .is_none()
            );
            assert_eq!([state.searchx, state.searchy, state.searcho, state.searchall], [-1, -1, -1, 1]);
            assert_eq!(state.drag_deadline_order, Some(drag_order));
            assert_eq!(state.refresh_deadline_order, Some(refresh_order));
            assert_eq!(
                (
                    state
                        .screen
                        .grid()
                        .width,
                    state
                        .screen
                        .grid()
                        .height
                ),
                (8, 4)
            );
        }
    }
}
