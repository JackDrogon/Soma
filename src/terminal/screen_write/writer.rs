#![allow(unsafe_code)]

use super::*;
use crate::mux::window::window_pane_find_by_id;

/// State retained between exclusive borrows of the target screen.
#[derive(Debug, Default)]
pub struct WriterState {
    dispatch: TtyDispatch,
    collect: CollectBuffer,
    flush: FlushState,
}
/// Screen mutation and its explicit terminal-emission boundaries.
pub struct ScreenWriter<'screen> {
    core: &'screen crate::app::core::CoreState,
    state: WriterState,
    pub screen: &'screen mut Screen,
}

impl<'screen> ScreenWriter<'screen> {
    pub(crate) fn resume(
        core: &'screen crate::app::core::CoreState,
        screen: &'screen mut Screen,
        state: WriterState,
    ) -> Self {
        if screen
            .write_list
            .is_empty()
        {
            screen.reset_write_lines();
        }
        Self {
            core,
            state,
            screen,
        }
    }

    pub fn start_pane(
        core: &'screen crate::app::core::CoreState,
        key: PaneKey,
        screen: &'screen mut Screen,
    ) -> Self {
        let (id, x, y) = core.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("writer pane is registered");
            (pane.id, pane.xoff, pane.yoff)
        });
        let state = WriterState {
            dispatch: TtyDispatch::for_pane(key),
            ..WriterState::default()
        };
        let writer = Self::resume(core, screen, state);
        let grid = writer
            .screen
            .grid();
        crate::log_debug!(
            "screen_write_start_pane: size {}x{}, pane %{} (at {},{})",
            grid.width,
            grid.height,
            id.get(),
            x,
            y
        );
        writer
    }

    pub fn start_callback(
        core: &'screen crate::app::core::CoreState,
        screen: &'screen mut Screen,
        initialize: Option<InitTtyContext>,
        target: WriterTarget,
    ) -> Self {
        let state = WriterState {
            dispatch: TtyDispatch::for_callback(initialize, target),
            ..WriterState::default()
        };
        let writer = Self::resume(core, screen, state);
        let grid = writer
            .screen
            .grid();
        crate::log_debug!("screen_write_start_callback: size {}x{}, with callback", grid.width, grid.height);
        writer
    }

    pub fn start(core: &'screen crate::app::core::CoreState, screen: &'screen mut Screen) -> Self {
        let writer = Self::resume(core, screen, WriterState::default());
        let grid = writer
            .screen
            .grid();
        crate::log_debug!("screen_write_start: size {}x{}, no pane", grid.width, grid.height);
        writer
    }

    /// Explicitly commits the pending run and flushes its output; never done from Drop.
    pub fn finish(&mut self) {
        self.collect_end();
        self.collect_flush(false, "screen_write_stop");
    }

    pub(crate) fn into_state(self) -> WriterState {
        self.state
    }

    pub(crate) fn core(&self) -> &'screen crate::app::core::CoreState {
        self.core
    }
    fn pane_offset(&self) -> Point<i32> {
        self.state
            .dispatch
            .pane_offset(self.core)
    }
    fn pane_key(&self) -> Option<PaneKey> {
        self.state
            .dispatch
            .pane_key()
    }

    pub(super) fn set_cursor(&mut self, x: Option<u32>, y: Option<u32>) {
        self.state
            .dispatch
            .set_cursor(self.core, self.screen, x, y);
    }

    pub(super) fn init_tty_context(
        &mut self,
        context: &mut TtyCommandContext,
        is_sync: bool,
        check_obscured: bool,
    ) {
        self.state
            .dispatch
            .initialize(self.core, self.screen, context, is_sync, check_obscured);
    }

    fn dispatch(&mut self, command: TtyCommand<'_>, context: &mut TtyCommandContext) {
        TtyDispatch::send(self.core, self.screen, command, context);
    }

    fn uncovered_ranges(&self, x: i32, y: i32, width: u32) -> Vec<VisibleRange> {
        self.state
            .dispatch
            .uncovered_ranges(self.core, x, y, width)
    }

    fn should_draw_lines(&self, y: u32, count: u32) -> bool {
        self.state
            .dispatch
            .should_draw_lines(self.core, self.screen, y, count)
    }

    fn should_draw_line(&self, y: u32) -> bool {
        self.should_draw_lines(y, 1)
    }

    pub(super) fn redraw_line(&self, context: &mut TtyCommandContext, y: u32) {
        self.state
            .dispatch
            .redraw_line(self.core, self.screen, context, y);
    }

    fn dispatch_or_redraw(&self, context: &mut TtyCommandContext, command: TtyCommand<'_>, redraw: Redraw) {
        self.state
            .dispatch
            .dispatch_or_redraw(self.core, self.screen, context, command, redraw);
    }

    fn request_redraw(&mut self) {
        let mut context = empty_tty_context();
        self.init_tty_context(&mut context, true, false);
        if let Some(redraw) = context.redraw {
            redraw(self.core, &context);
        }
    }

    pub(crate) fn end_sync(&mut self) {
        let Some(key) = self.pane_key() else { return };
        let core = self.core();
        let pane = core.with_registry(|registry| {
            let pane = registry.pane(key)?;
            Some((
                pane.id,
                pane.base()
                    .mode
                    .contains(ScreenMode::SYNC),
            ))
        });
        let Some((id, syncing)) = pane else { return };
        if syncing {
            self.collect_flush(false, "screen_write_end_sync");
        }
        // SAFETY: resolve the legacy sync boundary after the flush and all registry borrows have ended.
        unsafe { screen_write_stop_sync(window_pane_find_by_id(core, id)) };
    }

    pub(crate) fn collect_end(&mut self) {
        let Some(end) = self
            .state
            .collect
            .commit(self.screen)
        else {
            return;
        };
        self.set_cursor(Some(end), None);
        self.state
            .collect
            .clear_tail(self.screen);
    }

    pub(crate) fn collect_add(&mut self, cell: &Cell) {
        let character = &cell.character;
        let screen = &*self.screen;
        let columns = screen
            .grid()
            .width;
        let collectable = character.width() == 1
            && character.len() == 1
            && character.first_byte() < 0x7f
            && !cell
                .flags
                .contains(CellFlags::TAB)
            && !cell
                .attributes
                .contains(CellAttributes::CHARSET)
            && screen
                .mode
                .contains(ScreenMode::WRAP)
            && !screen
                .mode
                .contains(ScreenMode::INSERT)
            && screen
                .sel
                .is_none();
        if !collectable {
            self.collect_end();
            self.collect_flush(false, "screen_write_collect_add");
            self.write_cell(cell);
            return;
        }
        let Some(last_column) = columns.checked_sub(1) else {
            self.write_cell(cell);
            return;
        };
        if self
            .screen
            .cursor_x
            > last_column
            || self
                .state
                .collect
                .pending_width()
                > last_column.saturating_sub(
                    self.screen
                        .cursor_x,
                )
        {
            self.collect_end();
        }
        if self
            .screen
            .cursor_x
            > last_column
        {
            crate::log_debug!(
                "screen_write_collect_add: wrapped at {},{}",
                self.screen
                    .cursor_x,
                self.screen
                    .cursor_y
            );
            self.state
                .collect
                .wrap();
            self.linefeed(true, Colour::Default);
            self.set_cursor(Some(0), None);
        }
        self.state
            .collect
            .push(self.screen, cell);
    }

    fn collect_clear(&mut self, y: u32, count: u32) {
        CollectBuffer::clear(self.screen, y, count);
    }
    fn collect_insert_clear(&mut self, x: u32, width: u32, background: Colour) {
        self.state
            .collect
            .insert_clear(self.screen, x, width, background);
    }
    fn collect_flush(&mut self, scroll_only: bool, from: &str) {
        self.state
            .flush
            .flush(
                self.core,
                self.screen,
                &mut self
                    .state
                    .dispatch,
                scroll_only,
                from,
            );
    }

    pub(crate) fn mode_set(&mut self, mode: ScreenMode) {
        self.screen
            .mode
            .insert(mode);
        crate::log_debug!("screen_write_mode_set: {}", mode);
    }

    pub(crate) fn mode_clear(&mut self, mode: ScreenMode) {
        self.screen
            .mode
            .remove(mode);
        crate::log_debug!("screen_write_mode_clear: {}", mode);
    }

    pub(crate) fn cursor_up(&mut self, count: u32) {
        let screen = &*self.screen;
        let (x, y) = (screen.cursor_x, screen.cursor_y);
        let room = if y < screen.scroll_upper {
            y
        } else {
            y - screen.scroll_upper
        };
        let count = count
            .max(1)
            .min(room);
        let column = if x
            == screen
                .grid()
                .width
        {
            x.checked_sub(1)
        } else {
            Some(x)
        };
        self.set_cursor(column, Some(y - count));
    }

    pub(crate) fn cursor_down(&mut self, count: u32) {
        let screen = &*self.screen;
        let (x, y) = (screen.cursor_x, screen.cursor_y);
        let width = screen
            .grid()
            .width;
        let room = if y > screen.scroll_lower {
            screen
                .grid()
                .height
                .saturating_sub(y.saturating_add(1))
        } else {
            screen.scroll_lower - y
        };
        let count = count
            .max(1)
            .min(room);
        if x != width && count == 0 {
            return;
        }
        let column = if x == width { x.checked_sub(1) } else { Some(x) };
        self.set_cursor(column, Some(y + count));
    }

    pub(crate) fn cursor_right(&mut self, count: u32) {
        let screen = &*self.screen;
        let (x, y) = (screen.cursor_x, screen.cursor_y);
        let room = x
            .checked_add(1)
            .and_then(|next| {
                screen
                    .grid()
                    .width
                    .checked_sub(next)
            })
            .unwrap_or(u32::MAX);
        let count = count
            .max(1)
            .min(room);
        if count != 0 {
            self.set_cursor(Some(x + count), Some(y));
        }
    }

    pub(crate) fn cursor_left(&mut self, count: u32) {
        let (x, y) = (
            self.screen
                .cursor_x,
            self.screen
                .cursor_y,
        );
        let count = count
            .max(1)
            .min(x);
        if count != 0 {
            self.set_cursor(Some(x - count), Some(y));
        }
    }

    pub(crate) fn backspace(&mut self) {
        let screen = &*self.screen;
        let (mut x, mut y) = (screen.cursor_x, screen.cursor_y);
        if x == 0 {
            if y == 0 {
                return;
            }
            let grid = screen.grid();
            if grid
                .line(grid.history_size + y - 1)
                .flags
                .contains(LineFlags::WRAPPED)
            {
                y -= 1;
                self.set_cursor(
                    grid.width
                        .checked_sub(1),
                    Some(y),
                );
                return;
            }
        } else {
            x -= 1;
        }
        self.set_cursor(Some(x), Some(y));
    }

    pub(crate) fn cursor_move(&mut self, mut x: Option<u32>, mut y: Option<u32>, origin: bool) {
        let screen = &*self.screen;
        let grid = screen.grid();
        let (columns, rows) = (grid.width, grid.height);
        if origin
            && screen
                .mode
                .contains(ScreenMode::ORIGIN)
            && let Some(row) = y
        {
            y = Some(if row > screen.scroll_lower - screen.scroll_upper {
                screen.scroll_lower
            } else {
                row + screen.scroll_upper
            });
        }
        if let Some(column) = x
            && columns != 0
            && column >= columns
        {
            x = Some(columns - 1);
        }
        if let Some(row) = y
            && rows != 0
            && row >= rows
        {
            y = Some(rows - 1);
        }
        crate::log_debug!(
            "screen_write_cursormove: from {},{} to {},{}",
            screen.cursor_x,
            screen.cursor_y,
            x.unwrap_or(u32::MAX),
            y.unwrap_or(u32::MAX)
        );
        self.set_cursor(x, y);
    }

    pub(crate) fn carriage_return(&mut self) {
        self.set_cursor(Some(0), None);
    }

    pub(crate) fn reverse_index(&mut self, bg: Colour) {
        let screen = &mut *self.screen;
        if screen.cursor_y != screen.scroll_upper {
            let row = screen.cursor_y;
            if row > 0 {
                self.set_cursor(None, Some(row - 1));
            }
            return;
        }
        let (upper, lower) = (screen.scroll_upper, screen.scroll_lower);
        screen
            .grid_mut()
            .view_scroll_region_down(upper, lower, bg);
        self.collect_flush(false, "screen_write_reverseindex");
        let mut context = empty_tty_context();
        self.init_tty_context(&mut context, true, true);
        context.clear_with(bg);
        if !self.should_draw_lines(
            self.screen
                .scroll_upper,
            region_rows(self.screen),
        ) {
            return;
        }
        self.dispatch_or_redraw(&mut context, TtyCommand::ReverseIndex, Redraw::Pane);
    }

    pub(crate) fn scroll_region(&mut self, upper: u32, lower: u32) {
        let Some(last_row) = self
            .screen
            .grid()
            .height
            .checked_sub(1)
        else {
            return;
        };
        let (upper, lower) = (upper.min(last_row), lower.min(last_row));
        if upper >= lower {
            return;
        }
        self.collect_flush(false, "screen_write_scrollregion");
        self.set_cursor(Some(0), Some(0));
        self.screen
            .scroll_upper = upper;
        self.screen
            .scroll_lower = lower;
    }

    pub(crate) fn linefeed(&mut self, wrapped: bool, bg: Colour) {
        let screen = &mut *self.screen;
        let cursor_y = screen.cursor_y;
        let grid = screen.grid();
        let (line_index, rows) = (grid.history_size + cursor_y, grid.height);
        if wrapped {
            screen
                .grid_mut()
                .line_mut(line_index)
                .flags
                .insert(LineFlags::WRAPPED);
        }
        crate::log_debug!(
            "screen_write_linefeed: at {},{} (region {}-{})",
            screen.cursor_x,
            cursor_y,
            screen.scroll_upper,
            screen.scroll_lower
        );
        if bg
            != self
                .state
                .flush
                .scroll()
                .background()
        {
            self.collect_flush(true, "screen_write_linefeed");
            self.state
                .flush
                .scroll()
                .set_background(bg);
        }
        if cursor_y
            != self
                .screen
                .scroll_lower
        {
            if cursor_y < rows.saturating_sub(1) {
                self.set_cursor(None, Some(cursor_y + 1));
            }
            return;
        }
        let (upper, lower) = (
            self.screen
                .scroll_upper,
            self.screen
                .scroll_lower,
        );
        self.screen
            .grid_mut()
            .view_scroll_region_up(self.core, upper, lower, bg);
        CollectBuffer::scroll(self.screen, bg);
        self.state
            .flush
            .scroll()
            .add(1);
    }

    pub(crate) fn scroll_up(&mut self, count: u32, bg: Colour) {
        let count = ScrollRegion::read(self.screen).count(count);
        if bg
            != self
                .state
                .flush
                .scroll()
                .background()
        {
            self.collect_flush(true, "screen_write_scrollup");
            self.state
                .flush
                .scroll()
                .set_background(bg);
        }
        for _ in 0..count {
            let (upper, lower) = (
                self.screen
                    .scroll_upper,
                self.screen
                    .scroll_lower,
            );
            self.screen
                .grid_mut()
                .view_scroll_region_up(self.core, upper, lower, bg);
            CollectBuffer::scroll(self.screen, bg);
        }
        self.state
            .flush
            .scroll()
            .add(count);
    }

    pub(crate) fn scroll_down(&mut self, count: u32, bg: Colour) {
        let mut context = empty_tty_context();
        self.init_tty_context(&mut context, true, true);
        context.clear_with(bg);
        let count = ScrollRegion::read(self.screen).count(count);
        for _ in 0..count {
            let (upper, lower) = (
                self.screen
                    .scroll_upper,
                self.screen
                    .scroll_lower,
            );
            self.screen
                .grid_mut()
                .view_scroll_region_down(upper, lower, bg);
        }
        self.collect_flush(false, "screen_write_scrolldown");
        if !self.should_draw_lines(
            self.screen
                .scroll_upper,
            region_rows(self.screen),
        ) {
            return;
        }
        self.dispatch_or_redraw(&mut context, TtyCommand::ScrollDown(count), Redraw::Pane);
    }

    pub(crate) fn alignment_test(&mut self) {
        let screen = &mut *self.screen;
        let grid = screen.grid();
        let (columns, rows) = (grid.width, grid.height);
        let mut cell = grid_default_cell;
        cell.character = Utf8Char::from_byte(b'E');
        for y in 0..rows {
            for x in 0..columns {
                screen
                    .grid_mut()
                    .view_set_cell(x, y, &cell);
            }
        }
        self.set_cursor(Some(0), Some(0));
        self.screen
            .scroll_upper = 0;
        self.screen
            .scroll_lower = rows
            .checked_sub(1)
            .unwrap_or(u32::MAX);
        self.collect_clear(
            0,
            rows.checked_sub(1)
                .unwrap_or(u32::MAX),
        );
        let mut context = empty_tty_context();
        self.init_tty_context(&mut context, true, true);
        if !self.should_draw_lines(0, rows) {
            return;
        }
        self.dispatch_or_redraw(&mut context, TtyCommand::AlignmentTest, Redraw::Pane);
    }

    pub(crate) fn clear_line(&mut self, bg: Colour) {
        let screen = &mut *self.screen;
        let cursor_y = screen.cursor_y;
        let grid = screen.grid();
        let (columns, line_index) = (grid.width, grid.history_size + cursor_y);
        let line = grid.line(line_index);
        if line.stored_cell_count() == 0 && bg.is_default_or_terminal() {
            return;
        }
        let marks = line
            .flags
            .intersection(LineFlags::OSC133);
        let osc133 = line.marks;
        screen
            .grid_mut()
            .view_clear(0, cursor_y, columns, 1, bg);
        let line = screen
            .grid_mut()
            .line_mut(line_index);
        line.flags
            .insert(marks);
        line.marks = osc133;
        self.state
            .collect
            .clear_line(screen, columns, bg);
    }

    pub(crate) fn clear_end_of_line(&mut self, bg: Colour) {
        let screen = &mut *self.screen;
        let grid = screen.grid();
        let (columns, history_size) = (grid.width, grid.history_size);
        let cursor_x = screen.cursor_x;
        if cursor_x == 0 {
            self.clear_line(bg);
            return;
        }
        let stored = screen
            .grid()
            .line(history_size + screen.cursor_y)
            .stored_cell_count();
        if cursor_x >= columns || cursor_x >= stored && bg.is_default_or_terminal() {
            return;
        }
        let width = columns - cursor_x;
        let cursor_y = screen.cursor_y;
        screen
            .grid_mut()
            .view_clear(cursor_x, cursor_y, width, 1, bg);
        self.collect_insert_clear(cursor_x, width, bg);
    }

    pub(crate) fn clear_start_of_line(&mut self, bg: Colour) {
        let screen = &mut *self.screen;
        let columns = screen
            .grid()
            .width;
        let cursor_x = screen.cursor_x;
        if columns == 0 || cursor_x >= columns - 1 {
            self.clear_line(bg);
            return;
        }
        let width = cursor_x + 1;
        let cursor_y = screen.cursor_y;
        screen
            .grid_mut()
            .view_clear(0, cursor_y, width, 1, bg);
        self.collect_insert_clear(0, width, bg);
    }

    fn scrolls_on_clear(&self) -> bool {
        let Some(pane) = self.pane_key() else { return false };
        if !self
            .screen
            .grid()
            .flags
            .contains(GridFlags::HISTORY)
        {
            return false;
        }
        option_number(self.core(), OptionOwner::Pane(pane), b"scroll-on-clear") != 0
    }

    fn collect_visible_clears(&mut self, x: u32, y: u32, width: u32, bg: Colour) {
        let Point {
            x: pane_x,
            y: pane_y,
        } = self.pane_offset();
        let ranges = self.uncovered_ranges(
            (i64::from(pane_x) + i64::from(x)) as i32,
            (i64::from(pane_y) + i64::from(y)) as i32,
            width,
        );
        for range in ranges
            .iter()
            .filter(|range| range.nx != 0)
        {
            let Ok(relative_x) = u32::try_from(i64::from(range.px) - i64::from(pane_x)) else {
                continue;
            };
            self.collect_insert_clear(relative_x, range.nx, bg);
        }
    }

    fn collect_visible_line_clears(&mut self, rows: Range<u32>, bg: Colour) {
        let columns = self
            .screen
            .grid()
            .width;
        for y in rows {
            self.set_cursor(Some(0), Some(y));
            self.collect_visible_clears(0, y, columns, bg);
        }
    }

    pub(crate) fn clear_end_of_screen(&mut self, bg: Colour) {
        let grid = self
            .screen
            .grid();
        let (columns, rows) = (grid.width, grid.height);
        if rows == 0 {
            return;
        }
        let (cursor_x, cursor_y) = (
            self.screen
                .cursor_x,
            self.screen
                .cursor_y,
        );
        let mut context = empty_tty_context();
        self.init_tty_context(&mut context, true, true);
        context.clear_with(bg);
        let below = cursor_y + 1;
        let remaining = rows.saturating_sub(below);
        if cursor_x == 0 && cursor_y == 0 && self.scrolls_on_clear() {
            self.screen
                .grid_mut()
                .view_clear_history(self.core, bg);
        } else {
            if cursor_x < columns {
                self.screen
                    .grid_mut()
                    .view_clear(cursor_x, cursor_y, columns - cursor_x, 1, bg);
            }
            self.screen
                .grid_mut()
                .view_clear(0, below, columns, remaining, bg);
        }
        self.collect_clear(below, remaining);
        self.collect_flush(false, "screen_write_clearendofscreen");
        if !self.should_draw_lines(cursor_y, rows - cursor_y) {
            return;
        }
        if !context
            .flags
            .contains(TtyContextFlags::PANE_OBSCURED)
        {
            self.dispatch(TtyCommand::ClearEndOfScreen, &mut context);
            return;
        }
        if cursor_x < columns {
            self.collect_visible_clears(cursor_x, cursor_y, columns - cursor_x, bg);
        }
        self.collect_visible_line_clears(below..rows, bg);
        self.set_cursor(Some(cursor_x), Some(cursor_y));
    }

    pub(crate) fn clear_start_of_screen(&mut self, bg: Colour) {
        let grid = self
            .screen
            .grid();
        let (columns, rows) = (grid.width, grid.height);
        if rows == 0 {
            return;
        }
        let (cursor_x, cursor_y) = (
            self.screen
                .cursor_x,
            self.screen
                .cursor_y,
        );
        let mut context = empty_tty_context();
        self.init_tty_context(&mut context, true, true);
        context.clear_with(bg);
        if cursor_y > 0 {
            self.screen
                .grid_mut()
                .view_clear(0, 0, columns, cursor_y, bg);
        }
        let cursor_width = if cursor_x >= columns { columns } else { cursor_x + 1 };
        self.screen
            .grid_mut()
            .view_clear(0, cursor_y, cursor_width, 1, bg);
        self.collect_clear(0, cursor_y);
        self.collect_flush(false, "screen_write_clearstartofscreen");
        if !self.should_draw_lines(0, cursor_y + 1) {
            return;
        }
        if !context
            .flags
            .contains(TtyContextFlags::PANE_OBSCURED)
        {
            self.dispatch(TtyCommand::ClearStartOfScreen, &mut context);
            return;
        }
        // The C walk is bounded by the live cursor, which each iteration moves.
        let mut y = 0;
        while y < self
            .screen
            .cursor_y
        {
            self.set_cursor(Some(0), Some(y));
            self.collect_visible_clears(0, y, columns, bg);
            y += 1;
        }
        self.set_cursor(
            Some(0),
            Some(
                self.screen
                    .cursor_y,
            ),
        );
        self.collect_visible_clears(
            0,
            cursor_y,
            self.screen
                .cursor_x
                + 1,
            bg,
        );
        self.set_cursor(Some(cursor_x), Some(cursor_y));
    }

    pub(crate) fn clear_screen(&mut self, bg: Colour) {
        let grid = self
            .screen
            .grid();
        let (columns, rows) = (grid.width, grid.height);
        let mut context = empty_tty_context();
        self.init_tty_context(&mut context, true, true);
        context.clear_with(bg);
        if self.scrolls_on_clear() {
            self.screen
                .grid_mut()
                .view_clear_history(self.core, bg);
        } else {
            self.screen
                .grid_mut()
                .view_clear(0, 0, columns, rows, bg);
        }
        self.collect_clear(0, rows);
        if !self.should_draw_lines(0, rows) {
            return;
        }
        if !context
            .flags
            .contains(TtyContextFlags::PANE_OBSCURED)
        {
            self.dispatch(TtyCommand::ClearScreen, &mut context);
            return;
        }
        let (cursor_x, cursor_y) = (
            self.screen
                .cursor_x,
            self.screen
                .cursor_y,
        );
        self.collect_visible_line_clears(0..rows, bg);
        self.set_cursor(Some(cursor_x), Some(cursor_y));
    }

    pub(crate) fn clear_history(&mut self) {
        self.screen
            .grid_mut()
            .clear_history();
    }
    pub(crate) fn full_redraw(&mut self) {
        self.collect_flush(false, "screen_write_fullredraw");
        self.request_redraw();
    }

    fn edit_characters(
        &mut self,
        count: u32,
        background: Colour,
        edit_grid: impl FnOnce(&mut Grid, u32, u32, u32),
        command: impl FnOnce(u32) -> TtyCommand<'static>,
        from: &str,
    ) {
        let columns = self
            .screen
            .grid()
            .width;
        if self
            .screen
            .cursor_x
            >= columns
        {
            return;
        }
        let count = count
            .max(1)
            .min(
                columns
                    - self
                        .screen
                        .cursor_x,
            );
        let mut context = empty_tty_context();
        self.init_tty_context(&mut context, false, true);
        context.clear_with(background);
        let (cursor_x, cursor_y) = (
            self.screen
                .cursor_x,
            self.screen
                .cursor_y,
        );
        edit_grid(
            self.screen
                .grid_mut(),
            cursor_x,
            cursor_y,
            count,
        );
        self.collect_flush(false, from);
        if !self.should_draw_line(
            self.screen
                .cursor_y,
        ) {
            return;
        }
        self.dispatch_or_redraw(
            &mut context,
            command(count),
            Redraw::Line(
                self.screen
                    .cursor_y,
            ),
        );
    }

    pub(crate) fn insert_character(&mut self, count: u32, bg: Colour) {
        self.edit_characters(
            count,
            bg,
            |grid, x, y, count| grid.view_insert_cells(x, y, count, bg),
            TtyCommand::InsertCharacters,
            "screen_write_insertcharacter",
        );
    }
    pub(crate) fn delete_character(&mut self, count: u32, bg: Colour) {
        self.edit_characters(
            count,
            bg,
            |grid, x, y, count| grid.view_delete_cells(x, y, count, bg),
            TtyCommand::DeleteCharacters,
            "screen_write_deletecharacter",
        );
    }
    pub(crate) fn clear_character(&mut self, count: u32, bg: Colour) {
        self.edit_characters(
            count,
            bg,
            |grid, x, y, count| grid.view_clear(x, y, count, 1, bg),
            TtyCommand::ClearCharacters,
            "screen_write_clearcharacter",
        );
    }

    pub(crate) fn insert_line(&mut self, count: u32, bg: Colour) {
        let screen = &*self.screen;
        let cursor_y = screen.cursor_y;
        let outside = ScrollRegion::read(screen).cursor_outside(cursor_y);
        let bottom = if outside {
            screen
                .grid()
                .height
        } else {
            screen
                .scroll_lower
                .checked_add(1)
                .unwrap_or(0)
        };
        let room = bottom.saturating_sub(cursor_y);
        let count = count
            .max(1)
            .min(room);
        if count == 0 {
            return;
        }
        let mut context = empty_tty_context();
        self.init_tty_context(&mut context, true, true);
        context.clear_with(bg);
        if outside {
            self.screen
                .grid_mut()
                .view_insert_lines(cursor_y, count, bg);
        } else {
            let lower = self
                .screen
                .scroll_lower;
            self.screen
                .grid_mut()
                .view_insert_lines_region(lower, cursor_y, count, bg);
        }
        self.collect_flush(false, "screen_write_insertline");
        if !self.should_draw_lines(cursor_y, room) {
            return;
        }
        self.dispatch_or_redraw(&mut context, TtyCommand::InsertLines(count), Redraw::Pane);
    }

    pub(crate) fn delete_line(&mut self, count: u32, bg: Colour) {
        let screen = &*self.screen;
        let cursor_y = screen.cursor_y;
        let outside = ScrollRegion::read(screen).cursor_outside(cursor_y);
        let (room, draw_from, draw_rows) = if outside {
            (
                screen
                    .grid()
                    .height
                    .saturating_sub(cursor_y),
                screen.scroll_upper,
                region_rows(screen),
            )
        } else {
            let below = screen.scroll_lower - cursor_y + 1;
            (below, cursor_y, below)
        };
        let count = count
            .max(1)
            .min(room);
        if count == 0 {
            return;
        }
        let mut context = empty_tty_context();
        self.init_tty_context(&mut context, true, true);
        context.clear_with(bg);
        if outside {
            self.screen
                .grid_mut()
                .view_delete_lines(cursor_y, count, bg);
        } else {
            let lower = self
                .screen
                .scroll_lower;
            self.screen
                .grid_mut()
                .view_delete_lines_region(lower, cursor_y, count, bg);
        }
        self.collect_flush(false, "screen_write_deleteline");
        if !self.should_draw_lines(draw_from, draw_rows) {
            return;
        }
        self.dispatch_or_redraw(&mut context, TtyCommand::DeleteLines(count), Redraw::Pane);
    }

    pub(crate) fn reset(&mut self, extended_keys: bool) {
        let rows = self
            .screen
            .grid()
            .height;
        self.screen
            .reset_tabs();
        self.scroll_region(
            0,
            rows.checked_sub(1)
                .unwrap_or(u32::MAX),
        );
        self.screen
            .mode = ScreenMode::CURSOR | ScreenMode::WRAP;
        if extended_keys {
            self.screen
                .mode = self
                .screen
                .mode
                .difference(ScreenMode::EXTENDED_KEY_MODES)
                | ScreenMode::EXTENDED_KEYS;
        }
        self.clear_screen(Colour::Default);
        self.set_cursor(Some(0), Some(0));
    }

    fn alternate_screen_allowed(&self) -> bool {
        let Some(pane) = self.pane_key() else { return true };
        option_number(self.core(), OptionOwner::Pane(pane), b"alternate-screen") != 0
    }

    pub(crate) fn alternate_on(&mut self, cell: &Cell, cursor: bool) {
        if !self.alternate_screen_allowed() {
            return;
        }
        self.collect_flush(false, "screen_write_alternateon");
        if !self
            .screen
            .alternate_on(cell, cursor)
        {
            return;
        }
        if let Some(key) = self.pane_key() {
            let core = self.core();
            let window = core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .expect("writer pane is registered");
                pane.clear_pending_resizes();
                pane.window_key()
                    .expect("writer pane window key")
            });
            core.disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneResize);
            layout_fix_panes(core, window, None);
            core.with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("writer pane is registered");
                if pane.has_pending_resizes() {
                    let window = registry
                        .window_storage(window)
                        .expect("writer window is registered");
                    window_pane_send_resize(
                        pane,
                        crate::geometry::Size {
                            width: pane.sx,
                            height: pane.sy,
                        },
                        crate::geometry::Size {
                            width: window.xpixel,
                            height: window.ypixel,
                        },
                    );
                }
            });
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(key)
                    .expect("writer pane is registered")
                    .clear_pending_resizes();
            });
            crate::app::server_actions::ServerActions::new(core).redraw_window_borders(window);
        }
        self.request_redraw();
    }

    pub(crate) fn alternate_off(&mut self, cell: Option<&mut Cell>, cursor: bool) {
        if !self.alternate_screen_allowed() {
            return;
        }
        self.collect_flush(false, "screen_write_alternateoff");
        if !self
            .screen
            .alternate_off(cell, cursor)
        {
            return;
        }
        if let Some(key) = self.pane_key() {
            let core = self.core();
            let window = core.with_registry(|registry| {
                registry
                    .pane(key)
                    .expect("writer pane is registered")
                    .window_key()
                    .expect("writer pane window key")
            });
            layout_fix_panes(core, window, None);
            crate::app::server_actions::ServerActions::new(core).redraw_window_borders(window);
        }
        self.request_redraw();
    }

    /// Places a cell in the grid, then emits only the visible change.
    pub(crate) fn write_cell(&mut self, cell: &Cell) {
        let grid = self
            .screen
            .grid();
        let (columns, rows) = (grid.width, grid.height);
        let width = u32::from(
            cell.character
                .width(),
        );
        if cell
            .flags
            .contains(CellFlags::PADDING)
            || self.combine(cell)
        {
            return;
        }

        // Make room before capturing the command's old cursor and region.
        self.collect_flush(true, "screen_write_cell");
        if columns == 0 || rows == 0 {
            return;
        }
        let screen = &*self.screen;
        if !screen
            .mode
            .contains(ScreenMode::WRAP)
            && width > 1
            && (width > columns || screen.cursor_x != columns && screen.cursor_x > columns - width)
        {
            return;
        }
        let mut skip = true;
        if screen
            .mode
            .contains(ScreenMode::INSERT)
        {
            let (x, y) = (screen.cursor_x, screen.cursor_y);
            self.screen
                .grid_mut()
                .view_insert_cells(x, y, width, Colour::Default);
            skip = false;
        }
        if self
            .screen
            .mode
            .contains(ScreenMode::WRAP)
            && width <= columns
            && self
                .screen
                .cursor_x
                > columns - width
        {
            crate::log_debug!(
                "screen_write_cell: wrapped at {},{}",
                self.screen
                    .cursor_x,
                self.screen
                    .cursor_y
            );
            self.linefeed(true, Colour::Default);
            self.set_cursor(Some(0), None);
            self.collect_flush(false, "screen_write_cell");
        }
        let (x, y) = (
            self.screen
                .cursor_x,
            self.screen
                .cursor_y,
        );
        if width <= columns && x > columns - width || y >= rows {
            return;
        }

        let mut context = empty_tty_context();
        self.init_tty_context(&mut context, false, false);
        let line_index = self
            .screen
            .grid()
            .history_size
            + y;
        let mut redraw = false;
        if self
            .screen
            .grid()
            .line(line_index)
            .flags
            .contains(LineFlags::EXTENDED)
        {
            let current = self
                .screen
                .grid()
                .view_cell(x, y);
            if self.overwrite(&current, width) {
                redraw = true;
                skip = false;
            }
        }
        for padding_x in x + 1..x + width {
            crate::log_debug!("screen_write_cell: new padding at {},{}", padding_x, y);
            self.screen
                .grid_mut()
                .view_set_padding(padding_x, y, cell.background);
            skip = false;
        }
        if skip {
            skip = self
                .screen
                .grid()
                .line(line_index)
                .holds_cell(x, cell);
        }

        // Selection remains a flag on the stored cell, not a separate output state.
        let selected = self
            .screen
            .check_selection(x, y);
        let mut drawn = Cell::default();
        if selected
            && !cell
                .flags
                .contains(CellFlags::SELECTED)
        {
            drawn = *cell;
            drawn
                .flags
                .insert(CellFlags::SELECTED);
            self.screen
                .grid_mut()
                .view_set_cell(x, y, &drawn);
        } else if !selected
            && cell
                .flags
                .contains(CellFlags::SELECTED)
        {
            drawn = *cell;
            drawn
                .flags
                .remove(CellFlags::SELECTED);
            self.screen
                .grid_mut()
                .view_set_cell(x, y, &drawn);
        } else if !skip {
            self.screen
                .grid_mut()
                .view_set_cell(x, y, cell);
        }
        if selected {
            skip = false;
        }
        let Point {
            x: pane_x,
            y: pane_y,
        } = self.pane_offset();
        let ranges = self.uncovered_ranges(
            (i64::from(pane_x) + i64::from(x)) as i32,
            (i64::from(pane_y) + i64::from(y)) as i32,
            width,
        );
        let not_wrap = u32::from(
            !self
                .screen
                .mode
                .contains(ScreenMode::WRAP),
        );
        let next_x = if width > columns - not_wrap || x + width <= columns - not_wrap {
            x + width
        } else {
            columns - not_wrap
        };
        self.set_cursor(Some(next_x), None);

        // All grid reborrows end before terminal callbacks run.
        if self
            .screen
            .mode
            .contains(ScreenMode::INSERT)
        {
            self.collect_flush(false, "screen_write_cell");
            if self.should_draw_line(y) {
                self.dispatch(TtyCommand::InsertCharacters(width), &mut context);
            }
        }
        if skip || !self.should_draw_line(y) {
            return;
        }
        if redraw
            && self
                .pane_key()
                .is_some()
        {
            self.redraw_line(&mut context, y);
            return;
        }
        if selected {
            self.screen
                .select_cell(&mut drawn, cell);
        } else {
            drawn = *cell;
        }
        if visible_width(&ranges) >= width {
            if self.should_draw_line(y) {
                self.dispatch(TtyCommand::Cell(&drawn), &mut context);
            }
            return;
        }
        drawn.character = Utf8Char::from_byte(b' ');
        if !self.should_draw_line(y) {
            return;
        }
        for range in ranges
            .iter()
            .filter(|range| range.nx != 0)
        {
            for offset in 0..range.nx {
                let column = u32::try_from(i64::from(range.px) - i64::from(pane_x) + i64::from(offset))
                    .expect("visible pane column");
                context.move_cursor(Point {
                    x: column,
                    y: context
                        .cursor()
                        .y,
                });
                self.dispatch(TtyCommand::Cell(&drawn), &mut context);
            }
        }
    }

    fn combine(&mut self, cell: &Cell) -> bool {
        let character = &cell.character;
        let (mut x, y) = (
            self.screen
                .cursor_x,
            self.screen
                .cursor_y,
        );
        if utf8_is_hangul_filler(character) {
            return true;
        }
        let mut force_wide = false;
        let zero_width = if utf8_is_zwj(character) {
            true
        } else if utf8_is_vs(character) {
            let core = self.core;
            force_wide = core
                .options(OptionOwner::Global)
                .number(b"variation-selector-always-wide")
                != 0;
            true
        } else {
            character.width() == 0
        };
        if character.len() < 2 || x == 0 {
            return zero_width;
        }
        crate::log_debug!(
            "screen_write_combine: character {} at {},{} (width {})",
            LogBytes(character.as_bytes()),
            x,
            y,
            character.width()
        );
        let mut last_width = 1;
        let mut last = self
            .screen
            .grid()
            .view_cell(x - last_width, y);
        if x != 1
            && last
                .flags
                .contains(CellFlags::PADDING)
        {
            last_width = 2;
            last = self
                .screen
                .grid()
                .view_cell(x - last_width, y);
        }
        if last_width
            != u32::from(
                last.character
                    .width(),
            )
            || last
                .flags
                .contains(CellFlags::PADDING)
        {
            return zero_width;
        }
        if !zero_width {
            match hanguljamo_check_state(&last.character, character) {
                HangulJamoState::HANGULJAMO_STATE_NOT_COMPOSABLE => return true,
                HangulJamoState::HANGULJAMO_STATE_CHOSEONG => return false,
                HangulJamoState::HANGULJAMO_STATE_NOT_HANGULJAMO => {
                    if utf8_should_combine(&last.character, character)
                        || utf8_should_combine(character, &last.character)
                    {
                        force_wide = true;
                    } else if !utf8_has_zwj(&last.character) {
                        return false;
                    }
                }
                _ => {}
            }
        }
        if last
            .character
            .len()
            + character.len()
            > Utf8Char::CAPACITY
        {
            return zero_width;
        }
        self.collect_flush(false, "screen_write_combine");
        crate::log_debug!(
            "screen_write_combine: {} -> {} at {},{} (offset {}, width {})",
            LogBytes(character.as_bytes()),
            LogBytes(
                last.character
                    .as_bytes()
            ),
            x - last_width,
            y,
            last_width,
            last.character
                .width()
        );
        last.character
            .push_bytes(character.as_bytes());
        let widened = force_wide
            && last
                .character
                .width()
                == 1;
        if widened {
            last.character
                .set_width(2);
            last_width = 2;
            x += 1;
        }
        let start = x - last_width;
        self.screen
            .grid_mut()
            .view_set_cell(start, y, &last);
        if widened {
            self.screen
                .grid_mut()
                .view_set_padding(x - 1, y, last.background);
        }
        let Point {
            x: pane_x,
            y: pane_y,
        } = self.pane_offset();
        let ranges = self.uncovered_ranges(
            (i64::from(pane_x) + i64::from(start)) as i32,
            (i64::from(pane_y) + i64::from(y)) as i32,
            last_width,
        );
        if visible_width(&ranges) < last_width {
            return true;
        }
        self.set_cursor(Some(start), Some(y));
        let mut context = empty_tty_context();
        self.init_tty_context(&mut context, false, false);
        if widened {
            context
                .flags
                .insert(TtyContextFlags::CELL_INVALIDATE);
        }
        if self.should_draw_line(y) {
            self.dispatch(TtyCommand::Cell(&last), &mut context);
        }
        self.set_cursor(Some(x), Some(y));
        true
    }

    fn overwrite(&mut self, current: &Cell, width: u32) -> bool {
        let screen = &mut *self.screen;
        let (cursor_x, y) = (screen.cursor_x, screen.cursor_y);
        let grid = screen.grid_mut();
        let mut blanked = false;
        if current
            .flags
            .contains(CellFlags::PADDING)
        {
            let mut x = cursor_x;
            while x > 0 {
                let cell = grid.view_cell(x, y);
                if !cell
                    .flags
                    .contains(CellFlags::PADDING)
                {
                    break;
                }
                crate::log_debug!("screen_write_overwrite: padding at {},{}", x, y);
                grid.clear_cell_keeping_background(x, y);
                x -= 1;
            }
            crate::log_debug!("screen_write_overwrite: character at {},{}", x, y);
            grid.clear_cell_keeping_background(x, y);
            blanked = true;
        }
        if width != 1
            || current
                .character
                .width()
                != 1
            || current
                .flags
                .contains(CellFlags::PADDING)
        {
            let mut x = cursor_x + width;
            while x < grid.width {
                let cell = grid.view_cell(x, y);
                if !cell
                    .flags
                    .contains(CellFlags::PADDING)
                {
                    break;
                }
                crate::log_debug!("screen_write_overwrite: overwrite at {},{}", x, y);
                grid.clear_cell_keeping_background(x, y);
                blanked = true;
                x += 1;
            }
        }
        blanked
    }

    pub(crate) fn put_char(&mut self, template: &Cell, character: u8) {
        let mut cell = *template;
        cell.character = Utf8Char::from_byte(character);
        self.write_cell(&cell);
    }

    pub(crate) fn puts(&mut self, template: &Cell, build: impl FnOnce(&mut ByteWriter)) {
        self.nputs(-1, template, build);
    }
    pub(crate) fn nputs(&mut self, maxlen: isize, template: &Cell, build: impl FnOnce(&mut ByteWriter)) {
        self.nputs_bytes(maxlen, template, &build_message(build));
    }

    pub(crate) fn nputs_bytes(&mut self, maxlen: isize, template: &Cell, message: &[u8]) {
        let mut cell = *template;
        let mut units = MessageUnits::new(message);
        let mut size = 0;
        while let Some(unit) = units.next(
            self.core()
                .utf8(),
            &mut cell.character,
        ) {
            match unit {
                MessageUnit::Character => {
                    let width = usize::from(
                        cell.character
                            .width(),
                    );
                    if crosses_column_bound(maxlen, size, width) {
                        while size < maxlen as usize {
                            self.put_char(&cell, b' ');
                            size += 1;
                        }
                        break;
                    }
                    size += width;
                    self.write_cell(&cell);
                }
                MessageUnit::Byte(byte) => {
                    if crosses_column_bound(maxlen, size, 1) {
                        break;
                    }
                    if byte == 0x01 {
                        cell.attributes
                            .toggle(CellAttributes::CHARSET);
                    } else if byte == b'\n' {
                        self.linefeed(false, Colour::Default);
                        self.carriage_return();
                    } else if prints_as_one_column(byte) {
                        size += 1;
                        self.put_char(&cell, byte);
                    }
                }
            }
        }
    }

    pub(crate) fn write_text(
        &mut self,
        column: u32,
        width: u32,
        lines: u32,
        more: bool,
        template: &Cell,
        build: impl FnOnce(&mut ByteWriter),
    ) -> bool {
        let first_line = self
            .screen
            .cursor_y;
        let last_line = if lines == 0 {
            first_line.checked_sub(1)
        } else {
            first_line.checked_add(lines - 1)
        };
        let mut cell = *template;
        let text = self
            .core()
            .utf8()
            .characters(&build_message(build));
        let is_byte = |character: &Utf8Char, byte: u8| character.len() == 1 && character.first_byte() == byte;
        let mut left = column + width
            - self
                .screen
                .cursor_x;
        let mut start = 0;
        loop {
            let mut used = 0;
            let mut end = start;
            while !text[end].is_empty() && !is_byte(&text[end], b'\n') {
                let character_width = u32::from(text[end].width());
                if used + character_width > left {
                    break;
                }
                used += character_width;
                end += 1;
            }
            let next = if text[end].is_empty() {
                end
            } else if is_byte(&text[end], b'\n') || is_byte(&text[end], b' ') {
                end + 1
            } else {
                match (start + 1..=end)
                    .rev()
                    .find(|&index| is_byte(&text[index], b' '))
                {
                    Some(space) => {
                        end = space;
                        space + 1
                    }
                    None => end,
                }
            };
            for character in &text[start..end] {
                cell.character = *character;
                self.write_cell(&cell);
            }
            start = next;
            if Some(
                self.screen
                    .cursor_y,
            ) == last_line
                || text[start].is_empty()
            {
                break;
            }
            self.cursor_move(
                Some(column),
                Some(
                    self.screen
                        .cursor_y
                        + 1,
                ),
                false,
            );
            left = width;
        }
        let filled_last_line = column + width
            == self
                .screen
                .cursor_x;
        if Some(
            self.screen
                .cursor_y,
        ) == last_line
            && (!more || filled_last_line)
            || !text[start].is_empty()
        {
            return false;
        }
        if !more || filled_last_line {
            self.cursor_move(
                Some(column),
                Some(
                    self.screen
                        .cursor_y
                        + 1,
                ),
                false,
            );
        }
        true
    }

    pub(crate) fn set_selection(&mut self, clip: &[u8], data: &[u8]) {
        let mut context = empty_tty_context();
        self.init_tty_context(&mut context, false, false);
        self.dispatch(
            TtyCommand::SetSelection {
                clip,
                data,
            },
            &mut context,
        );
    }

    pub(crate) fn raw_string(&mut self, data: &[u8], allow_invisible_panes: bool) {
        let mut context = empty_tty_context();
        self.init_tty_context(&mut context, false, false);
        if allow_invisible_panes {
            context
                .flags
                .insert(TtyContextFlags::INVISIBLE_PANES);
        }
        self.dispatch(TtyCommand::RawString(data), &mut context);
    }

    pub(crate) fn fast_copy(&mut self, source: &Screen, x: u32, y: u32, width: u32, height: u32) {
        let (cursor_x, cursor_y) = (
            self.screen
                .cursor_x,
            self.screen
                .cursor_y,
        );
        if width == 0 || height == 0 {
            return;
        }
        let Point {
            x: pane_x,
            y: pane_y,
        } = self.pane_offset();
        let mut context = empty_tty_context();
        for source_y in y..y + height {
            let grid = source.grid();
            if source_y >= grid.history_size + grid.height {
                break;
            }
            self.screen
                .cursor_x = cursor_x;
            self.init_tty_context(&mut context, false, false);
            let ranges = self.uncovered_ranges(
                pane_x
                    + self
                        .screen
                        .cursor_x as i32,
                pane_y
                    + self
                        .screen
                        .cursor_y as i32,
                width,
            );
            for source_x in x..x + width {
                let source_stored = source
                    .grid()
                    .line(source_y)
                    .stored_cell_count();
                let target_stored = self
                    .screen
                    .grid()
                    .line(
                        self.screen
                            .cursor_y,
                    )
                    .stored_cell_count();
                if source_x >= source_stored
                    && self
                        .screen
                        .cursor_x
                        >= target_stored
                {
                    break;
                }
                let cell = source
                    .grid()
                    .cell(source_x, source_y);
                if source_x
                    + u32::from(
                        cell.character
                            .width(),
                    )
                    > x + width
                {
                    break;
                }
                let (target_x, target_y) = (
                    self.screen
                        .cursor_x,
                    self.screen
                        .cursor_y,
                );
                self.screen
                    .grid_mut()
                    .view_set_cell(target_x, target_y, &cell);
                // Floating origins may be negative: C tests visibility after unsigned conversion.
                if !window_position_is_visible(
                    &ranges,
                    self.screen
                        .cursor_x
                        .wrapping_add_signed(pane_x),
                ) {
                    break;
                }
                context.flags &= TtyContextFlags::OVERLAY_SYNC | TtyContextFlags::SYNC;
                self.dispatch(TtyCommand::Cell(&cell), &mut context);
                let mut cursor = context.cursor();
                cursor.x += 1;
                context.move_cursor(cursor);
                self.screen
                    .cursor_x += 1;
            }
            self.screen
                .cursor_y += 1;
        }
        self.screen
            .cursor_x = cursor_x;
        self.screen
            .cursor_y = cursor_y;
    }

    pub(crate) fn preview_rows(&mut self, source: &Screen, width: u32, height: Option<u32>) {
        let (cursor_x, cursor_y) = (
            self.screen
                .cursor_x,
            self.screen
                .cursor_y,
        );
        let shows_cursor = source
            .mode
            .contains(ScreenMode::CURSOR);
        let grid = source.grid();
        let (source_width, source_height, history_size) = (grid.width, grid.height, grid.history_size);
        let copy_height = height.unwrap_or(source_height);
        let view_start = |cursor: u32, view: u32, size: u32| {
            let mut start = cursor.saturating_sub(view / 3);
            if view > size.saturating_sub(start) {
                start = size.saturating_sub(view);
            }
            start
        };
        let (x, y) = if shows_cursor {
            (
                view_start(source.cursor_x, width, source_width),
                height.map_or(0, |rows| view_start(source.cursor_y, rows, source_height)),
            )
        } else {
            (0, 0)
        };
        self.fast_copy(source, x, history_size + y, width, copy_height);
        if shows_cursor {
            let mut cell = source
                .grid()
                .view_cell(source.cursor_x, source.cursor_y);
            cell.attributes
                .insert(CellAttributes::REVERSE);
            self.set_cursor(Some(cursor_x + (source.cursor_x - x)), Some(cursor_y + (source.cursor_y - y)));
            self.write_cell(&cell);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::screen_write::test_support::ScreenOptions;

    mod pane_boundaries {
        use super::*;
        use crate::app::server_client::ClientFlags;
        use crate::terminal::input::test_support::PaneFixture;

        /// Given two attached clients, when a pane needs redraw, then neither receives incremental output.
        #[test]
        fn pane_redraw_stops_dispatch_at_first_client() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            {
                // Given
                let fixture = PaneFixture::new(2);
                let core = fixture.core();
                core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(fixture.pane())
                        .unwrap()
                        .flags
                        .insert(PaneFlags::REDRAW);
                });

                // When
                fixture.parse(b"A");

                // Then
                for index in 0..2 {
                    assert!(
                        fixture
                            .tty_bytes(index)
                            .is_empty(),
                        "client {index} received incremental output"
                    );
                }
                core.with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    let cell = pane
                        .base()
                        .grid()
                        .view_cell(0, 0);
                    assert_eq!(
                        cell.character
                            .as_bytes(),
                        b"A",
                        "redraw discarded the screen update"
                    );
                    assert!(
                        pane.flags
                            .contains(PaneFlags::REDRAW),
                        "redraw flag was cleared"
                    );
                });
            }
            {
                // Given: a client awaiting full redraw is skipped before the pane callback runs.
                let fixture = PaneFixture::new(2);
                let core = fixture.core();
                let clients = core.with_registry(|registry| registry.client_keys());
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(clients[0])
                        .unwrap()
                        .flags
                        .insert(ClientFlags::REDRAW_WINDOW);
                });

                // When
                fixture.parse(b"A");

                // Then
                core.with_registry(|registry| {
                    let skipped = registry
                        .client(clients[0])
                        .unwrap();
                    let other = registry
                        .client(clients[1])
                        .unwrap();
                    assert!(
                        skipped
                            .tty
                            .output_bytes()
                            .is_empty(),
                        "redraw client was not skipped"
                    );
                    assert!(
                        other
                            .tty
                            .output_bytes()
                            .contains(&b'A'),
                        "other client did not receive A"
                    );
                });
            }
        }

        /// Given a cursor-dependent style, when a run flushes, then expansion sees its start cursor.
        #[test]
        fn style_format_sees_cursor_at_flush_start() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(fixture.pane())
                    .unwrap();
                pane.options
                    .set_string(b"window-style", b"fg=#{?#{==:#{cursor_x},1},colour2,colour1}", false);
                pane.flags
                    .insert(PaneFlags::STYLECHANGED);
            });

            // When
            fixture.parse(b"A");

            // Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                assert_eq!(
                    pane.cached_gc
                        .foreground,
                    Colour::Palette(1),
                    "style did not see the run's start"
                );
                assert_eq!(
                    pane.base()
                        .cursor_x,
                    1,
                    "flush did not restore the final cursor"
                );
            });
        }
    }

    mod cells {
        use super::*;

        /// Given an empty screen, when a padding cell is written, then neither cursor nor grid changes.
        #[test]
        fn padding_cells_do_not_advance_the_cursor() {
            // Given
            let _options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(_options.core(), 4, 2, 0);
            let mut writer = ScreenWriter::resume(_options.core(), &mut screen, WriterState::default());
            let mut cell = grid_default_cell;
            cell.flags
                .insert(CellFlags::PADDING);
            // When
            writer.write_cell(&cell);
            // Then
            assert_eq!(
                (
                    writer
                        .screen
                        .cursor_x,
                    writer
                        .screen
                        .cursor_y
                ),
                (0, 0),
                "padding moved the cursor"
            );
            assert_eq!(
                writer
                    .screen
                    .grid()
                    .view_cell(0, 0),
                grid_default_cell,
                "padding changed the grid"
            );
        }
    }

    mod cursor {
        use super::*;

        /// Given origin mode and a limited region, when moving beyond it, then the cursor stops at its bottom.
        #[test]
        fn origin_motion_clamps_to_the_scroll_region() {
            // Given
            let _options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(_options.core(), 8, 6, 0);
            screen.scroll_upper = 2;
            screen.scroll_lower = 4;
            screen
                .mode
                .insert(ScreenMode::ORIGIN);
            let mut writer = ScreenWriter::resume(_options.core(), &mut screen, WriterState::default());
            // When
            writer.cursor_move(Some(20), Some(20), true);
            // Then
            assert_eq!(
                (
                    writer
                        .screen
                        .cursor_x,
                    writer
                        .screen
                        .cursor_y
                ),
                (7, 4),
                "origin bounds changed"
            );
        }
    }

    mod editing {
        use super::*;

        /// Given a wrap-pending cursor, when editing characters, then the grid and cursor stay untouched.
        #[test]
        fn edits_at_the_wrap_column_are_ignored() {
            // Given
            let _options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(_options.core(), 4, 2, 0);
            screen.cursor_x = 4;
            let mut writer = ScreenWriter::resume(_options.core(), &mut screen, WriterState::default());
            // When
            writer.insert_character(9, Colour::Default);
            writer.delete_character(9, Colour::Default);
            writer.clear_character(9, Colour::Default);
            // Then
            assert_eq!(
                writer
                    .screen
                    .cursor_x,
                4,
                "editing changed the wrap-pending cursor"
            );
            assert_eq!(
                writer
                    .screen
                    .grid()
                    .view_cell(0, 0),
                grid_default_cell,
                "editing changed the line"
            );
        }

        /// Given text and a shell mark, when clearing its line, then the text goes but the mark remains.
        #[test]
        fn line_clear_preserves_shell_marks() {
            // Given
            let _options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(_options.core(), 4, 2, 0);
            let mut cell = grid_default_cell;
            cell.character = Utf8Char::from_byte(b'x');
            screen
                .grid_mut()
                .view_set_cell(0, 0, &cell);
            screen
                .grid_mut()
                .line_mut(0)
                .flags
                .insert(LineFlags::OSC133);
            let mut writer = ScreenWriter::resume(_options.core(), &mut screen, WriterState::default());
            // When
            writer.clear_line(Colour::Default);
            // Then
            assert_eq!(
                writer
                    .screen
                    .grid()
                    .view_cell(0, 0),
                grid_default_cell,
                "clear retained text"
            );
            assert!(
                writer
                    .screen
                    .grid()
                    .line(0)
                    .flags
                    .contains(LineFlags::OSC133),
                "clear lost the shell mark"
            );
        }
    }

    mod preparation {
        use super::*;

        /// Given a detached screen, when preparing output, then its cursor and region are captured once.
        #[test]
        fn detached_output_captures_state_and_starts_overlay_sync() {
            // Given
            let _options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(_options.core(), 8, 6, 0);
            screen.cursor_x = 3;
            screen.cursor_y = 2;
            screen.scroll_upper = 1;
            screen.scroll_lower = 4;
            let mut writer = ScreenWriter::resume(_options.core(), &mut screen, WriterState::default());
            let mut context = empty_tty_context();
            assert_eq!(context.defaults, Cell::ZEROED, "empty context must keep C zeroed defaults");
            // When
            writer.init_tty_context(&mut context, true, true);
            // Then
            assert_eq!(
                context.cursor(),
                Point {
                    x: 3,
                    y: 2
                },
                "context lost the cursor"
            );
            assert_eq!((context.scroll_upper, context.scroll_lower), (1, 4), "context lost the region");
            assert_eq!(context.defaults, grid_default_cell, "writer defaults were not installed");
            assert!(
                context
                    .flags
                    .contains(TtyContextFlags::OVERLAY_SYNC | TtyContextFlags::SYNC),
                "first command was not synchronized"
            );
            writer.init_tty_context(&mut context, true, false);
            assert!(
                !context
                    .flags
                    .intersects(TtyContextFlags::OVERLAY_SYNC | TtyContextFlags::SYNC),
                "synchronization restarted"
            );
        }
    }

    mod copying {
        use super::*;

        /// Given a zero-height preview, when highlighting is disabled or enabled, then only the highlight advances.
        #[test]
        fn keep_axis_and_empty_preview_without_highlight_preserve_cursor() {
            // Given
            let _options = ScreenOptions::install();
            let mut screen = Screen::default();
            let mut source = Screen::default();
            screen.init(_options.core(), 12, 4, 0);
            source.init(_options.core(), 12, 4, 0);
            source
                .mode
                .remove(ScreenMode::CURSOR);
            let mut writer = ScreenWriter::resume(_options.core(), &mut screen, WriterState::default());
            // When / Then
            writer.cursor_move(Some(5), Some(2), false);
            writer.cursor_move(None, Some(3), false);
            assert_eq!(
                (
                    writer
                        .screen
                        .cursor_x,
                    writer
                        .screen
                        .cursor_y
                ),
                (5, 3),
                "kept axis changed"
            );
            writer.preview_rows(&source, 5, Some(0));
            assert_eq!(
                (
                    writer
                        .screen
                        .cursor_x,
                    writer
                        .screen
                        .cursor_y
                ),
                (5, 3),
                "empty preview changed cursor"
            );
            source
                .mode
                .insert(ScreenMode::CURSOR);
            writer.preview_rows(&source, 5, Some(0));
            assert_eq!(
                (
                    writer
                        .screen
                        .cursor_x,
                    writer
                        .screen
                        .cursor_y
                ),
                (6, 3),
                "highlight did not advance"
            );
            writer.finish();
            source.free();
            screen.free();
        }
    }

    mod scrolling {
        use super::*;

        /// Given a zero-size screen, when scrolling and clearing, then there are no rows and no cursor movement.
        #[test]
        fn empty_screen_has_no_scroll_or_clear_rows() {
            // Given
            let _options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(_options.core(), 0, 0, 0);
            let mut writer = ScreenWriter::resume(_options.core(), &mut screen, WriterState::default());
            assert_eq!(region_rows(writer.screen), 0, "empty region has rows");
            // When
            writer.scroll_up(9, Colour::Default);
            writer.clear_end_of_screen(Colour::Default);
            writer.clear_start_of_screen(Colour::Default);
            writer.finish();
            // Then
            assert_eq!((screen.cursor_x, screen.cursor_y), (0, 0), "empty screen cursor changed");
            screen.free();
        }
    }
}
