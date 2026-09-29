use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::app::paste::{paste_add, paste_get_top, paste_set_bytes};
pub use crate::app::server_client::Client;
use crate::app::tmux::get_timer;
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal, c_string_bytes, try_build_bytes};
use crate::platform::compat::strtonum::strtonum;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DueDeadline};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_carriagereturn, screen_write_cell, screen_write_cursormove, screen_write_deleteline,
    screen_write_insertline, screen_write_linefeed, screen_write_nputs, screen_write_nputs_bytes,
    screen_write_putc, screen_write_setselection, screen_write_strlen,
};
use crate::terminal::style::style_apply;
pub use crate::terminal::tty::TtyCommandContext;
use crate::terminal::tty::tty_window_offset;
use crate::terminal::tty_acs::tty_acs_get;
use crate::terminal::tty_keys::MouseEvent;
use crate::ui::status::status_message_set;
use bstr::{BStr, BString, ByteSlice};
use std::cell::RefCell;
use std::ffi::{CStr, CString};
use std::rc::Rc;
use std::time::Duration;
use std::{ptr, slice};
use tokio::time::Instant;

use crate::command::arguments::Args;
pub use crate::command::arguments::ArgumentParseSpec;
use crate::command::arguments::args_parse;
use crate::command::cmd::{CmdFlow, CmdResult, cmd_mouse_at, cmd_mouse_pane};
use crate::command::cmd_queue::{QueueItemId, cmdq_get_callback};
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
pub use crate::format::FormatTree;
use crate::format::draw::format_draw;
use crate::format::{format_grid_hyperlink, format_grid_line, format_grid_word, format_single};
use crate::mux::model::{ModelHandle, SessionKey};
pub use crate::mux::session::Session;
use crate::mux::session::{session_add_ref, session_remove_ref};

use crate::mux::window::{
    ModeCommandArgs, ModeCtx, ModeId, ModeInitArgs, ModeStateScreen, WindowModeDescriptor,
    window_pane_reset_mode, window_pane_scrollbar_overlay_visible, window_pane_scrollbar_redraw,
    window_pane_scrollbar_show, window_set_active_pane,
};
pub use crate::mux::window::{Pane, WinLink};
use crate::terminal::colour::Colour;
use crate::terminal::grid::{
    Cell, CellAttributes, CellFlags, Grid, GridFlags, Line, LineFlags, grid_default_cell,
};
use crate::terminal::grid_reader::GridReader;
pub use crate::terminal::input::InputParser;
use crate::terminal::input::{input_init, input_parse_screen};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::{ModeKeys, Selection};
use crate::terminal::utf8::{Utf8Char, utf8_from_bytes, utf8_to_data};

use crate::process::job::{JobCallbacks, job_run};

use crate::events::{Notification, NotificationData, events_fire};
use crate::platform::xmalloc::{xcalloc, xmalloc, xrealloc, xreallocarray, xstrdup};

use crate::platform::libc_bindings::{
    free, memcmp, memcpy, regcomp, regexec, regfree, strcspn, strlen, tolower,
};
pub use crate::platform::libc_bindings::{regex_t, regmatch_t, size_t, ssize_t, u_char, u_int, uint64_t};
#[derive(Default)]
pub struct CopyModeState {
    pub screen: Screen,
    pub backing: *mut Screen,
    pub backing_written: i32,
    pub ictx: Option<Box<InputParser>>,
    pub sync_added: u32,
    pub sync_collected: u32,
    pub sync_generation: u32,
    pub viewmode: i32,
    pub oy: u32,
    pub selx: u32,
    pub sely: u32,
    pub endselx: u32,
    pub endsely: u32,
    pub cursordrag: CopyCursorDrag,
    pub modekeys: i32,
    pub lineflag: CopyLineSelection,
    pub rectflag: i32,
    pub scroll_exit: i32,
    pub hide_position: i32,
    pub line_numbers: i32,
    pub selflag: CopySelectionUnit,
    pub recentre_state: CopyRecentreState,
    pub recentre_line: u32,
    pub separators: Option<Box<BString>>,
    pub dx: u32,
    pub dy: u32,
    pub selrx: u32,
    pub selry: u32,
    pub endselrx: u32,
    pub endselry: u32,
    pub cx: u32,
    pub cy: u32,
    pub lastcx: u32,
    pub lastsx: u32,
    pub mx: u32,
    pub my: u32,
    pub showmark: i32,
    pub searchtype: i32,
    pub searchdirection: i32,
    pub searchregex: i32,
    pub searchstr: *mut ::core::ffi::c_char,
    pub searchmark: *mut u8,
    pub searchcount: i32,
    pub searchmore: i32,
    pub searchall: i32,
    pub searchx: i32,
    pub searchy: i32,
    pub searcho: i32,
    pub searchgen: u8,
    pub timeout: i32,
    pub jumptype: i32,
    pub jumpchar: *mut Utf8Char,
    pub drag_deadline_order: Option<DeadlineDispatchOrder>,
    pub refresh_deadline_order: Option<DeadlineDispatchOrder>,
    pub refresh_active: i32,
}

impl CopyModeState {
    #[inline]
    fn visible_row(&self, grid: &Grid, row: u32) -> u32 {
        grid.history_size - self.oy + row
    }

    fn sync_snapshot(&mut self, source: &Grid) {
        self.sync_added = source.scroll_added;
        self.sync_collected = source.scroll_collected;
        self.sync_generation = source.scroll_generation;
    }

    fn sync_backing(&mut self, source: &Screen, destination: &mut Screen) -> bool {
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

    fn scroll_to(&mut self, grid: &Grid, x: u32, y: u32) -> bool {
        let old_scroll = self.oy;
        self.cx = x;
        let view_top = grid.history_size - self.oy;
        if y >= view_top && y < view_top + grid.height {
            self.cy = y - view_top;
            return false;
        }

        let gap = grid.height / 4;
        let offset = if y < grid.height {
            self.cy = y;
            0
        } else if y > grid.history_size + grid.height - gap {
            self.cy = y - grid.history_size;
            grid.history_size
        } else {
            let offset = y + gap - grid.height;
            self.cy = y - offset;
            offset
        };
        self.oy = grid.history_size - offset;
        self.oy != old_scroll
    }

    fn visible_lines(&self, grid: &Grid) -> (u32, u32) {
        let mut start = grid.history_size - self.oy;
        while start > 0
            && grid
                .line(start - 1)
                .flags
                .contains(LineFlags::WRAPPED)
        {
            start -= 1;
        }
        (start, grid.history_size - self.oy + grid.height)
    }

    fn search_mark_index(&self, grid: &Grid, x: u32, y: u32) -> Option<u32> {
        let first_row = grid.history_size - self.oy;
        if y < first_row || grid.height == 0 || y - first_row >= grid.height {
            return None;
        }
        Some((y - first_row) * grid.width + x)
    }

    fn move_after_search_mark(&self, grid: &Grid, x: &mut u32, y: &mut u32, wrap: bool) {
        let Some(start) = self.search_mark_index(grid, *x, *y) else {
            return;
        };
        // SAFETY: search marks are allocated as exactly one byte per visible grid cell.
        let marks = unsafe { slice::from_raw_parts(self.searchmark, (grid.width * grid.height) as usize) };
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

    fn mark_search_match(&mut self, grid: &Grid, x: u32, y: u32, mut width: u32, regex: bool) -> u32 {
        let Some(start) = self.search_mark_index(grid, x, y) else {
            return width;
        };
        width = window_copy_clip_width(width, start, grid.width, grid.height);
        let mut marked_width = width;
        let mut index = start;
        // SAFETY: search marks are allocated as exactly one byte per visible grid cell.
        let marks = unsafe { slice::from_raw_parts_mut(self.searchmark, (grid.width * grid.height) as usize) };
        while index < start + marked_width {
            if !regex {
                let cell = window_copy_grid_cell(grid, x + (index - start), y);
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
        // SAFETY: search marks are allocated as exactly one byte per visible grid cell.
        let marks = unsafe { slice::from_raw_parts(self.searchmark, (grid.width * grid.height) as usize) };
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

    fn search_match_at_cursor(&self, grid: &Grid) -> Option<BString> {
        if self
            .searchmark
            .is_null()
        {
            return None;
        }
        let cursor_y = self.visible_row(grid, self.cy);
        let mut at = self.search_mark_index(grid, self.cx, cursor_y)?;
        // SAFETY: search marks are allocated as exactly one byte per visible grid cell.
        let marks = unsafe { slice::from_raw_parts(self.searchmark, (grid.width * grid.height) as usize) };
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
            let cell = window_copy_grid_cell(grid, column, grid.history_size - self.oy + row);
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

    fn line_number_mode(&self, core: &CoreState, owner: OptionOwner) -> i32 {
        if self.line_numbers == 0 {
            return CopyLineNumberMode::WINDOW_COPY_LINE_NUMBERS_OFF.0 as i32;
        }
        // C narrows the option to int before dispatching the mode.
        let mode = option_number(core, owner, b"copy-mode-line-numbers") as i32;
        if self.line_numbers == 2 && mode == CopyLineNumberMode::WINDOW_COPY_LINE_NUMBERS_OFF.0 as i32 {
            return CopyLineNumberMode::WINDOW_COPY_LINE_NUMBERS_DEFAULT.0 as i32;
        }
        mode
    }

    fn line_numbers_are_absolute(&self, core: &CoreState, owner: OptionOwner) -> bool {
        match self.line_number_mode(core, owner) {
            2 | 3 | 4 => true,
            0 | 1 => false,
            _ => crate::fatalx!("bad line number mode"),
        }
    }

    fn line_numbers_active(&self, core: &CoreState, owner: OptionOwner) -> bool {
        self.line_number_mode(core, owner) != CopyLineNumberMode::WINDOW_COPY_LINE_NUMBERS_OFF.0 as i32
    }

    fn line_number_width(&self, grid: &Grid, core: &CoreState, owner: OptionOwner) -> u32 {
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

    fn cursor_offset(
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

    fn cursor_unoffset(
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

    fn cursor_limit(&self, grid: &Grid, row: u32, allow_one_more: bool, vi_mode: bool) -> u32 {
        if allow_one_more || !vi_mode {
            grid.line_length(row)
        } else {
            grid.line_limit(row)
        }
    }

    fn adjust_selection(&self, screen: &Screen, grid: &Grid, mut x: u32, mut y: u32) -> (i32, u32, u32) {
        let screen_grid = screen.grid();
        let screen_top = grid.history_size - self.oy;
        let relative_position;
        if y < screen_top {
            relative_position = CopyRelativePosition::WINDOW_COPY_REL_POS_ABOVE.0 as i32;
            if self.rectflag == 0 {
                x = 0;
            }
            y = 0;
        } else if y >= screen_top + screen_grid.height {
            relative_position = CopyRelativePosition::WINDOW_COPY_REL_POS_BELOW.0 as i32;
            if self.rectflag == 0 {
                x = screen_grid.width - 1;
            }
            y = screen_grid.height - 1;
        } else {
            relative_position = CopyRelativePosition::WINDOW_COPY_REL_POS_ON_SCREEN.0 as i32;
            y -= screen_top;
        }
        (relative_position, x, y)
    }

    fn next_word_end_position(&self, grid: &Grid, separators: &BStr, vi_mode: bool) -> (u32, u32) {
        let absolute_y = self.visible_row(grid, self.cy);
        let mut reader = GridReader::new(grid, self.cx, absolute_y);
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

    fn previous_word_position(&self, grid: &Grid, separators: &BStr) -> (u32, u32) {
        let absolute_y = self.visible_row(grid, self.cy);
        let mut reader = GridReader::new(grid, self.cx, absolute_y);
        reader.cursor_previous_word(separators, false, true);
        reader.cursor()
    }

    fn synchronize_cursor_end(&mut self, grid: &Grid, vi_mode: bool, mut begin: bool, no_reset: bool) {
        let mut x = self.cx;
        let mut y = self.visible_row(grid, self.cy);
        match self.selflag {
            CopySelectionUnit::SEL_WORD => {
                let separators = self
                    .separators
                    .as_deref()
                    .expect("word selection has separators")
                    .clone();
                if !no_reset {
                    begin = false;
                    if self.dy > y || self.dy == y && self.dx > x {
                        (x, y) = self.previous_word_position(grid, separators.as_bstr());
                        begin = true;
                        self.endselx = self.endselrx;
                        self.endsely = self.endselry;
                    } else {
                        if x >= grid.line_length(y) || grid.in_set(x + 1, y, GridReader::WHITESPACE) == 0 {
                            (x, y) = self.next_word_end_position(grid, separators.as_bstr(), vi_mode);
                        }
                        self.selx = self.selrx;
                        self.sely = self.selry;
                    }
                }
            }
            CopySelectionUnit::SEL_LINE => {
                if !no_reset {
                    begin = false;
                    if self.dy > y {
                        x = 0;
                        begin = true;
                        self.endselx = self.endselrx;
                        self.endsely = self.endselry;
                    } else {
                        if y < self.endselry {
                            y = self.endselry;
                        }
                        x = grid.line_length(y);
                        self.selx = self.selrx;
                        self.sely = self.selry;
                    }
                }
            }
            CopySelectionUnit::SEL_CHAR | _ => {}
        }
        if begin {
            self.selx = x;
            self.sely = y;
        } else {
            self.endselx = x;
            self.endsely = y;
        }
    }

    fn synchronize_cursor(&mut self, grid: &Grid, vi_mode: bool, no_reset: bool) {
        match self.cursordrag {
            CopyCursorDrag::CURSORDRAG_ENDSEL => self.synchronize_cursor_end(grid, vi_mode, false, no_reset),
            CopyCursorDrag::CURSORDRAG_SEL => self.synchronize_cursor_end(grid, vi_mode, true, no_reset),
            CopyCursorDrag::CURSORDRAG_NONE | _ => {}
        }
    }

    fn start_selection(&mut self, grid: &Grid) {
        self.selx = self.cx;
        self.sely = self.visible_row(grid, self.cy);
        self.endselx = self.selx;
        self.endsely = self.sely;
        self.cursordrag = CopyCursorDrag::CURSORDRAG_ENDSEL;
    }

    fn set_mark(&mut self, grid: &Grid) {
        self.mx = self.cx;
        self.my = self.visible_row(grid, self.cy);
        self.showmark = 1;
    }

    fn jump_to_mark(&mut self, grid: &Grid) {
        let old_x = self.cx;
        let old_y = self.visible_row(grid, self.cy);
        self.cx = self.mx;
        if self.my < grid.history_size {
            self.cy = 0;
            self.oy = grid.history_size - self.my;
        } else {
            self.cy = self.my - grid.history_size;
            self.oy = 0;
        }
        self.mx = old_x;
        self.my = old_y;
        self.showmark = 1;
    }

    fn word_at(&self, core: &CoreState, grid: &Grid, x: u32, y: u32) -> Option<CString> {
        format_grid_word(core, grid, x, self.visible_row(grid, y))
    }

    fn line_at(&self, grid: &Grid, y: u32) -> Option<CString> {
        format_grid_line(grid, self.visible_row(grid, y))
    }

    fn hyperlink_at(&self, grid: &Grid, pane_screen: &Screen, x: u32, y: u32) -> Option<CString> {
        format_grid_hyperlink(grid, x, grid.history_size + y, pane_screen)
    }

    fn mouse_selection_position(
        &self,
        grid: &Grid,
        core: &CoreState,
        owner: OptionOwner,
        x: u32,
        y: u32,
    ) -> Option<(bool, bool)> {
        if self
            .screen
            .sel
            .is_none()
        {
            return None;
        }
        let screen_grid = self
            .screen
            .grid();
        let screen_width = screen_grid.width;
        let screen_top = grid.history_size - self.oy;
        let start_x = self.cursor_offset(grid, core, owner, self.selx, screen_width);
        if self.sely >= screen_top
            && self.sely - screen_top < screen_grid.height
            && x == start_x
            && y == self.sely - screen_top
        {
            return Some((true, false));
        }
        let end_x = self.cursor_offset(grid, core, owner, self.endselx, screen_width);
        if self.endsely >= screen_top
            && self.endsely - screen_top < screen_grid.height
            && x == end_x
            && y == self.endsely - screen_top
        {
            return Some((false, true));
        }
        let cursor_x = self.cursor_offset(grid, core, owner, self.cx, screen_width);
        if (x != cursor_x || y != self.cy)
            && !self
                .screen
                .check_selection(x, y)
        {
            return None;
        }

        let mouse_x = self.cursor_unoffset(grid, core, owner, x, screen_width);
        let row_width = i128::from(screen_width) + 1;
        let mouse_position = (i128::from(screen_top) + i128::from(y)) * row_width + i128::from(mouse_x);
        let start_position = i128::from(self.sely) * row_width + i128::from(self.selx);
        let end_position = i128::from(self.endsely) * row_width + i128::from(self.endselx);
        let on_start = (mouse_position - start_position).abs() <= (mouse_position - end_position).abs();
        Some((on_start, !on_start))
    }

    fn previous_matching_bracket(&self, grid: &Grid) -> MatchingBracketMove {
        const OPENING: &[u8; 3] = b"{[(";
        const CLOSING: &[u8; 3] = b"}])";

        let mut column = self.cx;
        let mut row = self.visible_row(grid, self.cy);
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

    fn next_matching_bracket(&self, grid: &Grid) -> MatchingBracketMove {
        const OPENING: &[u8; 3] = b"{[(";
        const CLOSING: &[u8; 3] = b"}])";

        let mut column = self.cx;
        let mut row = self.visible_row(grid, self.cy);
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
                return MatchingBracketMove::ViClosing(self.cx, self.visible_row(grid, self.cy));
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

enum MatchingBracketMove {
    None,
    Position(u32, u32),
    PreviousWord,
    NextWordEnd,
    ViClosing(u32, u32),
}

#[derive(Clone, Copy)]
struct CopyRenderState<'a> {
    backing: &'a Screen,
    history_offset: u32,
    cursor_x: u32,
    cursor_y: u32,
    mark_x: u32,
    mark_y: u32,
    show_mark: bool,
    search_marks: *mut u8,
    search_direction: i32,
    line_number_mode: i32,
    line_number_width: u32,
    screen_width: u32,
    hide_position: bool,
}

impl<'a> CopyRenderState<'a> {
    fn new(data: &CopyModeState, backing: &'a Screen, core: &CoreState, owner: OptionOwner) -> Self {
        let grid = backing.grid();
        Self {
            backing,
            history_offset: data.oy,
            cursor_x: data.cx,
            cursor_y: data.cy,
            mark_x: data.mx,
            mark_y: data.my,
            show_mark: data.showmark != 0,
            search_marks: data.searchmark,
            search_direction: data.searchdirection,
            line_number_mode: data.line_number_mode(core, owner),
            line_number_width: data.line_number_width(grid, core, owner),
            screen_width: data
                .screen
                .grid()
                .width,
            hide_position: data.hide_position != 0,
        }
    }

    fn search_mark_index(&self, grid: &Grid, x: u32, y: u32) -> Option<u32> {
        let first_row = grid.history_size - self.history_offset;
        if y < first_row || grid.height == 0 || y - first_row >= grid.height {
            return None;
        }
        Some((y - first_row) * grid.width + x)
    }

    unsafe fn search_match_bounds(&self, grid: &Grid, at: u32) -> (u32, u32) {
        let last = grid.height * grid.width - 1;
        let mark = *self
            .search_marks
            .offset(at as isize);
        let mut start = at;
        let mut end = at;
        while start != 0
            && *self
                .search_marks
                .offset(start as isize)
                == mark
        {
            start -= 1;
        }
        if *self
            .search_marks
            .offset(start as isize)
            != mark
        {
            start += 1;
        }
        while end != last
            && *self
                .search_marks
                .offset(end as isize)
                == mark
        {
            end += 1;
        }
        if *self
            .search_marks
            .offset(end as isize)
            != mark
        {
            end -= 1;
        }
        (start, end)
    }

    fn cursor_offset(&self, cursor_x: u32) -> u32 {
        if self.line_number_width == 0 {
            return cursor_x;
        }
        let content_width = if self.line_number_width >= self.screen_width {
            1
        } else {
            self.screen_width - self.line_number_width
        };
        if cursor_x >= content_width {
            self.screen_width - 1
        } else {
            self.line_number_width + cursor_x
        }
    }
}

struct CopyLineStyle {
    position: Cell,
    search_match: Cell,
    current_search_match: Cell,
    mark: Cell,
    current_line: Cell,
    line_number: Cell,
    current_line_number: Cell,
    position_text: Option<BString>,
}

impl ModeStateScreen for CopyModeState {
    fn mode_screen(&mut self) -> ptr::NonNull<Screen> {
        ptr::NonNull::from(&mut self.screen)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(transparent)]
pub struct CopyRecentreState(pub ::core::ffi::c_uint);
impl CopyRecentreState {
    pub const RECENTRE_TOP: Self = Self(0);
    pub const RECENTRE_MIDDLE: Self = Self(1);
    pub const RECENTRE_BOTTOM: Self = Self(2);
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(transparent)]
pub struct CopySelectionUnit(pub ::core::ffi::c_uint);
impl CopySelectionUnit {
    pub const SEL_CHAR: Self = Self(0);
    pub const SEL_WORD: Self = Self(1);
    pub const SEL_LINE: Self = Self(2);
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(transparent)]
pub struct CopyLineSelection(pub ::core::ffi::c_uint);
impl CopyLineSelection {
    pub const LINE_SEL_NONE: Self = Self(0);
    pub const LINE_SEL_LEFT_RIGHT: Self = Self(1);
    pub const LINE_SEL_RIGHT_LEFT: Self = Self(2);
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(transparent)]
pub struct CopyCursorDrag(pub ::core::ffi::c_uint);
impl CopyCursorDrag {
    pub const CURSORDRAG_NONE: Self = Self(0);
    pub const CURSORDRAG_ENDSEL: Self = Self(1);
    pub const CURSORDRAG_SEL: Self = Self(2);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct CopyCommandAction(pub ::core::ffi::c_uint);
impl CopyCommandAction {
    pub const WINDOW_COPY_CMD_NOTHING: Self = Self(0);
    pub const WINDOW_COPY_CMD_MOVE: Self = Self(1);
    pub const WINDOW_COPY_CMD_REDRAW: Self = Self(2);
    pub const WINDOW_COPY_CMD_CANCEL: Self = Self(3);
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum CopyCommandClear {
    Always,
    Never,
    EmacsOnly,
}
impl CopyCommandClear {
    const WINDOW_COPY_CMD_CLEAR_ALWAYS: Self = Self::Always;
    const WINDOW_COPY_CMD_CLEAR_NEVER: Self = Self::Never;
    const WINDOW_COPY_CMD_CLEAR_EMACS_ONLY: Self = Self::EmacsOnly;
}
pub struct CopyCommandContext {
    pane: *mut Pane,
    mode_id: ModeId,
    pub args: *mut Args,
    pub wargs: *mut Args,
    pub m: *mut MouseEvent,
    pub c: *mut Client,
    pub s: *mut Session,
    pub wl: *mut WinLink,
    state: Rc<RefCell<CopyModeState>>,
}
struct CopyCommand {
    name: &'static CStr,
    minargs: u32,
    maxargs: u32,
    args: ArgumentParseSpec,
    readonly: bool,
    clear: CopyCommandClear,
    handler: unsafe fn(&mut ModeCtx<'_>, &mut CopyCommandContext) -> CopyCommandAction,
}
#[derive(Copy, Clone)]
#[repr(C)]
struct CopyCellText {
    pub d: *const ::core::ffi::c_char,
    pub dlen: usize,
    pub allocated: i32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
struct CopyRecentreTarget(pub ::core::ffi::c_uint);
impl CopyRecentreTarget {
    pub const MIDDLE: Self = Self(0);
    pub const TOP: Self = Self(1);
    pub const BOTTOM: Self = Self(2);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
struct CopySearchOrJump(pub ::core::ffi::c_uint);
impl CopySearchOrJump {
    pub const WINDOW_COPY_OFF: Self = Self(0);
    pub const WINDOW_COPY_SEARCHUP: Self = Self(1);
    pub const WINDOW_COPY_SEARCHDOWN: Self = Self(2);
    pub const WINDOW_COPY_JUMPFORWARD: Self = Self(3);
    pub const WINDOW_COPY_JUMPBACKWARD: Self = Self(4);
    pub const WINDOW_COPY_JUMPTOFORWARD: Self = Self(5);
    pub const WINDOW_COPY_JUMPTOBACKWARD: Self = Self(6);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
struct CopyRelativePosition(pub ::core::ffi::c_uint);
impl CopyRelativePosition {
    pub const WINDOW_COPY_REL_POS_ABOVE: Self = Self(0);
    pub const WINDOW_COPY_REL_POS_ON_SCREEN: Self = Self(1);
    pub const WINDOW_COPY_REL_POS_BELOW: Self = Self(2);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct CopyLineNumberMode(pub ::core::ffi::c_uint);
impl CopyLineNumberMode {
    pub const WINDOW_COPY_LINE_NUMBERS_OFF: Self = Self(0);
    pub const WINDOW_COPY_LINE_NUMBERS_DEFAULT: Self = Self(1);
    pub const WINDOW_COPY_LINE_NUMBERS_ABSOLUTE: Self = Self(2);
    pub const WINDOW_COPY_LINE_NUMBERS_RELATIVE: Self = Self(3);
    pub const WINDOW_COPY_LINE_NUMBERS_HYBRID: Self = Self(4);
}
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::UCHAR_MAX;
pub use crate::platform::libc_bindings::{INT_MAX, REG_EXTENDED, REG_ICASE, REG_NOTBOL, UINT_MAX};
pub const MODEKEY_EMACS: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const MODEKEY_VI: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const MOUSE_MASK_BUTTONS: ::core::ffi::c_int = 195 as ::core::ffi::c_int;
pub const MOUSE_WHEEL_UP: ::core::ffi::c_int = 64 as ::core::ffi::c_int;
pub const MOUSE_WHEEL_DOWN: ::core::ffi::c_int = 65 as ::core::ffi::c_int;

pub const JOB_NOWAIT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub static window_copy_mode: WindowModeDescriptor = {
    let mut descriptor =
        WindowModeDescriptor::native(c"copy-mode", None, 0, window_copy_init, window_copy_mode_teardown);
    descriptor.resize = Some(window_copy_mode_resize);
    descriptor.style_changed = Some(window_copy_mode_style_changed);
    descriptor.key_table = Some(window_copy_mode_key_table);
    descriptor.command = Some(window_copy_mode_command);
    descriptor.formats = Some(window_copy_mode_formats);
    descriptor.screen = Some(window_copy_mode_screen);
    descriptor
};
pub static window_view_mode: WindowModeDescriptor = {
    let mut descriptor =
        WindowModeDescriptor::native(c"view-mode", None, 0, window_copy_view_init, window_copy_mode_teardown);
    descriptor.resize = Some(window_copy_mode_resize);
    descriptor.style_changed = Some(window_copy_mode_style_changed);
    descriptor.key_table = Some(window_copy_mode_key_table);
    descriptor.command = Some(window_copy_mode_command);
    descriptor.formats = Some(window_copy_mode_formats);
    descriptor.screen = Some(window_copy_mode_screen);
    descriptor
};

unsafe fn window_copy_with_current_mode<T>(
    pane: *mut Pane,
    callback: impl FnOnce(&mut ModeCtx<'_>) -> T,
) -> Option<T> {
    let pane = &*pane;
    let id = pane.current_mode_id()?;
    pane.model()
        .state()
        .with_mode(id, callback)
}

unsafe fn window_copy_mode_is_current(context: &ModeCtx<'_>) -> bool {
    let pane = &*context.pane();
    pane.current_mode_id() == Some(context.id())
}

fn window_copy_mode_id(pane: &Pane) -> Option<ModeId> {
    let descriptor = pane.current_mode_descriptor()?;
    if !ptr::eq(descriptor, &window_copy_mode) && !ptr::eq(descriptor, &window_view_mode) {
        return None;
    }
    pane.current_mode_id()
}

pub const WINDOW_COPY_SEARCH_TIMEOUT: ::core::ffi::c_int = 10000 as ::core::ffi::c_int;
pub const WINDOW_COPY_SEARCH_ALL_TIMEOUT: ::core::ffi::c_int = 200 as ::core::ffi::c_int;
pub const WINDOW_COPY_SEARCH_MAX_LINE: ::core::ffi::c_int = 2000 as ::core::ffi::c_int;
pub const WINDOW_COPY_DRAG_REPEAT_TIME: ::core::ffi::c_int = 50000 as ::core::ffi::c_int;
pub const WINDOW_COPY_REFRESH_INTERVAL: ::core::ffi::c_int = 50000 as ::core::ffi::c_int;
unsafe fn window_copy_arm_deadline_ctx(context: &mut ModeCtx<'_>, kind: DeadlineKind) {
    let state = context.state::<CopyModeState>();
    let (order, interval) = {
        let data = state.borrow();
        match kind {
            DeadlineKind::CopyDrag => (
                data.drag_deadline_order
                    .expect("copy mode has no drag deadline order"),
                WINDOW_COPY_DRAG_REPEAT_TIME,
            ),
            DeadlineKind::CopyRefresh => (
                data.refresh_deadline_order
                    .expect("copy mode has no refresh deadline order"),
                WINDOW_COPY_REFRESH_INTERVAL,
            ),
            _ => return,
        }
    };
    let (core, owner) = context.deadline_owner();
    if core
        .try_arm(owner, kind, order, Instant::now() + Duration::from_micros(interval as u64))
        .is_err()
    {
        crate::fatalx!("out of memory");
    }
}
unsafe fn window_copy_handle_drag_deadline(context: &mut ModeCtx<'_>) {
    if !window_copy_mode_is_current(context) {
        return;
    }
    let state = context.state::<CopyModeState>();
    let edge = {
        let data = state.borrow();
        if data.cy == 0 {
            -1
        } else if data.cy
            == data
                .screen
                .grid()
                .height
                - 1
        {
            1
        } else {
            0
        }
    };
    if edge == -1 {
        window_copy_arm_deadline_ctx(context, DeadlineKind::CopyDrag);
        window_copy_cursor_vertical(context, true, true);
    } else if edge == 1 {
        window_copy_arm_deadline_ctx(context, DeadlineKind::CopyDrag);
        window_copy_cursor_vertical(context, false, true);
    }
}
unsafe fn window_copy_clone_screen(
    mut src: *mut Screen,
    mut hint: *mut Screen,
    mut cx: *mut u32,
    mut cy: *mut u32,
    mut trim: i32,
) -> *mut Screen {
    let mut dst: *mut Screen = ptr::null_mut();
    let mut gl: *const Line = ptr::null();
    let mut sy: u32 = 0;
    let mut reflow: i32 = 0;
    dst = Box::into_raw(Box::new(Screen::default()));
    let source = &*src;
    let source_grid = source.grid();
    let hint_screen = &*hint;
    let hint_grid = hint_screen.grid();
    sy = source_grid.history_size + source_grid.height;
    if trim != 0 {
        while sy > source_grid.history_size {
            gl = (source.grid())
                .peek_line(sy - 1)
                .map_or(ptr::null(), ptr::from_ref);
            if gl.is_null() || (*gl).used_cell_count() != 0 as u_int {
                break;
            }
            sy -= 1;
        }
    }
    crate::log_debug!(
        "window_copy_clone_screen: target screen is {}x{}, source {}x{}",
        source_grid.width,
        sy,
        hint_grid.width,
        source_grid.history_size + source_grid.height,
    );
    (&mut *dst).init(source_grid.width, sy, source_grid.history_limit);
    {
        let destination = &mut *dst;
        let (destination_height, destination_history_size, destination_width) = {
            let destination_grid = destination.grid_mut();
            destination_grid
                .flags
                .insert(GridFlags::HISTORY);
            destination_grid.duplicate_lines(0, source.grid(), 0, sy);
            destination_grid.height = sy - source_grid.history_size;
            destination_grid.history_size = source_grid.history_size;
            destination_grid.history_scrolled = source_grid.history_scrolled;
            (destination_grid.height, destination_grid.history_size, destination_grid.width)
        };
        if destination_height > 0 && source.cursor_y >= destination_height {
            destination.cursor_x = 0;
            destination.cursor_y = destination_height - 1;
        } else {
            destination.cursor_x = source.cursor_x;
            destination.cursor_y = source.cursor_y;
        }
        if !cx.is_null() && !cy.is_null() {
            *cx = destination.cursor_x;
            *cy = destination_history_size + destination.cursor_y;
            reflow = i32::from(hint_grid.width != destination_width);
        } else {
            reflow = 0;
        }
    }
    let wrapped = if reflow != 0 {
        let destination = &mut *dst;
        Some(
            destination
                .grid()
                .wrap_position(*cx, *cy),
        )
    } else {
        None
    };
    (&mut *dst).resize_cursor(hint_grid.width, hint_grid.height, true, false, false);
    if let Some((wrapped_x, wrapped_y)) = wrapped {
        let destination = &mut *dst;
        (*cx, *cy) = destination
            .grid()
            .unwrap_position(wrapped_x, wrapped_y);
    }
    return dst;
}
unsafe fn window_copy_sync_backing_ctx(context: &mut ModeCtx<'_>) -> bool {
    let source_pane = context.source_pane();
    let pane = context.pane();
    let state = context.state::<CopyModeState>();
    let mut data = state.borrow_mut();
    if data.viewmode != 0 || source_pane != pane {
        return false;
    }
    let backing = data.backing;
    let destination = &mut *backing;
    data.sync_backing(&(*source_pane).base, destination)
}
unsafe fn window_copy_common_init(context: &ModeCtx<'_>) -> Rc<RefCell<CopyModeState>> {
    let pane_pointer = context.pane();
    let (core, _) = context.deadline_owner();
    let drag_deadline_order = match core.allocate_deadline_order() {
        Ok(order) => order,
        Err(_) => crate::fatalx!("out of memory"),
    };
    let refresh_deadline_order = match core.allocate_deadline_order() {
        Ok(order) => order,
        Err(_) => crate::fatalx!("out of memory"),
    };
    let mut state = CopyModeState::default();
    state.drag_deadline_order = Some(drag_deadline_order);
    state.refresh_deadline_order = Some(refresh_deadline_order);
    state.cursordrag = CopyCursorDrag::CURSORDRAG_NONE;
    state.lineflag = CopyLineSelection::LINE_SEL_NONE;
    state.selflag = CopySelectionUnit::SEL_CHAR;
    if let Some(search) = (*pane_pointer)
        .searchstr
        .as_ref()
    {
        state.searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHUP.0 as i32;
        state.searchregex = (*pane_pointer).searchregex;
        let search = build_c_string_or_fatal(|value| value.bytes(search));
        state.searchstr = xstrdup(search.as_ptr());
    } else {
        state.searchtype = CopySearchOrJump::WINDOW_COPY_OFF.0 as i32;
        state.searchregex = 0;
        state.searchstr = ptr::null_mut();
    }
    state.searcho = -1;
    state.searchy = state.searcho;
    state.searchx = state.searchy;
    state.searchall = 1;
    state.jumptype = CopySearchOrJump::WINDOW_COPY_OFF.0 as i32;
    state.jumpchar = ptr::null_mut();
    state.line_numbers = 1;
    let state = context.install_state(state, true);
    {
        let mut data = state.borrow_mut();
        let base_grid = (*pane_pointer)
            .base
            .grid();
        data.screen
            .init(base_grid.width, base_grid.height, 0);
        data.screen
            .set_default_cursor(
                core.state()
                    .options(OptionOwner::GlobalWindow),
            );
        let pane = &*pane_pointer;
        let window = &*pane.window();
        data.modekeys = option_number(core.state(), window.option_owner(), b"mode-keys") as i32;
    }
    state
}
unsafe fn window_copy_init(context: &mut ModeCtx<'_>, arguments: ModeInitArgs<'_>) -> bool {
    let source_pane = context.source_pane();
    let base = &mut (*source_pane).base;
    let mut cx: u32 = 0;
    let mut cy: u32 = 0;
    let state = window_copy_common_init(context);
    let arguments = arguments
        .arguments
        .expect("copy mode requires command arguments");
    let (cursor_x, cursor_y, screen_height) = {
        let mut data = state.borrow_mut();
        data.backing = window_copy_clone_screen(
            base,
            &raw mut data.screen,
            &raw mut cx,
            &raw mut cy,
            i32::from(context.source_pane() != context.pane()),
        );
        data.sync_snapshot(base.grid());
        data.cx = cx;
        let backing = &*data.backing;
        let backing_history_size = backing
            .grid()
            .history_size;
        if cy < backing_history_size {
            data.cy = 0;
            data.oy = backing_history_size - cy;
        } else {
            data.cy = cy - backing_history_size;
            data.oy = 0;
        }
        data.scroll_exit = arguments.flag_count(b'e') as i32;
        data.hide_position = arguments.flag_count(b'H') as i32;
        if let Some(links) = &base.hyperlinks {
            data.screen
                .hyperlinks = Some(links.clone());
        }
        let pane = &*source_pane;
        let window = &*pane.window();
        let cursor_x = data.cursor_offset(
            backing.grid(),
            pane.model()
                .state(),
            window.option_owner(),
            data.cx,
            data.screen
                .grid()
                .width,
        );
        data.screen
            .cursor_x = cursor_x;
        data.screen
            .cursor_y = data.cy;
        data.mx = data.cx;
        data.my = backing_history_size + data.cy - data.oy;
        data.showmark = 0;
        (
            cursor_x,
            data.cy,
            data.screen
                .grid()
                .height,
        )
    };

    let mut writer_state = {
        let mut data = state.borrow_mut();
        ScreenWriter::start(&mut data.screen).into_state()
    };
    for row in 0..screen_height {
        writer_state = window_copy_write_mode_line_ctx(context, writer_state, row);
    }
    let mut data = state.borrow_mut();
    let mut writer = ScreenWriter::resume(&mut data.screen, writer_state);
    screen_write_cursormove(&mut writer, Some(cursor_x), Some(cursor_y), false);
    writer.finish();
    data.recentre_state = CopyRecentreState::RECENTRE_MIDDLE;
    data.recentre_line = 0;
    true
}
unsafe fn window_copy_view_init(context: &mut ModeCtx<'_>, _arguments: ModeInitArgs<'_>) -> bool {
    let pane_pointer = context.pane();
    let base_grid = (*pane_pointer)
        .base
        .grid();
    let width = base_grid.width;
    let height = base_grid.height;
    let state = window_copy_common_init(context);
    let mut data = state.borrow_mut();
    data.viewmode = 1;
    data.line_numbers = 0;
    data.backing = Box::into_raw(Box::new(Screen::default()));
    (&mut *data.backing).init(width, height, UINT_MAX);
    data.ictx = Some(input_init((*pane_pointer).model(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut()));
    data.mx = data.cx;
    let backing = &*data.backing;
    data.my = backing
        .grid()
        .history_size
        + data.cy
        - data.oy;
    data.showmark = 0;
    true
}
unsafe fn window_copy_mode_teardown(context: &mut ModeCtx<'_>, _args: ()) {
    let (core, owner) = context.deadline_owner();
    core.remove_deadline_owner(owner);
    let state = context.state::<CopyModeState>();
    let mut state = state.borrow_mut();
    let searchmark = state.searchmark;
    let searchstr = state.searchstr;
    let jumpchar = state.jumpchar;
    free(searchmark.cast());
    free(searchstr.cast());
    free(jumpchar.cast());
    let parser = state
        .ictx
        .take();
    drop(parser);
    (&mut *state.backing).free();
    drop(Box::from_raw(state.backing));
    state
        .screen
        .free();
}

fn window_copy_init_ctx_cb(
    target: crate::terminal::screen_write::WriterTarget,
    _ttyctx: *mut TtyCommandContext,
) {
    let crate::terminal::screen_write::WriterTarget::Mode(_pane, _instance) = target else {
        unreachable!("mode writer has a non-mode target");
    };
}

/// Appends one line to a view-mode pane's backing screen and redraws what
/// changed.
///
/// `parse` picks how the line is read: as terminal output, where escape
/// sequences act, or as literal text written through the default cell. Either
/// way the whole line is assembled first and ends at its first NUL, which is
/// where both C paths stopped as well.
///
/// # Safety
/// `build` may append through [`ByteWriter`], whose pointer
/// requirements the caller has to meet.
pub(crate) unsafe fn window_copy_add(
    pane: *mut Pane,
    parse: ::core::ffi::c_int,
    build: impl FnOnce(&mut ByteWriter),
) {
    window_copy_with_current_mode(pane, |context| window_copy_add_ctx(context, parse, build))
        .expect("view mode pane has no current mode");
}

unsafe fn window_copy_add_ctx(context: &mut ModeCtx<'_>, parse: i32, build: impl FnOnce(&mut ByteWriter)) {
    let mut gc: Cell = Cell::default();
    let message =
        try_build_bytes(build).unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"));
    let message = c_string_bytes(&message);

    let state = context.state::<CopyModeState>();
    let (backing, old_history_size, old_cursor_y, parser) = {
        let mut data = state.borrow_mut();
        let backing = data.backing;
        let old_history_size = (*backing)
            .grid()
            .history_size;
        let old_cursor_y = (*backing).cursor_y;
        let mut writer = ScreenWriter::start(&mut *backing);
        if data.backing_written != 0 {
            screen_write_carriagereturn(&mut writer);
            screen_write_linefeed(&mut writer, 0, Colour::Default);
        } else {
            data.backing_written = 1;
        }
        writer.finish();
        let parser = if parse != 0 {
            Some(
                data.ictx
                    .take()
                    .expect("view mode has no input parser"),
            )
        } else {
            None
        };
        (backing, old_history_size, old_cursor_y, parser)
    };

    if parse != 0 {
        let id = context.id();
        let mut parser = parser.expect("parsed view mode line has no parser");
        input_parse_screen(
            parser.as_mut(),
            backing,
            Some(window_copy_init_ctx_cb),
            crate::terminal::screen_write::WriterTarget::Mode(id.pane, id.instance),
            message.as_ptr(),
            message.len(),
        );
        state
            .borrow_mut()
            .ictx = Some(parser);
    } else {
        memcpy(
            &raw mut gc as *mut ::core::ffi::c_void,
            &raw const grid_default_cell as *const ::core::ffi::c_void,
            size_of::<Cell>(),
        );
        let mut writer = ScreenWriter::start(&mut *backing);
        screen_write_nputs_bytes(&mut writer, 0, &raw mut gc, message);
        writer.finish();
    }

    // View-mode output can trim history past the old size while the view is open.
    let (history_size, cursor_y) = {
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        let history_size = backing
            .grid()
            .history_size;
        data.oy = data
            .oy
            .wrapping_add(history_size.wrapping_sub(old_history_size));
        (history_size, backing.cursor_y)
    };
    if history_size != 0 {
        window_copy_redraw_lines_ctx(context, 0, 1);
    }
    // Parsed view-mode output can move the cursor above old_cy with an escape sequence.
    window_copy_redraw_lines_ctx(context, old_cursor_y, (cursor_y + 1).wrapping_sub(old_cursor_y));
}
pub unsafe fn window_copy_scroll(
    mut wp: *mut Pane,
    mut sl_mpos: ::core::ffi::c_int,
    mut my: u_int,
    mut tty_oy: u_int,
    mut scroll_exit: ::core::ffi::c_int,
) {
    let pane = &*wp;
    let Some(mode_id) = pane.current_mode_id() else {
        return;
    };
    let window_pointer = pane.window();
    window_set_active_pane(window_pointer, wp, 0 as ::core::ffi::c_int);
    window_copy_scroll1(mode_id, wp, sl_mpos, my, tty_oy, scroll_exit);
}
unsafe fn window_copy_scroll1(
    mode_id: ModeId,
    pane: *mut Pane,
    sl_mpos: i32,
    my: u32,
    tty_oy: u32,
    scroll_exit: i32,
) {
    window_copy_dispatch(&*pane, mode_id, |context| {
        window_copy_scroll_ctx(context, pane, sl_mpos, my, tty_oy, scroll_exit)
    });
}

unsafe fn window_copy_scroll_ctx(
    context: &mut ModeCtx<'_>,
    pane: *mut Pane,
    slider_mouse_position: i32,
    mouse_y: u32,
    tty_y_offset: u32,
    scroll_exit: i32,
) {
    let slider_height = (*pane).sb_slider_h;
    let scrollbar_height = (*pane).sy;
    let scrollbar_top = (*pane).yoff as u32;
    // Terminal mouse rows can exceed the client height; adding the tty view offset can wrap.
    let mouse_y = mouse_y.wrapping_add(tty_y_offset);
    let new_slider_y = if mouse_y <= scrollbar_top + slider_mouse_position as u32 {
        0
    } else if mouse_y - slider_mouse_position as u32 > scrollbar_top + scrollbar_height - slider_height {
        (scrollbar_height - slider_height) as i32
    } else {
        (mouse_y - scrollbar_top - slider_mouse_position as u32) as i32
    };
    let mut offset = 0;
    let mut size = 0;
    if (*pane)
        .current_mode_id()
        .is_none()
        || window_copy_get_current_offset(pane, &raw mut offset, &raw mut size) == 0
    {
        return;
    }
    let new_offset = (new_slider_y as f32 * ((size + scrollbar_height) as f32 / scrollbar_height as f32)) as u32;
    // Dragging the slider below its current position gives a negative signed scroll delta.
    let delta = offset.wrapping_sub(new_offset) as i32;
    let state = context.state::<CopyModeState>();
    let end_of_line = {
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        let grid = backing.grid();
        let absolute_y = grid.history_size + data.cy - data.oy;
        let line_length = grid.line_length(absolute_y);
        if data.cx != line_length {
            data.lastcx = data.cx;
            data.lastsx = line_length;
        }
        data.cx = data.lastcx;
        if delta >= 0 {
            let count = delta as u32;
            if count > grid.history_size - data.oy {
                data.oy = grid.history_size;
                if data.cy < count {
                    data.cy = 0;
                } else {
                    data.cy -= count;
                }
            } else {
                data.oy += count;
            }
        } else {
            let count = -delta as u32;
            if data.oy < count {
                data.oy = 0;
                // A trimmed copy-mode backing grid can have no visible rows.
                if count
                    >= grid
                        .height
                        .wrapping_sub(data.cy)
                {
                    data.cy = grid
                        .height
                        .wrapping_sub(1);
                } else {
                    data.cy += count;
                }
            } else {
                data.oy -= count;
            }
        }
        data.cursordrag = CopyCursorDrag::CURSORDRAG_NONE;
        if data
            .screen
            .sel
            .is_none()
            || data.rectflag == 0
        {
            let absolute_y = data.visible_row(grid, data.cy);
            let line_length = grid.line_length(absolute_y);
            data.cx >= data.lastsx && data.cx != line_length || data.cx > line_length
        } else {
            false
        }
    };
    if end_of_line {
        window_copy_cursor_end_of_line(context);
    }
    let (exit_mode, search_regex) = {
        let data = state.borrow();
        (
            scroll_exit != 0
                && data.oy == 0
                && data
                    .screen
                    .sel
                    .is_none(),
            (!data
                .searchmark
                .is_null()
                && data.timeout == 0)
                .then_some(data.searchregex),
        )
    };
    if exit_mode {
        window_pane_reset_mode(pane);
        return;
    }
    if let Some(search_regex) = search_regex {
        window_copy_search_marks_ctx(context, ptr::null_mut(), search_regex, 1);
    }
    window_copy_update_selection_view_ctx(context, 1, 0);
    window_pane_scrollbar_show(pane, 1);
    window_copy_redraw_screen_ctx(context);
}
pub unsafe fn window_copy_pageup(mut wp: *mut Pane, mut half_page: ::core::ffi::c_int) {
    window_copy_with_current_mode(wp, |context| window_copy_pageup_ctx(context, half_page))
        .expect("copy mode pane has no current mode");
}

unsafe fn window_copy_pageup_ctx(context: &mut ModeCtx<'_>, half_page: i32) {
    let state = context.state::<CopyModeState>();
    let (end_of_line, search_regex) = {
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        let grid = backing.grid();
        let current_row = data.visible_row(grid, data.cy);
        let line_length = grid.line_length(current_row);
        if data.cx != line_length {
            data.lastcx = data.cx;
            data.lastsx = line_length;
        }
        data.cx = data.lastcx;
        let screen_height = data
            .screen
            .grid()
            .height;
        let count = if screen_height <= 2 {
            1
        } else if half_page != 0 {
            screen_height / 2
        } else {
            screen_height - 2
        };
        if count > grid.history_size - data.oy {
            data.oy = grid.history_size;
            if data.cy < count {
                data.cy = 0;
            } else {
                data.cy -= count;
            }
        } else {
            data.oy += count;
        }
        let end_of_line = if data
            .screen
            .sel
            .is_none()
            || data.rectflag == 0
        {
            let absolute_y = grid.history_size + data.cy - data.oy;
            let line_length = grid.line_length(absolute_y);
            data.cx >= data.lastsx && data.cx != line_length || data.cx > line_length
        } else {
            false
        };
        let search_regex = (!data
            .searchmark
            .is_null()
            && data.timeout == 0)
            .then_some(data.searchregex);
        (end_of_line, search_regex)
    };
    let pane = context.pane();
    if end_of_line {
        window_copy_cursor_end_of_line(context);
    }
    if let Some(search_regex) = search_regex {
        window_copy_search_marks_ctx(context, ptr::null_mut(), search_regex, 1);
    }
    window_copy_update_selection_ctx(context, 1, 0);
    window_pane_scrollbar_show(pane, 1);
    window_copy_redraw_screen_ctx(context);
}
pub unsafe fn window_copy_pagedown(
    mut wp: *mut Pane,
    mut half_page: ::core::ffi::c_int,
    mut scroll_exit: ::core::ffi::c_int,
) {
    let exit_mode =
        window_copy_with_current_mode(wp, |context| window_copy_pagedown_ctx(context, half_page, scroll_exit))
            .expect("copy mode pane has no current mode");
    if exit_mode != 0 {
        window_pane_reset_mode(wp);
        return;
    }
}

unsafe fn window_copy_pagedown_ctx(context: &mut ModeCtx<'_>, half_page: i32, scroll_exit: i32) -> i32 {
    let state = context.state::<CopyModeState>();
    let (end_of_line, exit_mode, search_regex) = {
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        let grid = backing.grid();
        let current_row = grid.history_size + data.cy - data.oy;
        let line_length = grid.line_length(current_row);
        if data.cx != line_length {
            data.lastcx = data.cx;
            data.lastsx = line_length;
        }
        data.cx = data.lastcx;
        let screen_height = data
            .screen
            .grid()
            .height;
        let count = if screen_height <= 2 {
            1
        } else if half_page != 0 {
            screen_height / 2
        } else {
            screen_height - 2
        };
        if data.oy < count {
            data.oy = 0;
            if data.cy + count >= grid.height {
                // Copy-mode -s can trim every blank visible line from the backing grid.
                data.cy = grid
                    .height
                    .wrapping_sub(1);
            } else {
                data.cy += count;
            }
        } else {
            data.oy -= count;
        }
        let end_of_line = if data
            .screen
            .sel
            .is_none()
            || data.rectflag == 0
        {
            let absolute_y = grid.history_size + data.cy - data.oy;
            let line_length = grid.line_length(absolute_y);
            data.cx >= data.lastsx && data.cx != line_length || data.cx > line_length
        } else {
            false
        };
        (
            end_of_line,
            scroll_exit != 0
                && data.oy == 0
                && data
                    .screen
                    .sel
                    .is_none(),
            (!data
                .searchmark
                .is_null()
                && data.timeout == 0)
                .then_some(data.searchregex),
        )
    };
    let pane = context.pane();
    if end_of_line {
        window_copy_cursor_end_of_line(context);
    }
    if exit_mode {
        return 1;
    }
    if let Some(search_regex) = search_regex {
        window_copy_search_marks_ctx(context, ptr::null_mut(), search_regex, 1);
    }
    window_copy_update_selection_ctx(context, 1, 0);
    window_pane_scrollbar_show(pane, 1);
    window_copy_redraw_screen_ctx(context);
    0
}
unsafe fn window_copy_previous_paragraph(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let backing = &*data.backing;
    let grid = backing.grid();
    let mut row = grid.history_size + data.cy - data.oy;
    while row > 0 && grid.line_length(row) == 0 {
        row -= 1;
    }
    while row > 0 && grid.line_length(row) > 0 {
        row -= 1;
    }
    drop(data);
    window_copy_scroll_to_ctx(context, 0, row, 0);
}
unsafe fn window_copy_next_paragraph(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let backing = &*data.backing;
    let grid = backing.grid();
    let mut row = grid.history_size + data.cy - data.oy;
    let last_row = grid.history_size
        + data
            .screen
            .grid()
            .height
        - 1;
    while row < last_row && grid.line_length(row) == 0 {
        row += 1;
    }
    while row < last_row && grid.line_length(row) > 0 {
        row += 1;
    }
    let column = grid.line_length(row);
    drop(data);
    window_copy_scroll_to_ctx(context, column, row, 0);
}
/// The word at coordinates the pane's own view names: copy mode reads the
/// scrolled-back text, so the offset it is scrolled by is taken off here.
pub unsafe fn window_copy_get_word(wp: *mut Pane, x: u_int, y: u_int) -> Option<CString> {
    window_copy_with_current_mode(wp, |context| {
        let state = context.state::<CopyModeState>();
        let data = state.borrow();
        let backing = &*data.backing;
        data.word_at(
            (*wp)
                .model()
                .state(),
            backing.grid(),
            x,
            y,
        )
    })
    .expect("copy mode pane has no current mode")
}
/// The line at a coordinate the pane's own view names; see
/// [`window_copy_get_word`] for the offset.
pub unsafe fn window_copy_get_line(wp: *mut Pane, y: u_int) -> Option<CString> {
    window_copy_with_current_mode(wp, |context| {
        let state = context.state::<CopyModeState>();
        let data = state.borrow();
        let backing = &*data.backing;
        data.line_at(backing.grid(), y)
    })
    .expect("copy mode pane has no current mode")
}
/// The hyperlink at coordinates the pane's own view names. This one reads the
/// mode's own screen, which is not scrolled back, so no offset applies.
pub unsafe fn window_copy_get_hyperlink(wp: *mut Pane, x: u_int, y: u_int) -> Option<CString> {
    window_copy_with_current_mode(wp, |context| {
        let state = context.state::<CopyModeState>();
        let data = state.borrow();
        let pane_screen = &*(*wp).screen();
        data.hyperlink_at(
            data.screen
                .grid(),
            pane_screen,
            x,
            y,
        )
    })
    .expect("copy mode pane has no current mode")
}
fn window_copy_cursor_hyperlink_cb(tree: &mut FormatTree) -> Option<BString> {
    unsafe {
        let pane = tree.pane();
        window_copy_with_current_mode(pane, |context| {
            let state = context.state::<CopyModeState>();
            let data = state.borrow();
            data.hyperlink_at(
                data.screen
                    .grid(),
                &data.screen,
                data.cx,
                data.cy,
            )
            .map(CString::into_bytes)
            .map(BString::from)
        })
        .expect("copy mode format callback has no current mode")
    }
}
fn window_copy_cursor_word_cb(tree: &mut FormatTree) -> Option<BString> {
    unsafe {
        let pane = tree.pane();
        window_copy_with_current_mode(pane, |context| {
            let state = context.state::<CopyModeState>();
            let data = state.borrow();
            let backing = &*data.backing;
            data.word_at(
                (*pane)
                    .model()
                    .state(),
                backing.grid(),
                data.cx,
                data.cy,
            )
            .map(CString::into_bytes)
            .map(BString::from)
        })
        .expect("copy mode format callback has no current mode")
    }
}
fn window_copy_cursor_line_cb(tree: &mut FormatTree) -> Option<BString> {
    unsafe {
        let pane = tree.pane();
        window_copy_with_current_mode(pane, |context| {
            let state = context.state::<CopyModeState>();
            let data = state.borrow();
            let backing = &*data.backing;
            data.line_at(backing.grid(), data.cy)
                .map(CString::into_bytes)
                .map(BString::from)
        })
        .expect("copy mode format callback has no current mode")
    }
}
fn window_copy_search_match_cb(tree: &mut FormatTree) -> Option<BString> {
    unsafe {
        let pane = tree.pane();
        window_copy_with_current_mode(pane, |context| {
            let state = context.state::<CopyModeState>();
            let data = state.borrow();
            let backing = &*data.backing;
            data.search_match_at_cursor(backing.grid())
        })
        .expect("copy mode format callback has no current mode")
    }
}
unsafe fn window_copy_mode_formats(context: &mut ModeCtx<'_>, tree: &mut FormatTree) {
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let pane = &*context.pane();
    let window = &*pane.window();
    let core = pane.model();
    let owner = window.option_owner();
    let backing = &*(*data).backing;
    let backing_grid = backing.grid();
    let mut hsize: u_int = backing_grid.history_size;
    let mut position: u_int = 0;
    let mut limit: u_int = 0;
    let t = backing
        .grid()
        .line(hsize - (*data).oy)
        .time_seconds();
    tree.add(b"top_line_time", |message| write!(message, "{}", t as ::core::ffi::c_ulonglong));
    tree.add(b"scroll_position", |message| write!(message, "{}", (*data).oy as ::core::ffi::c_int));
    if data.line_numbers_are_absolute(core.state(), owner) {
        position = hsize - (*data).oy + 1;
        limit = hsize + backing_grid.height;
    } else {
        position = (*data).oy;
        limit = hsize;
    }
    tree.add(b"copy_position", |message| write!(message, "{position}"));
    tree.add(b"copy_position_limit", |message| write!(message, "{limit}"));
    tree.add(b"copy_line_numbers", |message| {
        write!(message, "{}", i32::from(data.line_numbers_active(core.state(), owner)))
    });
    tree.add(b"refresh_active", |message| write!(message, "{}", (*data).refresh_active));
    tree.add(b"rectangle_toggle", |message| write!(message, "{}", (*data).rectflag));
    tree.add(b"copy_cursor_x", |message| write!(message, "{}", (*data).cx as ::core::ffi::c_int));
    tree.add(b"copy_cursor_y", |message| write!(message, "{}", (*data).cy as ::core::ffi::c_int));
    if (*data)
        .screen
        .sel
        .is_some()
    {
        tree.add(b"selection_start_x", |message| write!(message, "{}", (*data).selx as ::core::ffi::c_int));
        tree.add(b"selection_start_y", |message| write!(message, "{}", (*data).sely as ::core::ffi::c_int));
        tree.add(b"selection_end_x", |message| write!(message, "{}", (*data).endselx as ::core::ffi::c_int));
        tree.add(b"selection_end_y", |message| write!(message, "{}", (*data).endsely as ::core::ffi::c_int));
        if (*data)
            .cursordrag
            .0
            != CopyCursorDrag::CURSORDRAG_NONE.0
        {
            tree.add(b"selection_active", |message| message.bytes(b"1"));
        } else {
            tree.add(b"selection_active", |message| message.bytes(b"0"));
        }
        if (*data).endselx != (*data).selx || (*data).endsely != (*data).sely {
            tree.add(b"selection_present", |message| message.bytes(b"1"));
        } else {
            tree.add(b"selection_present", |message| message.bytes(b"0"));
        }
    } else {
        tree.add(b"selection_active", |message| message.bytes(b"0"));
        tree.add(b"selection_present", |message| message.bytes(b"0"));
    }
    match (*data).selflag {
        CopySelectionUnit::SEL_CHAR => {
            tree.add(b"selection_mode", |message| message.bytes(b"char"));
        }
        CopySelectionUnit::SEL_WORD => {
            tree.add(b"selection_mode", |message| message.bytes(b"word"));
        }
        CopySelectionUnit::SEL_LINE => {
            tree.add(b"selection_mode", |message| message.bytes(b"line"));
        }
        _ => {}
    }
    tree.add(b"search_present", |message| {
        write!(
            message,
            "{}",
            !(*data)
                .searchmark
                .is_null() as ::core::ffi::c_int
        )
    });
    tree.add(b"search_timed_out", |message| write!(message, "{}", (*data).timeout));
    if (*data).searchcount != -1 as ::core::ffi::c_int {
        tree.add(b"search_count", |message| write!(message, "{}", (*data).searchcount));
        tree.add(b"search_count_partial", |message| write!(message, "{}", (*data).searchmore));
    }
    tree.add_callback(b"search_match", window_copy_search_match_cb);
    tree.add_callback(b"copy_cursor_word", window_copy_cursor_word_cb);
    tree.add_callback(b"copy_cursor_line", window_copy_cursor_line_cb);
    tree.add_callback(b"copy_cursor_hyperlink", window_copy_cursor_hyperlink_cb);
}
fn window_copy_mode_screen(context: &mut ModeCtx<'_>, _args: ()) -> *mut Screen {
    let state = context.state::<CopyModeState>();
    let backing = state
        .borrow()
        .backing;
    backing
}
unsafe fn window_copy_size_changed_ctx(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    let search = !state
        .borrow()
        .searchmark
        .is_null();
    window_copy_clear_selection_ctx(context);
    window_copy_clear_marks_ctx(context);
    let height = state
        .borrow()
        .screen
        .grid()
        .height;
    let mut writer_state = {
        let mut data = state.borrow_mut();
        ScreenWriter::start(&mut data.screen).into_state()
    };
    for row in 0..height {
        writer_state = window_copy_write_mode_line_ctx(context, writer_state, row);
    }
    {
        let mut data = state.borrow_mut();
        let mut writer = ScreenWriter::resume(&mut data.screen, writer_state);
        writer.finish();
    }
    let search_regex = {
        let data = state.borrow();
        (search && data.timeout == 0).then_some(data.searchregex)
    };
    if let Some(search_regex) = search_regex {
        window_copy_search_marks_ctx(context, ptr::null_mut(), search_regex, 0);
        if !window_copy_mode_is_current(context) {
            return;
        }
    }
    let mut data = state.borrow_mut();
    data.searchx = data.cx as i32;
    data.searchy = data.cy as i32;
    data.searcho = data.oy as i32;
}
unsafe fn window_copy_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    let state = context.state::<CopyModeState>();
    {
        let mut data = state.borrow_mut();
        data.screen
            .resize(sx, sy, false);
        let mut cursor_x = data.cx;
        let backing = &mut *data.backing;
        let grid = backing.grid();
        let absolute_row = grid.history_size + data.cy;
        if data.oy > absolute_row {
            data.oy = absolute_row;
        }
        let mut cursor_y = absolute_row - data.oy;
        let reflow = grid.width != sx;
        let wrapped = reflow.then(|| {
            backing
                .grid()
                .wrap_position(cursor_x, cursor_y)
        });
        backing.resize_cursor(sx, sy, true, false, false);
        if let Some((wrapped_x, wrapped_y)) = wrapped {
            (cursor_x, cursor_y) = backing
                .grid()
                .unwrap_position(wrapped_x, wrapped_y);
        }
        let history_size = backing
            .grid()
            .history_size;
        data.cx = cursor_x;
        if cursor_y < history_size {
            data.cy = 0;
            data.oy = history_size - cursor_y;
        } else {
            data.cy = cursor_y - history_size;
            data.oy = 0;
        }
    }
    window_copy_size_changed_ctx(context);
    window_copy_redraw_screen_ctx(context);
}
unsafe fn window_copy_mode_key_table(context: &mut ModeCtx<'_>, _args: ()) -> &'static CStr {
    let pane = &*context.pane();
    let window = &*pane.window();

    let core = pane.model();
    let vi_mode: i64 = MODEKEY_VI.into();
    if option_number(core.state(), window.option_owner(), b"mode-keys") == vi_mode {
        return c"copy-mode-vi";
    }
    c"copy-mode"
}
unsafe fn window_copy_expand_search_string(cs: &mut CopyCommandContext) -> ::core::ffi::c_int {
    // SAFETY: the parsed arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    let Some(search) = arguments.string(0) else {
        return 0 as ::core::ffi::c_int;
    };
    if search.is_empty() {
        return 0 as ::core::ffi::c_int;
    }
    // SAFETY: the original argument set remains owned by the command state during this handler.
    let original_arguments = &*cs.args;
    if original_arguments.flag_count(b'F') != 0 {
        let pane = &*cs.pane;
        let expanded = format_single(
            pane.model(),
            None,
            search,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            cs.pane,
        );
        if expanded.is_empty() {
            return 0 as ::core::ffi::c_int;
        }
        let mut state = cs
            .state
            .borrow_mut();
        free(
            state
                .searchstr
                .cast(),
        );
        state.searchstr = xstrdup(build_c_string_or_fatal(|value| value.bytes(&expanded)).as_ptr());
    } else {
        let mut state = cs
            .state
            .borrow_mut();
        free(
            state
                .searchstr
                .cast(),
        );
        state.searchstr = xstrdup(build_c_string_or_fatal(|value| value.bytes(search)).as_ptr());
    }
    return 1 as ::core::ffi::c_int;
}
unsafe fn window_copy_cmd_append_selection(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut s: *mut Session = cs.s;
    if !s.is_null() {
        window_copy_append_selection(context);
    }
    window_copy_clear_selection_ctx(context);
    return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_append_selection_and_cancel(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut s: *mut Session = cs.s;
    if !s.is_null() {
        window_copy_append_selection(context);
    }
    window_copy_clear_selection_ctx(context);
    return CopyCommandAction::WINDOW_COPY_CMD_CANCEL;
}
unsafe fn window_copy_cmd_back_to_indentation(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cursor_back_to_indentation(context);
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_begin_selection(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut c: *mut Client = cs.c;
    let mut m: *mut MouseEvent = cs.m;
    if !m.is_null() {
        window_copy_start_drag(c, m);
        return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
    }
    {
        let mut state = cs
            .state
            .borrow_mut();
        state.lineflag = CopyLineSelection::LINE_SEL_NONE;
        state.selflag = CopySelectionUnit::SEL_CHAR;
    }
    window_copy_start_selection_ctx(context);
    return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
}
fn window_copy_cmd_stop_selection(_context: &mut ModeCtx<'_>, cs: &mut CopyCommandContext) -> CopyCommandAction {
    let mut state = cs
        .state
        .borrow_mut();
    state.cursordrag = CopyCursorDrag::CURSORDRAG_NONE;
    state.lineflag = CopyLineSelection::LINE_SEL_NONE;
    state.selflag = CopySelectionUnit::SEL_CHAR;
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_bottom_line(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    {
        let mut state = cs
            .state
            .borrow_mut();
        state.cx = 0;
        state.cy = state
            .screen
            .grid()
            .height
            - 1;
    }
    window_copy_update_selection_ctx(context, 1, 0);
    return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
}
fn window_copy_cmd_cancel(_context: &mut ModeCtx<'_>, _cs: &mut CopyCommandContext) -> CopyCommandAction {
    CopyCommandAction::WINDOW_COPY_CMD_CANCEL
}
unsafe fn window_copy_cmd_clear_selection(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_clear_selection_ctx(context);
    return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_expand_argument(state: &CopyCommandContext, format: &BStr) -> BString {
    // SAFETY: the command state and its pane remain alive throughout synchronous expansion.
    let pane = state.pane;
    let pane_ref = &*pane;
    format_single(pane_ref.model(), None, format, state.c, state.s, state.wl, pane)
}
unsafe fn window_copy_do_copy_end_of_line(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
    mut pipe: ::core::ffi::c_int,
    mut cancel: ::core::ffi::c_int,
) -> CopyCommandAction {
    let mut s: *mut Session = cs.s;
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    let count = arguments.count();
    let mut np: u_int = context.prefix();
    let mut prefix: Option<BString> = None;
    let mut command: Option<BString> = None;
    let arg0 = arguments.string(0);
    let arg1 = arguments.string(1);
    let set_paste = (arguments.flag_count(b'P') == 0) as i32;
    let set_clip = (arguments.flag_count(b'C') == 0) as i32;
    if pipe != 0 {
        if count == 2 {
            prefix = Some(window_copy_expand_argument(cs, arg1.expect("two copy arguments include a prefix")));
        }
        if !s.is_null() && count > 0 && arg0.is_some_and(|value| !value.is_empty()) {
            command = Some(window_copy_expand_argument(
                cs,
                arg0.expect("positive copy argument count includes a command"),
            ));
        }
    } else if count == 1 {
        prefix = Some(window_copy_expand_argument(cs, arg0.expect("one copy argument includes a prefix")));
    }
    let mode_id = cs.mode_id;
    let saved_cursor = {
        let state = cs
            .state
            .borrow();
        (state.cx, state.cy, state.oy)
    };
    window_copy_start_selection_ctx(context);
    while np > 1 as u_int {
        window_copy_cursor_vertical(context, false, false);
        np -= 1;
    }
    window_copy_cursor_end_of_line(context);
    if !s.is_null() {
        if pipe != 0 {
            window_copy_copy_pipe(
                context,
                s,
                prefix
                    .as_ref()
                    .map(|value| value.as_bstr()),
                command
                    .as_ref()
                    .map(|value| value.as_bstr()),
                set_paste,
                set_clip,
            );
        } else {
            window_copy_copy_selection(
                context,
                prefix
                    .as_ref()
                    .map(|value| value.as_bstr()),
                set_paste,
                set_clip,
            );
        }
        if cancel != 0 {
            return CopyCommandAction::WINDOW_COPY_CMD_CANCEL;
        }
    }
    if (*cs.pane).current_mode_id() != Some(mode_id) {
        return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
    }
    window_copy_clear_selection_ctx(context);
    if (*cs.pane).current_mode_id() != Some(mode_id) {
        return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
    }
    let mut state = cs
        .state
        .borrow_mut();
    (state.cx, state.cy, state.oy) = saved_cursor;
    return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_copy_end_of_line(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    return window_copy_do_copy_end_of_line(context, cs, 0, 0);
}
unsafe fn window_copy_cmd_copy_end_of_line_and_cancel(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    return window_copy_do_copy_end_of_line(context, cs, 0, 1);
}
unsafe fn window_copy_cmd_copy_pipe_end_of_line(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    return window_copy_do_copy_end_of_line(context, cs, 1, 0);
}
unsafe fn window_copy_cmd_copy_pipe_end_of_line_and_cancel(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    return window_copy_do_copy_end_of_line(context, cs, 1, 1);
}
unsafe fn window_copy_do_copy_line(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
    mut pipe: ::core::ffi::c_int,
    mut cancel: ::core::ffi::c_int,
) -> CopyCommandAction {
    let mut s: *mut Session = cs.s;
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    let count = arguments.count();
    let mut np: u_int = context.prefix();
    let mut prefix: Option<BString> = None;
    let mut command: Option<BString> = None;
    let arg0 = arguments.string(0);
    let arg1 = arguments.string(1);
    let set_paste = (arguments.flag_count(b'P') == 0) as i32;
    let set_clip = (arguments.flag_count(b'C') == 0) as i32;
    if pipe != 0 {
        if count == 2 {
            prefix = Some(window_copy_expand_argument(cs, arg1.expect("two copy arguments include a prefix")));
        }
        if !s.is_null() && count > 0 && arg0.is_some_and(|value| !value.is_empty()) {
            command = Some(window_copy_expand_argument(
                cs,
                arg0.expect("positive copy argument count includes a command"),
            ));
        }
    } else if count == 1 {
        prefix = Some(window_copy_expand_argument(cs, arg0.expect("one copy argument includes a prefix")));
    }
    let mode_id = cs.mode_id;
    let saved_cursor = {
        let mut state = cs
            .state
            .borrow_mut();
        state.selflag = CopySelectionUnit::SEL_CHAR;
        (state.cx, state.cy, state.oy)
    };
    window_copy_cursor_start_of_line(context);
    window_copy_start_selection_ctx(context);
    while np > 1 as u_int {
        window_copy_cursor_vertical(context, false, false);
        np -= 1;
    }
    window_copy_cursor_end_of_line(context);
    if !s.is_null() {
        if pipe != 0 {
            window_copy_copy_pipe(
                context,
                s,
                prefix
                    .as_ref()
                    .map(|value| value.as_bstr()),
                command
                    .as_ref()
                    .map(|value| value.as_bstr()),
                set_paste,
                set_clip,
            );
        } else {
            window_copy_copy_selection(
                context,
                prefix
                    .as_ref()
                    .map(|value| value.as_bstr()),
                set_paste,
                set_clip,
            );
        }
        if cancel != 0 {
            return CopyCommandAction::WINDOW_COPY_CMD_CANCEL;
        }
    }
    if (*cs.pane).current_mode_id() != Some(mode_id) {
        return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
    }
    window_copy_clear_selection_ctx(context);
    if (*cs.pane).current_mode_id() != Some(mode_id) {
        return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
    }
    let mut state = cs
        .state
        .borrow_mut();
    (state.cx, state.cy, state.oy) = saved_cursor;
    return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_copy_line(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    return window_copy_do_copy_line(context, cs, 0, 0);
}
unsafe fn window_copy_cmd_copy_line_and_cancel(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    return window_copy_do_copy_line(context, cs, 0, 1);
}
unsafe fn window_copy_cmd_copy_pipe_line(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    return window_copy_do_copy_line(context, cs, 1, 0);
}
unsafe fn window_copy_cmd_copy_pipe_line_and_cancel(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    return window_copy_do_copy_line(context, cs, 1, 1);
}
unsafe fn window_copy_cmd_copy_selection_no_clear(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut s: *mut Session = cs.s;
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    let mut prefix: Option<BString> = None;
    let set_paste = (arguments.flag_count(b'P') == 0) as i32;
    let set_clip = (arguments.flag_count(b'C') == 0) as i32;
    if let Some(arg0) = arguments.string(0) {
        prefix = Some(window_copy_expand_argument(cs, arg0));
    }
    if !s.is_null() {
        window_copy_copy_selection(
            context,
            prefix
                .as_ref()
                .map(|value| value.as_bstr()),
            set_paste,
            set_clip,
        );
    }
    return CopyCommandAction::WINDOW_COPY_CMD_NOTHING;
}
unsafe fn window_copy_cmd_copy_selection(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_copy_selection_no_clear(context, cs);
    window_copy_clear_selection_ctx(context);
    return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_copy_selection_and_cancel(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_copy_selection_no_clear(context, cs);
    window_copy_clear_selection_ctx(context);
    return CopyCommandAction::WINDOW_COPY_CMD_CANCEL;
}
unsafe fn window_copy_cmd_cursor_down(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    while np != 0 as u_int {
        window_copy_cursor_vertical(context, false, false);
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_cursor_down_and_cancel(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    let cy = cs
        .state
        .borrow()
        .cy;
    while np != 0 as u_int {
        window_copy_cursor_vertical(context, false, false);
        np -= 1;
    }
    let state = cs
        .state
        .borrow();
    if cy == state.cy && state.oy == 0 {
        return CopyCommandAction::WINDOW_COPY_CMD_CANCEL;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_cursor_left(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    while np != 0 as u_int {
        window_copy_cursor_left(context);
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_cursor_right(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    while np != 0 as u_int {
        let rectangle_selection = {
            let state = cs
                .state
                .borrow();
            state
                .screen
                .sel
                .is_some()
                && state.rectflag != 0
        };
        window_copy_cursor_right(context, i32::from(rectangle_selection));
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_scroll_to(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
    to: u32,
) -> CopyCommandAction {
    let mode_id = cs.mode_id;
    let (scroll_up, delta, can_scroll_up, can_scroll_down) = {
        let state = cs
            .state
            .borrow();
        let scroll_up = state.cy as i32 - to as i32;
        let delta = scroll_up.unsigned_abs();
        let backing = &*state.backing;
        let visible_history = backing
            .grid()
            .history_size
            - state.oy;
        (scroll_up, delta, state.oy >= delta, visible_history >= delta)
    };
    if scroll_up > 0 && can_scroll_up {
        window_copy_scroll_lines(context, true, delta);
        if (*cs.pane).current_mode_id() != Some(mode_id) {
            return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
        }
        cs.state
            .borrow_mut()
            .cy -= delta;
    } else if scroll_up < 0 && can_scroll_down {
        window_copy_scroll_lines(context, false, delta);
        if (*cs.pane).current_mode_id() != Some(mode_id) {
            return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
        }
        cs.state
            .borrow_mut()
            .cy += delta;
    }
    window_copy_update_selection_view_ctx(context, 0, 0);
    return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_scroll_bottom(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let bottom = {
        let state = cs
            .state
            .borrow();
        state
            .screen
            .grid()
            .height
            - 1
    };
    return window_copy_cmd_scroll_to(context, cs, bottom);
}
unsafe fn window_copy_cmd_scroll_middle(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let middle = {
        let state = cs
            .state
            .borrow();
        (state
            .screen
            .grid()
            .height
            - 1)
            / 2
    };
    return window_copy_cmd_scroll_to(context, cs, middle);
}
unsafe fn window_copy_cmd_scroll_to_mouse(
    _context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut wp: *mut Pane = cs.pane;
    let mut c: *mut Client = cs.c;
    let mut m: *mut MouseEvent = cs.m;
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    let scroll_exit = arguments.flag_count(b'e') as i32;
    let mut tty_ox: u_int = 0;
    let mut tty_oy: u_int = 0;
    let mut tty_sx: u_int = 0;
    let mut tty_sy: u_int = 0;
    tty_window_offset(&raw mut (*c).tty, &raw mut tty_ox, &raw mut tty_oy, &raw mut tty_sx, &raw mut tty_sy);
    window_copy_scroll(
        wp,
        (*c).tty
            .mouse_slider_mpos,
        (*m).y,
        tty_oy,
        scroll_exit,
    );
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_scroll_top(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    return window_copy_cmd_scroll_to(context, cs, 0);
}
unsafe fn window_copy_cmd_cursor_up(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    while np != 0 as u_int {
        window_copy_cursor_vertical(context, true, false);
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_centre_vertical(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let pane = &*context.pane();
    let cursor_x = cs
        .state
        .borrow()
        .cx;
    window_copy_update_cursor_ctx(context, cursor_x, pane.sy / 2);
    window_copy_update_selection_ctx(context, 1, 0);
    return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_centre_horizontal(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let pane = &*context.pane();
    let cursor_y = cs
        .state
        .borrow()
        .cy;
    window_copy_update_cursor_ctx(context, pane.sx / 2, cursor_y);
    window_copy_update_selection_ctx(context, 1, 0);
    return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_end_of_line(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cursor_end_of_line(context);
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_halfpage_down(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    while np != 0 as u_int {
        let scroll_exit = cs
            .state
            .borrow()
            .scroll_exit;
        if window_copy_pagedown_ctx(context, 1, scroll_exit) != 0 {
            return CopyCommandAction::WINDOW_COPY_CMD_CANCEL;
        }
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_halfpage_down_and_cancel(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    while np != 0 as u_int {
        if window_copy_pagedown_ctx(context, 1, 1) != 0 {
            return CopyCommandAction::WINDOW_COPY_CMD_CANCEL;
        }
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_halfpage_up(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    while np != 0 as u_int {
        window_copy_pageup_ctx(context, 1);
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
fn window_copy_cmd_toggle_position(
    _context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut state = cs
        .state
        .borrow_mut();
    state.hide_position = i32::from(state.hide_position == 0);
    return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_history_bottom(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let swap_end = {
        let data = cs
            .state
            .borrow();
        let backing = &*data.backing;
        data.lineflag == CopyLineSelection::LINE_SEL_RIGHT_LEFT
            && data.visible_row(backing.grid(), data.cy) == data.endsely
    };
    if swap_end {
        window_copy_other_end(context);
    }
    let pane = &*cs.pane;
    let window = &*pane.window();
    let vi_mode_value: i64 = MODEKEY_VI.into();
    let vi_mode = option_number(
        pane.model()
            .state(),
        window.option_owner(),
        b"mode-keys",
    ) == vi_mode_value;
    let (search_regex, old_scroll) = {
        let mut data = cs
            .state
            .borrow_mut();
        let backing = &*data.backing;
        let grid = backing.grid();
        let old_scroll = data.oy;
        data.cy = data
            .screen
            .grid()
            .height
            - 1;
        data.cx = data.cursor_limit(grid, grid.history_size + data.cy, false, vi_mode);
        data.oy = 0;
        let search_regex = (!data
            .searchmark
            .is_null()
            && data.timeout == 0)
            .then_some(data.searchregex);
        (search_regex, old_scroll)
    };
    if let Some(search_regex) = search_regex {
        window_copy_search_marks_ctx(context, ptr::null_mut(), search_regex, 1);
    }
    window_copy_update_selection_ctx(context, 1, 0);
    if cs
        .state
        .borrow()
        .oy
        != old_scroll
    {
        window_pane_scrollbar_show(cs.pane, 1);
    }
    CopyCommandAction::WINDOW_COPY_CMD_REDRAW
}
unsafe fn window_copy_cmd_history_top(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let swap_end = {
        let data = cs
            .state
            .borrow();
        let backing = &*data.backing;
        data.lineflag == CopyLineSelection::LINE_SEL_LEFT_RIGHT
            && data.visible_row(backing.grid(), data.cy) == data.sely
    };
    if swap_end {
        window_copy_other_end(context);
    }
    let (search_regex, old_scroll) = {
        let mut data = cs
            .state
            .borrow_mut();
        let backing = &*data.backing;
        let history_size = backing
            .grid()
            .history_size;
        let old_scroll = data.oy;
        data.cy = 0;
        data.cx = 0;
        data.oy = history_size;
        let search_regex = (!data
            .searchmark
            .is_null()
            && data.timeout == 0)
            .then_some(data.searchregex);
        (search_regex, old_scroll)
    };
    if let Some(search_regex) = search_regex {
        window_copy_search_marks_ctx(context, ptr::null_mut(), search_regex, 1);
    }
    window_copy_update_selection_ctx(context, 1, 0);
    if cs
        .state
        .borrow()
        .oy
        != old_scroll
    {
        window_pane_scrollbar_show(cs.pane, 1);
    }
    CopyCommandAction::WINDOW_COPY_CMD_REDRAW
}
unsafe fn window_copy_cmd_jump_again(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    let jump_type = cs
        .state
        .borrow()
        .jumptype;
    match jump_type {
        3 => {
            while np != 0 as u_int {
                window_copy_cursor_jump(context);
                np -= 1;
            }
        }
        4 => {
            while np != 0 as u_int {
                window_copy_cursor_jump_back(context);
                np -= 1;
            }
        }
        5 => {
            while np != 0 as u_int {
                window_copy_cursor_jump_to(context);
                np -= 1;
            }
        }
        6 => {
            while np != 0 as u_int {
                window_copy_cursor_jump_to_back(context);
                np -= 1;
            }
        }
        _ => {}
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_jump_reverse(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    let jump_type = cs
        .state
        .borrow()
        .jumptype;
    match jump_type {
        3 => {
            while np != 0 as u_int {
                window_copy_cursor_jump_back(context);
                np -= 1;
            }
        }
        4 => {
            while np != 0 as u_int {
                window_copy_cursor_jump(context);
                np -= 1;
            }
        }
        5 => {
            while np != 0 as u_int {
                window_copy_cursor_jump_to_back(context);
                np -= 1;
            }
        }
        6 => {
            while np != 0 as u_int {
                window_copy_cursor_jump_to(context);
                np -= 1;
            }
        }
        _ => {}
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_middle_line(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    {
        let mut state = cs
            .state
            .borrow_mut();
        state.cx = 0;
        state.cy = (state
            .screen
            .grid()
            .height
            - 1)
            / 2;
    }
    window_copy_update_selection_ctx(context, 1, 0);
    return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_previous_matching_bracket(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut prefix = context.prefix();
    while prefix != 0 {
        let movement = {
            let data = cs
                .state
                .borrow();
            let backing = &*data.backing;
            data.previous_matching_bracket(backing.grid())
        };
        match movement {
            MatchingBracketMove::Position(column, row) => window_copy_scroll_to_ctx(context, column, row, 0),
            MatchingBracketMove::PreviousWord => window_copy_cursor_previous_word(context, b"}])".as_bstr(), 1),
            MatchingBracketMove::None => {}
            MatchingBracketMove::NextWordEnd | MatchingBracketMove::ViClosing(_, _) => {
                unreachable!("previous bracket search returned a forward movement")
            }
        }
        prefix -= 1;
    }
    CopyCommandAction::WINDOW_COPY_CMD_MOVE
}
unsafe fn window_copy_cmd_next_matching_bracket(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut prefix = context.prefix();
    while prefix != 0 {
        let movement = {
            let data = cs
                .state
                .borrow();
            let backing = &*data.backing;
            data.next_matching_bracket(backing.grid())
        };
        match movement {
            MatchingBracketMove::Position(column, row) => window_copy_scroll_to_ctx(context, column, row, 0),
            MatchingBracketMove::NextWordEnd => window_copy_cursor_next_word_end(context, b"{[(".as_bstr(), 0),
            MatchingBracketMove::ViClosing(saved_column, saved_row) => {
                let (column, row) = {
                    let data = cs
                        .state
                        .borrow();
                    let backing = &*data.backing;
                    (data.cx, data.visible_row(backing.grid(), data.cy))
                };
                window_copy_scroll_to_ctx(context, column, row, 0);
                window_copy_cmd_previous_matching_bracket(context, cs);
                let still_on_closing = {
                    let data = cs
                        .state
                        .borrow();
                    let backing = &*data.backing;
                    let grid = backing.grid();
                    let column = data.cx;
                    let row = data.visible_row(grid, data.cy);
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
    CopyCommandAction::WINDOW_COPY_CMD_MOVE
}
unsafe fn window_copy_cmd_next_paragraph(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    while np != 0 as u_int {
        window_copy_next_paragraph(context);
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_next_space(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    while np != 0 as u_int {
        window_copy_cursor_next_word(context, b"".as_bstr());
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_next_space_end(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    while np != 0 as u_int {
        window_copy_cursor_next_word_end(context, b"".as_bstr(), 0);
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_next_word(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    let session = &*cs.s;

    let core = session.model();
    let separators = option_string(core.state(), session.option_owner(), b"word-separators");
    while np != 0 as u_int {
        window_copy_cursor_next_word(context, separators.as_bstr());
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_next_word_end(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    let session = &*cs.s;

    let core = session.model();
    let separators = option_string(core.state(), session.option_owner(), b"word-separators");
    while np != 0 as u_int {
        window_copy_cursor_next_word_end(context, separators.as_bstr(), 0);
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_other_end(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    cs.state
        .borrow_mut()
        .selflag = CopySelectionUnit::SEL_CHAR;
    if np % 2 != 0 {
        window_copy_other_end(context);
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_selection_mode(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let session = &*cs.s;
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    let selection_mode = arguments.string(0);
    if selection_mode.is_none()
        || selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"char"))
        || selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"c"))
    {
        cs.state
            .borrow_mut()
            .selflag = CopySelectionUnit::SEL_CHAR;
        return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
    }
    if selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"word"))
        || selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"w"))
    {
        let core = session.model();
        let separators = option_string(core.state(), session.option_owner(), b"word-separators");
        let mut data = cs
            .state
            .borrow_mut();
        data.separators = Some(Box::new(separators));
        data.selflag = CopySelectionUnit::SEL_WORD;
        return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
    }
    if selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"line"))
        || selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"l"))
    {
        let pane = &*context.pane();
        let window = &*pane.window();
        let vi_mode_value: i64 = MODEKEY_VI.into();
        let vi_mode = option_number(
            pane.model()
                .state(),
            window.option_owner(),
            b"mode-keys",
        ) == vi_mode_value;
        let (scroll_target, update_selection) = {
            let mut data = cs
                .state
                .borrow_mut();
            data.selflag = CopySelectionUnit::SEL_LINE;
            if data
                .screen
                .sel
                .is_none()
            {
                return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
            }
            let (fixed_x, fixed_y) = if data.cursordrag == CopyCursorDrag::CURSORDRAG_SEL {
                (data.endselx, data.endsely)
            } else {
                (data.selx, data.sely)
            };
            let (mut start_x, mut start_y, mut end_x, mut end_y) =
                (data.selx, data.sely, data.endselx, data.endsely);
            if end_y < start_y || end_y == start_y && end_x < start_x {
                (start_x, end_x) = (end_x, start_x);
                (start_y, end_y) = (end_y, start_y);
            }
            let backing = &*data.backing;
            let grid = backing.grid();
            let mut reader = GridReader::new(grid, start_x, start_y);
            reader.cursor_start_of_line(true);
            (start_x, start_y) = reader.cursor();
            let mut reader = GridReader::new(grid, end_x, end_y);
            reader.cursor_end_of_line(true, false);
            (end_x, end_y) = reader.cursor();
            data.rectflag = 0;
            (data.selx, data.selrx, data.sely, data.selry) = (start_x, start_x, start_y, start_y);
            (data.endselx, data.endselrx, data.endsely, data.endselry) = (end_x, end_x, end_y, end_y);
            let cursor_x = data.cx;
            let cursor_y = data.visible_row(grid, data.cy);
            data.dx = fixed_x;
            data.dy = fixed_y;
            let scroll_target = if data.cursordrag != CopyCursorDrag::CURSORDRAG_NONE
                && (cursor_y < fixed_y || cursor_y == fixed_y && cursor_x < fixed_x)
            {
                data.lineflag = CopyLineSelection::LINE_SEL_RIGHT_LEFT;
                data.cursordrag = CopyCursorDrag::CURSORDRAG_SEL;
                Some((start_x, start_y))
            } else {
                data.lineflag = CopyLineSelection::LINE_SEL_LEFT_RIGHT;
                if data.cursordrag != CopyCursorDrag::CURSORDRAG_NONE {
                    data.cursordrag = CopyCursorDrag::CURSORDRAG_ENDSEL;
                    Some((data.cursor_limit(grid, end_y, false, vi_mode), end_y))
                } else {
                    None
                }
            };
            (scroll_target, data.cursordrag == CopyCursorDrag::CURSORDRAG_NONE)
        };
        if let Some((column, row)) = scroll_target {
            window_copy_scroll_to_ctx(context, column, row, 1);
        }
        if update_selection {
            window_copy_set_selection_ctx(context, 0, 0);
        }
        return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
    }
    CopyCommandAction::WINDOW_COPY_CMD_MOVE
}
unsafe fn window_copy_cmd_page_down(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    while np != 0 as u_int {
        let scroll_exit = cs
            .state
            .borrow()
            .scroll_exit;
        if window_copy_pagedown_ctx(context, 0, scroll_exit) != 0 {
            return CopyCommandAction::WINDOW_COPY_CMD_CANCEL;
        }
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_page_down_and_cancel(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    while np != 0 as u_int {
        if window_copy_pagedown_ctx(context, 0, 1) != 0 {
            return CopyCommandAction::WINDOW_COPY_CMD_CANCEL;
        }
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_page_up(context: &mut ModeCtx<'_>, _cs: &mut CopyCommandContext) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    while np != 0 as u_int {
        window_copy_pageup_ctx(context, 0);
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_previous_paragraph(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    while np != 0 as u_int {
        window_copy_previous_paragraph(context);
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_previous_space(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    while np != 0 as u_int {
        window_copy_cursor_previous_word(context, b"".as_bstr(), 1);
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_previous_word(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    let session = &*cs.s;

    let core = session.model();
    let separators = option_string(core.state(), session.option_owner(), b"word-separators");
    while np != 0 as u_int {
        window_copy_cursor_previous_word(context, separators.as_bstr(), 1);
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_rectangle_on(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    cs.state
        .borrow_mut()
        .lineflag = CopyLineSelection::LINE_SEL_NONE;
    window_copy_rectangle_set_ctx(context, 1);
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_rectangle_off(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    cs.state
        .borrow_mut()
        .lineflag = CopyLineSelection::LINE_SEL_NONE;
    window_copy_rectangle_set_ctx(context, 0);
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_rectangle_toggle(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let enabled = {
        let mut state = cs
            .state
            .borrow_mut();
        state.lineflag = CopyLineSelection::LINE_SEL_NONE;
        state.rectflag == 0
    };
    window_copy_rectangle_set_ctx(context, i32::from(enabled));
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
fn window_copy_cmd_scroll_exit_on(_context: &mut ModeCtx<'_>, cs: &mut CopyCommandContext) -> CopyCommandAction {
    cs.state
        .borrow_mut()
        .scroll_exit = 1;
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
fn window_copy_cmd_scroll_exit_off(
    _context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    cs.state
        .borrow_mut()
        .scroll_exit = 0;
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
fn window_copy_cmd_scroll_exit_toggle(
    _context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut state = cs
        .state
        .borrow_mut();
    state.scroll_exit = i32::from(state.scroll_exit == 0);
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_scroll_down(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    let mut dragging: ::core::ffi::c_int = 0;
    {
        let state = cs
            .state
            .borrow();
        if state.oy == 0
            && state.scroll_exit != 0
            && state
                .screen
                .sel
                .is_none()
        {
            return CopyCommandAction::WINDOW_COPY_CMD_CANCEL;
        }
        if state.oy == 0 {
            return CopyCommandAction::WINDOW_COPY_CMD_NOTHING;
        }
    }
    dragging = if cs
        .c
        .is_null()
    {
        0
    } else {
        let client = &*cs.c;
        (client
            .tty
            .mouse_drag_flag
            != 0) as i32
    };
    if cs
        .state
        .borrow()
        .screen
        .sel
        .is_some()
        && dragging == 0
    {
        {
            let mut state = cs
                .state
                .borrow_mut();
            state.cursordrag = CopyCursorDrag::CURSORDRAG_NONE;
            state.lineflag = CopyLineSelection::LINE_SEL_NONE;
        }
        window_copy_scroll_lines(context, true, np);
        return CopyCommandAction::WINDOW_COPY_CMD_NOTHING;
    }
    while np != 0 as u_int {
        window_copy_cursor_vertical(context, false, true);
        np -= 1;
    }
    let state = cs
        .state
        .borrow();
    if state.scroll_exit != 0
        && state.oy == 0
        && state
            .screen
            .sel
            .is_none()
    {
        return CopyCommandAction::WINDOW_COPY_CMD_CANCEL;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_scroll_down_and_cancel(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    let mut dragging: ::core::ffi::c_int = 0;
    dragging = if cs
        .c
        .is_null()
    {
        0
    } else {
        let client = &*cs.c;
        (client
            .tty
            .mouse_drag_flag
            != 0) as i32
    };
    if cs
        .state
        .borrow()
        .screen
        .sel
        .is_some()
        && dragging == 0
    {
        {
            let mut state = cs
                .state
                .borrow_mut();
            state.cursordrag = CopyCursorDrag::CURSORDRAG_NONE;
            state.lineflag = CopyLineSelection::LINE_SEL_NONE;
        }
        window_copy_scroll_lines(context, true, np);
        return CopyCommandAction::WINDOW_COPY_CMD_NOTHING;
    }
    while np != 0 as u_int {
        window_copy_cursor_vertical(context, false, true);
        np -= 1;
    }
    if cs
        .state
        .borrow()
        .oy
        == 0
    {
        return CopyCommandAction::WINDOW_COPY_CMD_CANCEL;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_scroll_up(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    let mut dragging: ::core::ffi::c_int = 0;
    let at_history_top = {
        let state = cs
            .state
            .borrow();
        let backing = &*state.backing;
        state.oy
            == backing
                .grid()
                .history_size
    };
    if at_history_top {
        return CopyCommandAction::WINDOW_COPY_CMD_NOTHING;
    }
    dragging = if cs
        .c
        .is_null()
    {
        0
    } else {
        let client = &*cs.c;
        (client
            .tty
            .mouse_drag_flag
            != 0) as i32
    };
    if cs
        .state
        .borrow()
        .screen
        .sel
        .is_some()
        && dragging == 0
    {
        {
            let mut state = cs
                .state
                .borrow_mut();
            state.cursordrag = CopyCursorDrag::CURSORDRAG_NONE;
            state.lineflag = CopyLineSelection::LINE_SEL_NONE;
        }
        window_copy_scroll_lines(context, false, np);
        return CopyCommandAction::WINDOW_COPY_CMD_NOTHING;
    }
    while np != 0 as u_int {
        window_copy_cursor_vertical(context, true, true);
        np -= 1;
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_search_again(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    let (search_type, search_regex) = {
        let state = cs
            .state
            .borrow();
        (state.searchtype, state.searchregex)
    };
    if search_type == CopySearchOrJump::WINDOW_COPY_SEARCHUP.0 as ::core::ffi::c_int {
        while np != 0 as u_int {
            window_copy_search_ctx(context, 0, search_regex);
            np -= 1;
        }
    } else if search_type == CopySearchOrJump::WINDOW_COPY_SEARCHDOWN.0 as ::core::ffi::c_int {
        while np != 0 as u_int {
            window_copy_search_ctx(context, 1, search_regex);
            np -= 1;
        }
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_search_reverse(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    let (search_type, search_regex) = {
        let state = cs
            .state
            .borrow();
        (state.searchtype, state.searchregex)
    };
    if search_type == CopySearchOrJump::WINDOW_COPY_SEARCHUP.0 as ::core::ffi::c_int {
        while np != 0 as u_int {
            window_copy_search_ctx(context, 1, search_regex);
            np -= 1;
        }
    } else if search_type == CopySearchOrJump::WINDOW_COPY_SEARCHDOWN.0 as ::core::ffi::c_int {
        while np != 0 as u_int {
            window_copy_search_ctx(context, 0, search_regex);
            np -= 1;
        }
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_select_line(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut prefix = context.prefix();
    {
        let mut data = cs
            .state
            .borrow_mut();
        data.lineflag = CopyLineSelection::LINE_SEL_LEFT_RIGHT;
        data.rectflag = 0;
        data.selflag = CopySelectionUnit::SEL_LINE;
        data.dx = data.cx;
        let backing = &*data.backing;
        data.dy = data.visible_row(backing.grid(), data.cy);
    }
    window_copy_cursor_start_of_line(context);
    {
        let mut data = cs
            .state
            .borrow_mut();
        let backing = &*data.backing;
        data.selrx = data.cx;
        data.selry = data.visible_row(backing.grid(), data.cy);
        data.endselry = data.selry;
    }
    window_copy_start_selection_ctx(context);
    window_copy_cursor_end_of_line(context);
    {
        let mut data = cs
            .state
            .borrow_mut();
        let backing = &*data.backing;
        data.endselry = data.visible_row(backing.grid(), data.cy);
        data.endselrx = backing
            .grid()
            .line_length(data.endselry);
    }
    while prefix > 1 {
        window_copy_cursor_vertical(context, false, false);
        window_copy_cursor_end_of_line(context);
        prefix -= 1;
    }
    CopyCommandAction::WINDOW_COPY_CMD_REDRAW
}
unsafe fn window_copy_cmd_select_word(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let session = &*cs.s;
    let core = session.model();
    let separators = option_string(core.state(), session.option_owner(), b"word-separators");
    {
        let mut data = cs
            .state
            .borrow_mut();
        data.lineflag = CopyLineSelection::LINE_SEL_LEFT_RIGHT;
        data.rectflag = 0;
        data.selflag = CopySelectionUnit::SEL_WORD;
        data.dx = data.cx;
        let backing = &*data.backing;
        data.dy = data.visible_row(backing.grid(), data.cy);
        // Selection synchronization reads the separators as soon as the selection starts.
        data.separators = Some(Box::new(separators.clone()));
    }
    window_copy_cursor_previous_word(context, separators.as_bstr(), 0);
    let (column, row) = {
        let mut data = cs
            .state
            .borrow_mut();
        let backing = &*data.backing;
        let row = data.visible_row(backing.grid(), data.cy);
        data.selrx = data.cx;
        data.selry = row;
        (data.cx, row)
    };
    window_copy_start_selection_ctx(context);
    let (next_word_end, cursor_y) = {
        let data = cs
            .state
            .borrow();
        let backing = &*data.backing;
        let grid = backing.grid();
        let mut next_column = column + 1;
        let mut next_row = row;
        if grid
            .line(next_row)
            .flags
            .contains(LineFlags::WRAPPED)
            && next_column > grid.width - 1
        {
            next_column = 0;
            next_row += 1;
        }
        (
            column >= grid.line_length(row) || grid.in_set(next_column, next_row, GridReader::WHITESPACE) == 0,
            data.cy,
        )
    };
    if next_word_end {
        window_copy_cursor_next_word_end(context, separators.as_bstr(), 1);
    } else {
        window_copy_update_cursor_ctx(context, column, cursor_y);
        if window_copy_update_selection_ctx(context, 1, 1) != 0 {
            let cursor_y = cs
                .state
                .borrow()
                .cy;
            window_copy_redraw_lines_ctx(context, cursor_y, 1);
        }
    }
    {
        let mut data = cs
            .state
            .borrow_mut();
        let backing = &*data.backing;
        data.endselrx = data.cx;
        data.endselry = data.visible_row(backing.grid(), data.cy);
        if data.dy > data.endselry {
            data.dy = data.endselry;
            data.dx = data.endselrx;
        } else if data.dx > data.endselrx {
            data.dx = data.endselrx;
        }
    }
    CopyCommandAction::WINDOW_COPY_CMD_REDRAW
}
unsafe fn window_copy_cmd_set_mark(
    _context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut state = cs
        .state
        .borrow_mut();
    let backing = &*state.backing;
    state.set_mark(backing.grid());
    return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_start_of_line(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cursor_start_of_line(context);
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_top_line(context: &mut ModeCtx<'_>, cs: &mut CopyCommandContext) -> CopyCommandAction {
    {
        let mut state = cs
            .state
            .borrow_mut();
        state.cx = 0;
        state.cy = 0;
    }
    window_copy_update_selection_ctx(context, 1, 0);
    return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_copy_pipe_no_clear(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut s: *mut Session = cs.s;
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    let mut command: Option<BString> = None;
    let mut prefix: Option<BString> = None;
    let arg0 = arguments.string(0);
    let set_paste = (arguments.flag_count(b'P') == 0) as i32;
    let set_clip = (arguments.flag_count(b'C') == 0) as i32;
    if let Some(arg1) = arguments.string(1) {
        prefix = Some(window_copy_expand_argument(cs, arg1));
    }
    if !s.is_null() && arg0.is_some_and(|value| !value.is_empty()) {
        command = Some(window_copy_expand_argument(cs, arg0.expect("present command argument")));
    }
    window_copy_copy_pipe(
        context,
        s,
        prefix
            .as_ref()
            .map(|value| value.as_bstr()),
        command
            .as_ref()
            .map(|value| value.as_bstr()),
        set_paste,
        set_clip,
    );
    return CopyCommandAction::WINDOW_COPY_CMD_NOTHING;
}
unsafe fn window_copy_cmd_copy_pipe(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_copy_pipe_no_clear(context, cs);
    window_copy_clear_selection_ctx(context);
    return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_copy_pipe_and_cancel(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_copy_pipe_no_clear(context, cs);
    window_copy_clear_selection_ctx(context);
    return CopyCommandAction::WINDOW_COPY_CMD_CANCEL;
}
unsafe fn window_copy_cmd_pipe_no_clear(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut s: *mut Session = cs.s;
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    let arg0 = arguments.string(0);
    let mut command: Option<BString> = None;
    if !s.is_null() && arg0.is_some_and(|value| !value.is_empty()) {
        command = Some(window_copy_expand_argument(cs, arg0.expect("present command argument")));
    }
    let mut length = 0;
    let buffer = window_copy_pipe_run(
        context,
        s,
        command
            .as_ref()
            .map(|value| value.as_bstr()),
        &raw mut length,
    );
    free(buffer);
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_pipe(context: &mut ModeCtx<'_>, cs: &mut CopyCommandContext) -> CopyCommandAction {
    window_copy_cmd_pipe_no_clear(context, cs);
    window_copy_clear_selection_ctx(context);
    return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_pipe_and_cancel(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_pipe_no_clear(context, cs);
    window_copy_clear_selection_ctx(context);
    return CopyCommandAction::WINDOW_COPY_CMD_CANCEL;
}
unsafe fn window_copy_cmd_goto_line(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    let arg0 = arguments
        .string(0)
        .expect("goto-line has one argument");
    if !arg0.is_empty() {
        window_copy_goto_line_ctx(context, arg0);
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_jump_backward(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    let arg0 = arguments
        .string(0)
        .expect("jump-backward has one argument");
    if !arg0.is_empty() {
        {
            let mut state = cs
                .state
                .borrow_mut();
            state.jumptype = CopySearchOrJump::WINDOW_COPY_JUMPBACKWARD.0 as i32;
            free(
                state
                    .jumpchar
                    .cast(),
            );
            state.jumpchar = utf8_from_bytes(arg0);
        }
        while np != 0 as u_int {
            window_copy_cursor_jump_back(context);
            np -= 1;
        }
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_jump_forward(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    let arg0 = arguments
        .string(0)
        .expect("jump-forward has one argument");
    if !arg0.is_empty() {
        {
            let mut state = cs
                .state
                .borrow_mut();
            state.jumptype = CopySearchOrJump::WINDOW_COPY_JUMPFORWARD.0 as i32;
            free(
                state
                    .jumpchar
                    .cast(),
            );
            state.jumpchar = utf8_from_bytes(arg0);
        }
        while np != 0 as u_int {
            window_copy_cursor_jump(context);
            np -= 1;
        }
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_jump_to_backward(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    let arg0 = arguments
        .string(0)
        .expect("jump-to-backward has one argument");
    if !arg0.is_empty() {
        {
            let mut state = cs
                .state
                .borrow_mut();
            state.jumptype = CopySearchOrJump::WINDOW_COPY_JUMPTOBACKWARD.0 as i32;
            free(
                state
                    .jumpchar
                    .cast(),
            );
            state.jumpchar = utf8_from_bytes(arg0);
        }
        while np != 0 as u_int {
            window_copy_cursor_jump_to_back(context);
            np -= 1;
        }
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_jump_to_forward(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    let arg0 = arguments
        .string(0)
        .expect("jump-to-forward has one argument");
    if !arg0.is_empty() {
        {
            let mut state = cs
                .state
                .borrow_mut();
            state.jumptype = CopySearchOrJump::WINDOW_COPY_JUMPTOFORWARD.0 as i32;
            free(
                state
                    .jumpchar
                    .cast(),
            );
            state.jumpchar = utf8_from_bytes(arg0);
        }
        while np != 0 as u_int {
            window_copy_cursor_jump_to(context);
            np -= 1;
        }
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_jump_to_mark(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_jump_to_mark(context);
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_next_prompt(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    window_copy_cursor_prompt(context, 1, arguments.flag_count(b'o') as i32);
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_previous_prompt(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    window_copy_cursor_prompt(context, 0, arguments.flag_count(b'o') as i32);
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_search_backward(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    if window_copy_expand_search_string(cs) == 0 {
        return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
    }
    let search = {
        let mut state = cs
            .state
            .borrow_mut();
        let search = !state
            .searchstr
            .is_null();
        if search {
            state.searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHUP.0 as i32;
            state.searchregex = 1;
            state.timeout = 0;
        }
        search
    };
    if search {
        while np != 0 as u_int {
            window_copy_search_ctx(context, 0, 1);
            np -= 1;
        }
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_search_backward_text(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    if window_copy_expand_search_string(cs) == 0 {
        return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
    }
    let search = {
        let mut state = cs
            .state
            .borrow_mut();
        let search = !state
            .searchstr
            .is_null();
        if search {
            state.searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHUP.0 as i32;
            state.searchregex = 0;
            state.timeout = 0;
        }
        search
    };
    if search {
        while np != 0 as u_int {
            window_copy_search_ctx(context, 0, 0);
            np -= 1;
        }
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_search_forward(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    if window_copy_expand_search_string(cs) == 0 {
        return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
    }
    let search = {
        let mut state = cs
            .state
            .borrow_mut();
        let search = !state
            .searchstr
            .is_null();
        if search {
            state.searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHDOWN.0 as i32;
            state.searchregex = 1;
            state.timeout = 0;
        }
        search
    };
    if search {
        while np != 0 as u_int {
            window_copy_search_ctx(context, 1, 1);
            np -= 1;
        }
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_search_forward_text(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    if window_copy_expand_search_string(cs) == 0 {
        return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
    }
    let search = {
        let mut state = cs
            .state
            .borrow_mut();
        let search = !state
            .searchstr
            .is_null();
        if search {
            state.searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHDOWN.0 as i32;
            state.searchregex = 0;
            state.timeout = 0;
        }
        search
    };
    if search {
        while np != 0 as u_int {
            window_copy_search_ctx(context, 1, 0);
            np -= 1;
        }
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_search_backward_incremental(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    let argument = arguments
        .string(0)
        .expect("incremental search has one argument");
    let (prefix, search) = match argument.split_first() {
        Some((&prefix, search)) => (prefix, search),
        None => (0, b"".as_slice()),
    };
    let mut action: CopyCommandAction = CopyCommandAction::WINDOW_COPY_CMD_MOVE;
    crate::log_debug!("window_copy_cmd_search_backward_incremental: {}", LogBytes(argument));
    let pane = &*context.pane();
    let window = &*pane.window();
    let vi_mode_value: i64 = MODEKEY_VI.into();
    let vi_mode = option_number(
        pane.model()
            .state(),
        window.option_owner(),
        b"mode-keys",
    ) == vi_mode_value;
    {
        let mut state = cs
            .state
            .borrow_mut();
        state.timeout = 0;
        if state.searchx == -1 || state.searchy == -1 {
            state.searchx = state.cx as i32;
            state.searchy = state.cy as i32;
            state.searcho = state.oy as i32;
        } else if !state
            .searchstr
            .is_null()
            && CStr::from_ptr(state.searchstr).to_bytes() != search
        {
            state.cx = state.searchx as u32;
            state.cy = state.searchy as u32;
            state.oy = state.searcho as u32;
            let backing = &*state.backing;
            let grid = backing.grid();
            state.cx = state.cursor_limit(grid, state.visible_row(grid, state.cy), false, vi_mode);
            action = CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
        }
    }
    if search.is_empty() {
        window_copy_clear_marks_ctx(context);
        return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
    }
    match i32::from(prefix) {
        61 | 45 => {
            {
                let mut state = cs
                    .state
                    .borrow_mut();
                state.searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHUP.0 as i32;
                state.searchregex = 0;
                free(
                    state
                        .searchstr
                        .cast(),
                );
                state.searchstr = xstrdup(build_c_string_or_fatal(|value| value.bytes(search)).as_ptr());
            }
            if window_copy_search_ctx(context, 0, 0) == 0 {
                window_copy_clear_marks_ctx(context);
                return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
            }
        }
        43 => {
            {
                let mut state = cs
                    .state
                    .borrow_mut();
                state.searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHDOWN.0 as i32;
                state.searchregex = 0;
                free(
                    state
                        .searchstr
                        .cast(),
                );
                state.searchstr = xstrdup(build_c_string_or_fatal(|value| value.bytes(search)).as_ptr());
            }
            if window_copy_search_ctx(context, 1, 0) == 0 {
                window_copy_clear_marks_ctx(context);
                return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
            }
        }
        _ => {}
    }
    return action;
}
unsafe fn window_copy_cmd_search_forward_incremental(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &*cs.wargs;
    let argument = arguments
        .string(0)
        .expect("incremental search has one argument");
    let (prefix, search) = match argument.split_first() {
        Some((&prefix, search)) => (prefix, search),
        None => (0, b"".as_slice()),
    };
    let mut action: CopyCommandAction = CopyCommandAction::WINDOW_COPY_CMD_MOVE;
    crate::log_debug!("window_copy_cmd_search_forward_incremental: {}", LogBytes(argument));
    let pane = &*context.pane();
    let window = &*pane.window();
    let vi_mode_value: i64 = MODEKEY_VI.into();
    let vi_mode = option_number(
        pane.model()
            .state(),
        window.option_owner(),
        b"mode-keys",
    ) == vi_mode_value;
    {
        let mut state = cs
            .state
            .borrow_mut();
        state.timeout = 0;
        if state.searchx == -1 || state.searchy == -1 {
            state.searchx = state.cx as i32;
            state.searchy = state.cy as i32;
            state.searcho = state.oy as i32;
        } else if !state
            .searchstr
            .is_null()
            && CStr::from_ptr(state.searchstr).to_bytes() != search
        {
            state.cx = state.searchx as u32;
            state.cy = state.searchy as u32;
            state.oy = state.searcho as u32;
            let backing = &*state.backing;
            let grid = backing.grid();
            state.cx = state.cursor_limit(grid, state.visible_row(grid, state.cy), false, vi_mode);
            action = CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
        }
    }
    if search.is_empty() {
        window_copy_clear_marks_ctx(context);
        return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
    }
    match i32::from(prefix) {
        61 | 43 => {
            {
                let mut state = cs
                    .state
                    .borrow_mut();
                state.searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHDOWN.0 as i32;
                state.searchregex = 0;
                free(
                    state
                        .searchstr
                        .cast(),
                );
                state.searchstr = xstrdup(build_c_string_or_fatal(|value| value.bytes(search)).as_ptr());
            }
            if window_copy_search_ctx(context, 1, 0) == 0 {
                window_copy_clear_marks_ctx(context);
                return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
            }
        }
        45 => {
            {
                let mut state = cs
                    .state
                    .borrow_mut();
                state.searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHUP.0 as i32;
                state.searchregex = 0;
                free(
                    state
                        .searchstr
                        .cast(),
                );
                state.searchstr = xstrdup(build_c_string_or_fatal(|value| value.bytes(search)).as_ptr());
            }
            if window_copy_search_ctx(context, 0, 0) == 0 {
                window_copy_clear_marks_ctx(context);
                return CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
            }
        }
        _ => {}
    }
    return action;
}
unsafe fn window_copy_do_refresh(context: &mut ModeCtx<'_>, follow: bool) {
    let source_pane = context.source_pane();
    let pane_pointer = context.pane();
    let pane = &*pane_pointer;
    let window = &*pane.window();
    let vi_mode_value: i64 = MODEKEY_VI.into();
    let vi_mode = option_number(
        pane.model()
            .state(),
        window.option_owner(),
        b"mode-keys",
    ) == vi_mode_value;
    let state = context.state::<CopyModeState>();
    let scroll_from_top = {
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        let history_size = backing
            .grid()
            .history_size;
        if data.oy > history_size {
            data.oy = history_size;
        }
        history_size - data.oy
    };
    if !window_copy_sync_backing_ctx(context) {
        let mut data = state.borrow_mut();
        (&mut *data.backing).free();
        drop(Box::from_raw(data.backing));
        data.backing = window_copy_clone_screen(
            &raw mut (*source_pane).base,
            &raw mut data.screen,
            ptr::null_mut(),
            ptr::null_mut(),
            i32::from(source_pane != pane_pointer),
        );
    }
    {
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        let grid = backing.grid();
        if follow {
            data.cy = data
                .screen
                .grid()
                .height
                - 1;
            data.cx = data.cursor_limit(grid, grid.history_size + data.cy, false, vi_mode);
            data.oy = 0;
        } else if scroll_from_top <= grid.history_size {
            data.oy = grid.history_size - scroll_from_top;
        } else {
            data.cy = 0;
            data.oy = grid.history_size;
        }
        data.sync_snapshot(
            (*source_pane)
                .base
                .grid(),
        );
    }
    window_copy_size_changed_ctx(context);
}

unsafe fn window_copy_refresh_arm(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    if state
        .borrow()
        .refresh_active
        != 0
    {
        window_copy_arm_deadline_ctx(context, DeadlineKind::CopyRefresh);
    }
}

unsafe fn window_copy_refresh_allowed(context: &ModeCtx<'_>) -> bool {
    let state = context.state::<CopyModeState>();
    state
        .borrow()
        .viewmode
        == 0
        && context.source_pane() == context.pane()
}

unsafe fn window_copy_handle_refresh_deadline(context: &mut ModeCtx<'_>) {
    let pane = context.pane();
    if !window_copy_mode_is_current(context) {
        return;
    }
    let state = context.state::<CopyModeState>();
    let refresh = {
        let data = state.borrow();
        if data.refresh_active == 0 {
            return;
        }
        (*pane)
            .flags
            .contains(crate::mux::window::PaneFlags::UNSEENCHANGES)
            && data
                .screen
                .sel
                .is_none()
            && data.cursordrag == CopyCursorDrag::CURSORDRAG_NONE
    };
    if refresh {
        let follow = {
            let data = state.borrow();
            data.oy == 0
                && data.cy
                    == data
                        .screen
                        .grid()
                        .height
                        - 1
        };
        window_copy_do_refresh(context, follow);
        window_copy_redraw_screen_ctx(context);
        (*pane)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
        (*pane)
            .flags
            .remove(crate::mux::window::PaneFlags::UNSEENCHANGES);
    }
    window_copy_refresh_arm(context);
}
pub(crate) unsafe fn window_copy_handle_deadline(core: &CoreState, id: ModeId, due: DueDeadline) {
    if due.owner != id.deadline_owner() {
        return;
    }
    core.with_mode(id, |context| match due.kind {
        DeadlineKind::CopyDrag => window_copy_handle_drag_deadline(context),
        DeadlineKind::CopyRefresh => window_copy_handle_refresh_deadline(context),
        _ => {}
    });
}
unsafe fn window_copy_refresh_start(context: &mut ModeCtx<'_>) {
    if !window_copy_refresh_allowed(context) {
        return;
    }
    let state = context.state::<CopyModeState>();
    if state
        .borrow()
        .refresh_active
        != 0
    {
        return;
    }
    state
        .borrow_mut()
        .refresh_active = 1;
    window_copy_refresh_arm(context);
}
unsafe fn window_copy_refresh_stop(context: &mut ModeCtx<'_>) {
    context
        .state::<CopyModeState>()
        .borrow_mut()
        .refresh_active = 0;
    let (core, owner) = context.deadline_owner();
    core.disarm(owner, DeadlineKind::CopyRefresh);
}
unsafe fn window_copy_cmd_refresh_now(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    if !window_copy_refresh_allowed(context) {
        return CopyCommandAction::WINDOW_COPY_CMD_NOTHING;
    }
    let data = cs
        .state
        .borrow();
    let follow = data.oy == 0
        && data.cy
            == data
                .screen
                .grid()
                .height
                - 1;
    drop(data);
    window_copy_do_refresh(context, follow);
    let pane = &mut *context.pane();
    pane.flags
        .remove(crate::mux::window::PaneFlags::UNSEENCHANGES);
    CopyCommandAction::WINDOW_COPY_CMD_REDRAW
}
unsafe fn window_copy_cmd_refresh_on(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_refresh_start(context);
    CopyCommandAction::WINDOW_COPY_CMD_MOVE
}
unsafe fn window_copy_cmd_refresh_off(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_refresh_stop(context);
    CopyCommandAction::WINDOW_COPY_CMD_MOVE
}
unsafe fn window_copy_cmd_refresh_toggle(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let refresh_active = cs
        .state
        .borrow()
        .refresh_active
        != 0;
    if refresh_active {
        window_copy_refresh_stop(context);
    } else {
        window_copy_refresh_start(context);
    }
    return CopyCommandAction::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_recentre_top_bottom(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let (cursor_y, old_scroll, last_row, target) = {
        let mut data = cs
            .state
            .borrow_mut();
        let backing = &*data.backing;
        let backing_row = backing
            .grid()
            .history_size
            - data.oy
            + data.cy;
        if data.recentre_line != backing_row {
            data.recentre_state = CopyRecentreState::RECENTRE_MIDDLE;
            data.recentre_line = backing_row;
        }
        let target = match data.recentre_state {
            CopyRecentreState::RECENTRE_MIDDLE => {
                data.recentre_state = CopyRecentreState::RECENTRE_TOP;
                CopyRecentreTarget::MIDDLE
            }
            CopyRecentreState::RECENTRE_TOP => {
                data.recentre_state = CopyRecentreState::RECENTRE_BOTTOM;
                CopyRecentreTarget::TOP
            }
            CopyRecentreState::RECENTRE_BOTTOM | _ => {
                data.recentre_state = CopyRecentreState::RECENTRE_MIDDLE;
                CopyRecentreTarget::BOTTOM
            }
        };
        (
            data.cy,
            data.oy,
            data.screen
                .grid()
                .height
                - 1,
            target,
        )
    };
    match target {
        CopyRecentreTarget::MIDDLE => {
            let middle = last_row / 2;
            if cursor_y < middle {
                window_copy_scroll_lines(context, false, middle - cursor_y);
            } else if cursor_y > middle {
                window_copy_scroll_lines(context, true, cursor_y - middle);
            }
            let mut data = cs
                .state
                .borrow_mut();
            if data.oy != old_scroll {
                data.cy = cursor_y + data.oy - old_scroll;
            }
        }
        CopyRecentreTarget::TOP => {
            window_copy_scroll_lines(context, true, cursor_y);
            let mut data = cs
                .state
                .borrow_mut();
            data.cy = cursor_y - (old_scroll - data.oy);
        }
        CopyRecentreTarget::BOTTOM => {
            window_copy_scroll_lines(context, false, last_row - cursor_y);
            let mut data = cs
                .state
                .borrow_mut();
            data.cy = cursor_y + data.oy - old_scroll;
        }
        _ => {}
    }
    window_copy_update_selection_view_ctx(context, 0, 0);
    CopyCommandAction::WINDOW_COPY_CMD_REDRAW
}
unsafe fn window_copy_cmd_line_numbers_on(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_set_line_numbers_ctx(context, 1, 1);
    return CopyCommandAction::WINDOW_COPY_CMD_NOTHING;
}
unsafe fn window_copy_cmd_line_numbers_off(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_set_line_numbers_ctx(context, 0, 0);
    return CopyCommandAction::WINDOW_COPY_CMD_NOTHING;
}
unsafe fn window_copy_cmd_line_numbers_toggle(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let pane = &*context.pane();
    let window = &*pane.window();
    let enabled = !cs
        .state
        .borrow()
        .line_numbers_active(
            pane.model()
                .state(),
            window.option_owner(),
        );
    window_copy_set_line_numbers_ctx(context, i32::from(enabled), 1);
    return CopyCommandAction::WINDOW_COPY_CMD_NOTHING;
}
// Keep each command's original argument template and handler together while
// turning the translated pointer table into immutable Rust metadata.
macro_rules! copy_commands {
    ($(
        CopyCommandSpec {
            command: $name:literal,
            minargs: $minargs:expr,
            maxargs: $maxargs:expr,
            args: $args:expr,
            flags: $flags:expr,
            clear: $clear:expr,
            f: Some($handler:ident $(,)?),
        },
    )*) => {
        [$(CopyCommand {
            name: match CStr::from_bytes_with_nul($name) {
                Ok(name) => name,
                Err(_) => panic!("copy command name must be NUL terminated"),
            },
            minargs: $minargs,
            maxargs: $maxargs,
            args: $args,
            readonly: $flags != 0,
            clear: $clear,
            handler: $handler,
        },)*]
    };
}

static window_copy_cmd_table: [CopyCommand; 99] = copy_commands![
    CopyCommandSpec {
        command: b"append-selection\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_append_selection),
    },
    CopyCommandSpec {
        command: b"append-selection-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_append_selection_and_cancel),
    },
    CopyCommandSpec {
        command: b"back-to-indentation\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_back_to_indentation),
    },
    CopyCommandSpec {
        command: b"begin-selection\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_begin_selection),
    },
    CopyCommandSpec {
        command: b"bottom-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_bottom_line),
    },
    CopyCommandSpec {
        command: b"cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_cancel,),
    },
    CopyCommandSpec {
        command: b"clear-selection\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_clear_selection),
    },
    CopyCommandSpec {
        command: b"copy-end-of-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_end_of_line),
    },
    CopyCommandSpec {
        command: b"copy-end-of-line-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_end_of_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-pipe-end-of-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_end_of_line),
    },
    CopyCommandSpec {
        command: b"copy-pipe-end-of-line-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_end_of_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_line),
    },
    CopyCommandSpec {
        command: b"copy-line-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-pipe-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_line),
    },
    CopyCommandSpec {
        command: b"copy-pipe-line-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-pipe-no-clear\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_copy_pipe_no_clear),
    },
    CopyCommandSpec {
        command: b"copy-pipe\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe),
    },
    CopyCommandSpec {
        command: b"copy-pipe-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-selection-no-clear\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_copy_selection_no_clear),
    },
    CopyCommandSpec {
        command: b"copy-selection\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_selection),
    },
    CopyCommandSpec {
        command: b"copy-selection-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_selection_and_cancel),
    },
    CopyCommandSpec {
        command: b"cursor-down\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_down),
    },
    CopyCommandSpec {
        command: b"cursor-down-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_cursor_down_and_cancel),
    },
    CopyCommandSpec {
        command: b"cursor-left\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_left),
    },
    CopyCommandSpec {
        command: b"cursor-right\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_right),
    },
    CopyCommandSpec {
        command: b"cursor-up\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_up),
    },
    CopyCommandSpec {
        command: b"cursor-centre-vertical\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_centre_vertical),
    },
    CopyCommandSpec {
        command: b"cursor-centre-horizontal\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_centre_horizontal),
    },
    CopyCommandSpec {
        command: b"end-of-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_end_of_line),
    },
    CopyCommandSpec {
        command: b"goto-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_goto_line),
    },
    CopyCommandSpec {
        command: b"halfpage-down\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_halfpage_down),
    },
    CopyCommandSpec {
        command: b"halfpage-down-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_halfpage_down_and_cancel),
    },
    CopyCommandSpec {
        command: b"halfpage-up\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_halfpage_up),
    },
    CopyCommandSpec {
        command: b"history-bottom\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_history_bottom),
    },
    CopyCommandSpec {
        command: b"history-top\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_history_top),
    },
    CopyCommandSpec {
        command: b"jump-again\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_again),
    },
    CopyCommandSpec {
        command: b"jump-backward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_backward),
    },
    CopyCommandSpec {
        command: b"jump-forward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_forward),
    },
    CopyCommandSpec {
        command: b"jump-reverse\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_reverse),
    },
    CopyCommandSpec {
        command: b"jump-to-backward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_to_backward),
    },
    CopyCommandSpec {
        command: b"jump-to-forward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_to_forward),
    },
    CopyCommandSpec {
        command: b"jump-to-mark\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_jump_to_mark),
    },
    CopyCommandSpec {
        command: b"line-numbers-on\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_line_numbers_on),
    },
    CopyCommandSpec {
        command: b"line-numbers-off\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_line_numbers_off),
    },
    CopyCommandSpec {
        command: b"line-numbers-toggle\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_line_numbers_toggle),
    },
    CopyCommandSpec {
        command: b"next-prompt\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"o",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_next_prompt),
    },
    CopyCommandSpec {
        command: b"previous-prompt\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"o",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_previous_prompt),
    },
    CopyCommandSpec {
        command: b"middle-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_middle_line),
    },
    CopyCommandSpec {
        command: b"next-matching-bracket\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_next_matching_bracket),
    },
    CopyCommandSpec {
        command: b"next-paragraph\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_paragraph),
    },
    CopyCommandSpec {
        command: b"next-space\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_space),
    },
    CopyCommandSpec {
        command: b"next-space-end\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_space_end),
    },
    CopyCommandSpec {
        command: b"next-word\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_word),
    },
    CopyCommandSpec {
        command: b"next-word-end\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_word_end),
    },
    CopyCommandSpec {
        command: b"other-end\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_other_end),
    },
    CopyCommandSpec {
        command: b"page-down\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_page_down),
    },
    CopyCommandSpec {
        command: b"page-down-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_page_down_and_cancel),
    },
    CopyCommandSpec {
        command: b"page-up\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_page_up),
    },
    CopyCommandSpec {
        command: b"pipe-no-clear\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_pipe_no_clear),
    },
    CopyCommandSpec {
        command: b"pipe\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_pipe,),
    },
    CopyCommandSpec {
        command: b"pipe-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_pipe_and_cancel),
    },
    CopyCommandSpec {
        command: b"previous-matching-bracket\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_previous_matching_bracket),
    },
    CopyCommandSpec {
        command: b"previous-paragraph\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_previous_paragraph),
    },
    CopyCommandSpec {
        command: b"previous-space\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_previous_space),
    },
    CopyCommandSpec {
        command: b"previous-word\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_previous_word),
    },
    CopyCommandSpec {
        command: b"recentre-top-bottom\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_recentre_top_bottom),
    },
    CopyCommandSpec {
        command: b"rectangle-on\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_on),
    },
    CopyCommandSpec {
        command: b"rectangle-off\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_off),
    },
    CopyCommandSpec {
        command: b"rectangle-toggle\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_toggle),
    },
    CopyCommandSpec {
        command: b"refresh-on\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_on),
    },
    CopyCommandSpec {
        command: b"refresh-off\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_off),
    },
    CopyCommandSpec {
        command: b"refresh-now\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_now),
    },
    CopyCommandSpec {
        command: b"refresh-toggle\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_toggle),
    },
    CopyCommandSpec {
        command: b"scroll-bottom\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_bottom),
    },
    CopyCommandSpec {
        command: b"scroll-down\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_scroll_down),
    },
    CopyCommandSpec {
        command: b"scroll-down-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_down_and_cancel),
    },
    CopyCommandSpec {
        command: b"scroll-exit-on\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_exit_on),
    },
    CopyCommandSpec {
        command: b"scroll-exit-off\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_exit_off),
    },
    CopyCommandSpec {
        command: b"scroll-exit-toggle\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_exit_toggle),
    },
    CopyCommandSpec {
        command: b"scroll-middle\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_middle),
    },
    CopyCommandSpec {
        command: b"scroll-to-mouse\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"e",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_scroll_to_mouse),
    },
    CopyCommandSpec {
        command: b"scroll-top\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_top),
    },
    CopyCommandSpec {
        command: b"scroll-up\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_scroll_up),
    },
    CopyCommandSpec {
        command: b"search-again\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_again),
    },
    CopyCommandSpec {
        command: b"search-backward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward),
    },
    CopyCommandSpec {
        command: b"search-backward-text\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward_text),
    },
    CopyCommandSpec {
        command: b"search-backward-incremental\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward_incremental),
    },
    CopyCommandSpec {
        command: b"search-forward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward),
    },
    CopyCommandSpec {
        command: b"search-forward-text\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward_text),
    },
    CopyCommandSpec {
        command: b"search-forward-incremental\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward_incremental),
    },
    CopyCommandSpec {
        command: b"search-reverse\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_reverse),
    },
    CopyCommandSpec {
        command: b"select-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_select_line),
    },
    CopyCommandSpec {
        command: b"select-word\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_select_word),
    },
    CopyCommandSpec {
        command: b"selection-mode\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_selection_mode),
    },
    CopyCommandSpec {
        command: b"set-mark\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_set_mark),
    },
    CopyCommandSpec {
        command: b"start-of-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_start_of_line),
    },
    CopyCommandSpec {
        command: b"stop-selection\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_stop_selection),
    },
    CopyCommandSpec {
        command: b"toggle-position\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_toggle_position),
    },
    CopyCommandSpec {
        command: b"top-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_top_line),
    },
];
pub const WINDOW_COPY_CMD_FLAG_READONLY: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
unsafe fn window_copy_mode_command(context: &mut ModeCtx<'_>, arguments: ModeCommandArgs<'_>) {
    let state = context.state::<CopyModeState>();
    let c = context.client_pointer(arguments.client);
    let s = context.session_pointer(arguments.session);
    let wl = context.winlink_pointer(arguments.winlink);
    let args = ptr::from_ref(arguments.arguments).cast_mut();
    let m = arguments
        .mouse
        .map_or(ptr::null_mut(), ptr::from_mut);
    let mut wp: *mut Pane = context.pane();
    let mode_id = context.id();
    let mut cs = CopyCommandContext {
        pane: wp,
        mode_id,
        args,
        wargs: ptr::null_mut(),
        m,
        c,
        s,
        wl,
        state,
    };
    // SAFETY: the caller keeps the command arguments alive for the complete dispatch.
    let arguments = &*args;
    if arguments.count() == 0 {
        return;
    }
    let command = arguments
        .string(0)
        .expect("nonempty argument list has a command");
    if !m.is_null()
        && (*m).valid
        && !((*m).button & MOUSE_MASK_BUTTONS as u_int == MOUSE_WHEEL_UP as u_int
            || (*m).button & MOUSE_MASK_BUTTONS as u_int == MOUSE_WHEEL_DOWN as u_int)
    {
        // SAFETY: the mouse event was checked non-null above and stays live for this command.
        window_copy_move_mouse(&mut *m);
        if !window_copy_mode_is_current(context) {
            return;
        }
    }
    let mut action = CopyCommandAction::WINDOW_COPY_CMD_MOVE;
    let mut clear = CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER;
    for entry in &window_copy_cmd_table {
        if entry
            .name
            .to_bytes()
            != command
        {
            continue;
        }
        if !c.is_null()
            && (*c)
                .flags
                .intersects(crate::app::server_client::ClientFlags::READ_ONLY)
            && !entry.readonly
        {
            status_message_set(c, -1, 1, 0, 0, |message| message.bytes(b"client is read-only"));
            return;
        }
        cs.wargs = match args_parse(&entry.args, arguments.values()) {
            Ok(parsed) => Box::into_raw(parsed),
            Err(_) => break,
        };
        clear = entry.clear;
        action = (entry.handler)(context, &mut cs);
        drop(Box::from_raw(cs.wargs));
        cs.wargs = ptr::null_mut();
        break;
    }
    if (*wp).current_mode_id() != Some(mode_id) {
        return;
    }
    let has_search_marks = !cs
        .state
        .borrow()
        .searchmark
        .is_null();
    if !command.starts_with(b"search-") && has_search_marks {
        let pane = &*wp;
        let window = &*pane.window();

        let core = pane.model();
        let keys = option_number(core.state(), window.option_owner(), b"mode-keys") as i32;
        if clear == CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY && keys == MODEKEY_VI {
            clear = CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER;
        }
        if clear != CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER {
            window_copy_clear_marks_ctx(context);
            let mut state = cs
                .state
                .borrow_mut();
            state.searchy = -1;
            state.searchx = state.searchy;
        }
        if action.0 == CopyCommandAction::WINDOW_COPY_CMD_MOVE.0 {
            action = CopyCommandAction::WINDOW_COPY_CMD_REDRAW;
        }
    }
    context.set_prefix(1);
    if action.0 == CopyCommandAction::WINDOW_COPY_CMD_CANCEL.0 {
        window_pane_reset_mode(wp);
    } else if action.0 == CopyCommandAction::WINDOW_COPY_CMD_REDRAW.0 {
        window_copy_redraw_screen_ctx(context);
    } else if action.0 == CopyCommandAction::WINDOW_COPY_CMD_MOVE.0 {
        window_copy_redraw_lines_ctx(context, 0, 1);
    }
}
unsafe fn window_copy_scroll_to_ctx(context: &mut ModeCtx<'_>, column: u32, row: u32, no_redraw: i32) {
    let pane = context.pane();
    let state = context.state::<CopyModeState>();
    let (scroll_changed, search_regex) = {
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        let scroll_changed = data.scroll_to(backing.grid(), column, row);
        let search_regex = (no_redraw == 0
            && !data
                .searchmark
                .is_null()
            && data.timeout == 0)
            .then_some(data.searchregex);
        (scroll_changed, search_regex)
    };
    if let Some(search_regex) = search_regex {
        window_copy_search_marks_ctx(context, ptr::null_mut(), search_regex, 1);
        if !window_copy_mode_is_current(context) {
            return;
        }
    }
    window_copy_update_selection_ctx(context, 1, 0);
    if scroll_changed {
        window_pane_scrollbar_show(pane, 1);
    }
    if no_redraw == 0 {
        window_copy_redraw_screen_ctx(context);
    }
}
fn window_copy_grid_cell(grid: &Grid, x: u32, y: u32) -> Cell {
    let mut cell = Cell::default();
    // SAFETY: `grid` and the local output cell remain valid for the call.
    unsafe { cell = (&*ptr::from_ref(grid).cast_mut()).cell(x, y) };
    cell
}

fn window_copy_lowercase_byte(byte: u8) -> u8 {
    // SAFETY: every byte value is valid input for C `tolower`.
    unsafe { tolower(i32::from(byte)) as u8 }
}

fn window_copy_characters_match(character: &Utf8Char, search: &Utf8Char, case_insensitive: bool) -> bool {
    if character.len() != search.len() || character.width() != search.width() {
        return false;
    }
    if case_insensitive && character.len() == 1 {
        return window_copy_lowercase_byte(character.first_byte()) == search.first_byte();
    }
    character.as_bytes() == search.as_bytes()
}

fn window_copy_search_compare(grid: &Grid, x: u32, y: u32, search_grid: &Grid, search_x: u32, cis: i32) -> i32 {
    let cell = window_copy_grid_cell(grid, x, y);
    let search_cell = window_copy_grid_cell(search_grid, search_x, 0);
    let character = &cell.character;
    let search_character = &search_cell.character;
    if search_character.first_byte() as i32 == '\t' as i32
        && search_character.len() == 1
        && cell
            .flags
            .contains(CellFlags::TAB)
    {
        return 1;
    }
    window_copy_characters_match(character, search_character, cis != 0) as i32
}
fn window_copy_search_lr(
    grid: &Grid,
    search_grid: &Grid,
    match_x: &mut u32,
    y: u32,
    first: u32,
    last: u32,
    cis: i32,
) -> i32 {
    // Copy-mode -s can trim every visible blank line, leaving no final row.
    let endline = (grid.history_size + grid.height).wrapping_sub(1);
    let mut ax = first;
    while ax < last {
        let mut padding = 0;
        let mut bx = 0;
        while bx < search_grid.width {
            let mut px = ax + bx + padding;
            let mut pywrap = y;
            while px >= grid.width && pywrap < endline {
                if !grid
                    .line(pywrap)
                    .flags
                    .contains(LineFlags::WRAPPED)
                {
                    break;
                }
                px -= grid.width;
                pywrap += 1;
            }
            if px < padding || px - padding >= grid.width {
                break;
            }
            let cell = window_copy_grid_cell(grid, px, pywrap);
            if cell
                .flags
                .contains(CellFlags::TAB)
            {
                padding += u32::from(
                    cell.character
                        .width()
                        - 1,
                );
            }
            if window_copy_search_compare(grid, px, pywrap, search_grid, bx, cis) == 0 {
                break;
            }
            bx += 1;
        }
        if bx == search_grid.width {
            *match_x = ax;
            return 1;
        }
        ax += 1;
    }
    0
}
fn window_copy_search_rl(
    grid: &Grid,
    search_grid: &Grid,
    match_x: &mut u32,
    y: u32,
    first: u32,
    last: u32,
    cis: i32,
) -> i32 {
    // Copy-mode -s can trim every visible blank line, leaving no final row.
    let endline = (grid.history_size + grid.height).wrapping_sub(1);
    let mut ax = last;
    while ax > first {
        let mut padding = 0;
        let mut bx = 0;
        while bx < search_grid.width {
            let mut px = ax - 1 + bx + padding;
            let mut pywrap = y;
            while px >= grid.width && pywrap < endline {
                if !grid
                    .line(pywrap)
                    .flags
                    .contains(LineFlags::WRAPPED)
                {
                    break;
                }
                px -= grid.width;
                pywrap += 1;
            }
            if px < padding || px - padding >= grid.width {
                break;
            }
            let cell = window_copy_grid_cell(grid, px, pywrap);
            if cell
                .flags
                .contains(CellFlags::TAB)
            {
                padding += u32::from(
                    cell.character
                        .width()
                        - 1,
                );
            }
            if window_copy_search_compare(grid, px, pywrap, search_grid, bx, cis) == 0 {
                break;
            }
            bx += 1;
        }
        if bx == search_grid.width {
            *match_x = ax - 1;
            return 1;
        }
        ax -= 1;
    }
    0
}
impl Grid {
    unsafe fn copy_search_left_to_right_regex(
        &self,
        match_x: *mut u_int,
        match_width: *mut u_int,
        row: u_int,
        first: u_int,
        last: u_int,
        regex: *mut regex_t,
    ) -> ::core::ffi::c_int {
        let mut eflags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
        let mut endline: u_int = 0;
        let mut foundx: u_int = 0;
        let mut foundy: u_int = 0;
        let mut len: u_int = 0;
        let mut pywrap: u_int = 0;
        let mut size: u_int = 1 as u_int;
        let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
        let mut regmatch: regmatch_t = regmatch_t {
            rm_so: 0,
            rm_eo: 0,
        };
        if first >= last {
            return 0 as ::core::ffi::c_int;
        }
        if first != 0 as u_int {
            eflags |= REG_NOTBOL;
        }
        buf = xmalloc(size as size_t) as *mut ::core::ffi::c_char;
        *buf.offset(0isize) = '\0' as ::core::ffi::c_char;
        buf = self.copy_stringify(row, first, self.width, buf, &raw mut size);
        len = self.width - first;
        // Copy-mode -s can trim every visible blank line, leaving no final row.
        endline = (self.history_size + self.height).wrapping_sub(1);
        pywrap = row;
        while !buf.is_null() && pywrap < endline && len < WINDOW_COPY_SEARCH_MAX_LINE as u_int {
            if !self
                .line(pywrap)
                .flags
                .contains(LineFlags::WRAPPED)
            {
                break;
            }
            pywrap += 1;
            buf = self.copy_stringify(pywrap, 0, self.width, buf, &raw mut size);
            len += self.width;
        }
        if regexec(regex, buf, 1 as size_t, &raw mut regmatch, eflags) == 0 as ::core::ffi::c_int
            && regmatch.rm_so != regmatch.rm_eo
        {
            foundx = first;
            foundy = row;
            self.copy_c_string_to_cell_position(
                len,
                &raw mut foundx,
                &raw mut foundy,
                buf.offset(regmatch.rm_so as isize),
            );
            if foundy == row && foundx < last {
                *match_x = foundx;
                len -= foundx - first;
                self.copy_c_string_to_cell_position(
                    len,
                    &raw mut foundx,
                    &raw mut foundy,
                    buf.offset(regmatch.rm_eo as isize),
                );
                *match_width = foundx;
                while foundy > row {
                    *match_width += self.width;
                    foundy -= 1;
                }
                *match_width -= *match_x;
                free(buf as *mut ::core::ffi::c_void);
                return 1 as ::core::ffi::c_int;
            }
        }
        free(buf as *mut ::core::ffi::c_void);
        *match_x = 0;
        *match_width = 0;
        return 0 as ::core::ffi::c_int;
    }
    unsafe fn copy_search_right_to_left_regex(
        &self,
        match_x: *mut u_int,
        match_width: *mut u_int,
        row: u_int,
        first: u_int,
        last: u_int,
        regex: *mut regex_t,
    ) -> ::core::ffi::c_int {
        let mut eflags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
        let mut endline: u_int = 0;
        let mut len: u_int = 0;
        let mut pywrap: u_int = 0;
        let mut size: u_int = 1 as u_int;
        let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
        if first != 0 as u_int {
            eflags |= REG_NOTBOL;
        }
        buf = xmalloc(size as size_t) as *mut ::core::ffi::c_char;
        *buf.offset(0isize) = '\0' as ::core::ffi::c_char;
        buf = self.copy_stringify(row, first, self.width, buf, &raw mut size);
        len = self.width - first;
        // Copy-mode -s can trim every visible blank line, leaving no final row.
        endline = (self.history_size + self.height).wrapping_sub(1);
        pywrap = row;
        while !buf.is_null() && pywrap < endline && len < WINDOW_COPY_SEARCH_MAX_LINE as u_int {
            if !self
                .line(pywrap)
                .flags
                .contains(LineFlags::WRAPPED)
            {
                break;
            }
            pywrap += 1;
            buf = self.copy_stringify(pywrap, 0, self.width, buf, &raw mut size);
            len += self.width;
        }
        if self.copy_last_regex_match(row, first, last, len, match_x, match_width, buf, regex, eflags) != 0 {
            free(buf as *mut ::core::ffi::c_void);
            return 1 as ::core::ffi::c_int;
        }
        free(buf as *mut ::core::ffi::c_void);
        *match_x = 0;
        *match_width = 0;
        return 0 as ::core::ffi::c_int;
    }
}
impl Line {
    unsafe fn copy_cell_text(
        &self,
        column: u32,
        size: *mut usize,
        allocated: *mut i32,
    ) -> *const ::core::ffi::c_char {
        if column >= self.stored_cell_count() {
            *size = 1;
            *allocated = 0;
            return b" \0".as_ptr() as *const ::core::ffi::c_char;
        }
        let gce = self.packed_cell(column);
        if gce
            .flags()
            .bits()
            & CellFlags::PADDING.bits()
            != 0
        {
            *size = 0;
            *allocated = 0;
            return ptr::null();
        }
        if gce
            .flags()
            .bits()
            & CellFlags::EXTENDED.bits()
            == 0
        {
            *size = 1;
            *allocated = 0;
            return gce.character() as *const u8 as *const ::core::ffi::c_char;
        }
        if gce
            .flags()
            .bits()
            & CellFlags::TAB.bits()
            != 0
        {
            *size = 1;
            *allocated = 0;
            return b"\t\0".as_ptr() as *const ::core::ffi::c_char;
        }
        let character = utf8_to_data(self.extended_character(gce));
        let decoded = &character;
        if decoded.len() == 0 {
            *size = 0;
            *allocated = 0;
            return ptr::null();
        }
        *size = decoded.len();
        *allocated = 1;
        let copy = xmalloc(decoded.len()) as *mut ::core::ffi::c_char;
        memcpy(copy as *mut ::core::ffi::c_void, decoded.as_ptr() as *const ::core::ffi::c_void, decoded.len());
        return copy;
    }
}
impl Grid {
    unsafe fn copy_last_regex_match(
        &self,
        row: u_int,
        first: u_int,
        last: u_int,
        mut len: u_int,
        match_x: *mut u_int,
        match_width: *mut u_int,
        buffer: *const ::core::ffi::c_char,
        regex: *const regex_t,
        flags: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int {
        let mut foundx: u_int = 0;
        let mut foundy: u_int = 0;
        let mut oldx: u_int = 0;
        let mut px: u_int = 0 as u_int;
        let mut savepx: u_int = 0;
        let mut savesx: u_int = 0 as u_int;
        let mut regmatch: regmatch_t = regmatch_t {
            rm_so: 0,
            rm_eo: 0,
        };
        foundx = first;
        foundy = row;
        oldx = first;
        while regexec(regex, buffer.offset(px as isize), 1 as size_t, &raw mut regmatch, flags)
            == 0 as ::core::ffi::c_int
        {
            if regmatch.rm_so == regmatch.rm_eo {
                break;
            }
            self.copy_c_string_to_cell_position(
                len,
                &raw mut foundx,
                &raw mut foundy,
                buffer
                    .offset(px as isize)
                    .offset(regmatch.rm_so as isize),
            );
            if foundy > row || foundx >= last {
                break;
            }
            len -= foundx - oldx;
            savepx = foundx;
            self.copy_c_string_to_cell_position(
                len,
                &raw mut foundx,
                &raw mut foundy,
                buffer
                    .offset(px as isize)
                    .offset(regmatch.rm_eo as isize),
            );
            if foundy > row || foundx >= last {
                *match_x = savepx;
                *match_width = foundx;
                while foundy > row {
                    *match_width += self.width;
                    foundy -= 1;
                }
                *match_width -= *match_x;
                return 1 as ::core::ffi::c_int;
            } else {
                savesx = foundx - savepx;
                len -= savesx;
                oldx = foundx;
            }
            px += regmatch.rm_eo as u32;
        }
        if savesx > 0 as u_int {
            *match_x = savepx;
            *match_width = savesx;
            return 1 as ::core::ffi::c_int;
        } else {
            *match_x = 0;
            *match_width = 0;
            return 0 as ::core::ffi::c_int;
        };
    }
    unsafe fn copy_stringify(
        &self,
        row: u_int,
        first: u_int,
        last: u_int,
        mut buffer: *mut ::core::ffi::c_char,
        size: *mut u_int,
    ) -> *mut ::core::ffi::c_char {
        let mut ax: u_int = 0;
        let mut bx: u_int = 0;
        let mut newsize: u_int = *size;
        let mut d: *const ::core::ffi::c_char = ptr::null();
        let mut bufsize: size_t = 1024 as size_t;
        let mut dlen: size_t = 0;
        let mut allocated: ::core::ffi::c_int = 0;
        while bufsize < newsize as size_t {
            bufsize *= 2;
        }
        buffer = xrealloc(buffer as *mut ::core::ffi::c_void, bufsize) as *mut ::core::ffi::c_char;
        let Some(line) = self.peek_line(row) else {
            *buffer.offset((*size - 1) as isize) = '\0' as ::core::ffi::c_char;
            return buffer;
        };
        bx = *size - 1;
        ax = first;
        while ax < last {
            d = line.copy_cell_text(ax, &raw mut dlen, &raw mut allocated);
            newsize += dlen as u32;
            while bufsize < newsize as size_t {
                bufsize *= 2;
                buffer = xrealloc(buffer as *mut ::core::ffi::c_void, bufsize) as *mut ::core::ffi::c_char;
            }
            if dlen == 1 as size_t {
                let c2rust_fresh0 = bx;
                bx += 1;
                *buffer.offset(c2rust_fresh0 as isize) = *d;
            } else if dlen != 0 as size_t {
                ptr::copy_nonoverlapping(d, buffer.offset(bx as isize), dlen);
                bx += dlen as u32;
            }
            if allocated != 0 {
                free(d as *mut ::core::ffi::c_void);
            }
            ax += 1;
        }
        *buffer.offset((newsize - 1) as isize) = '\0' as ::core::ffi::c_char;
        *size = newsize;
        return buffer;
    }
    unsafe fn copy_c_string_to_cell_position(
        &self,
        mut cell_count: u_int,
        x: *mut u_int,
        y: *mut u_int,
        text: *const ::core::ffi::c_char,
    ) {
        let mut cell: u_int = 0;
        let mut ccell: u_int = 0;
        let mut px: u_int = 0;
        let mut pywrap: u_int = 0;
        let mut pos: u_int = 0;
        let mut len: u_int = 0;
        let mut r#match: ::core::ffi::c_int = 0;
        let mut d: *const ::core::ffi::c_char = ptr::null();
        let mut dlen: size_t = 0;
        let mut cells: *mut CopyCellText = ptr::null_mut();
        cells = xreallocarray(NULL, cell_count as size_t, size_of::<CopyCellText>()) as *mut CopyCellText;
        cell = 0 as u_int;
        px = *x;
        pywrap = *y;
        let Some(mut line) = self.peek_line(pywrap) else {
            free(cells as *mut ::core::ffi::c_void);
            return;
        };
        while cell < cell_count {
            (*cells.offset(cell as isize)).d = line.copy_cell_text(
                px,
                &raw mut (*cells.offset(cell as isize)).dlen,
                &raw mut (*cells.offset(cell as isize)).allocated,
            );
            cell += 1;
            px += 1;
            if px != self.width {
                continue;
            }
            px = 0 as u_int;
            pywrap += 1;
            let Some(next_line) = self.peek_line(pywrap) else {
                break;
            };
            line = next_line;
        }
        cell_count = cell;
        cell = 0 as u_int;
        len = strlen(text) as u_int;
        while cell < cell_count {
            ccell = cell;
            pos = 0 as u_int;
            r#match = 1 as ::core::ffi::c_int;
            while ccell < cell_count {
                if *text.offset(pos as isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                    r#match = 0 as ::core::ffi::c_int;
                    break;
                } else {
                    d = (*cells.offset(ccell as isize)).d;
                    dlen = (*cells.offset(ccell as isize)).dlen;
                    if dlen == 1 as size_t {
                        if *text.offset(pos as isize) as ::core::ffi::c_int != *d as ::core::ffi::c_int {
                            r#match = 0 as ::core::ffi::c_int;
                            break;
                        } else {
                            pos += 1;
                        }
                    } else {
                        if dlen > (len - pos) as usize {
                            dlen = (len - pos) as usize;
                        }
                        if memcmp(
                            text.offset(pos as isize) as *const ::core::ffi::c_void,
                            d as *const ::core::ffi::c_void,
                            dlen,
                        ) != 0 as ::core::ffi::c_int
                        {
                            r#match = 0 as ::core::ffi::c_int;
                            break;
                        } else {
                            pos += dlen as u32;
                        }
                    }
                    ccell += 1;
                }
            }
            if r#match != 0 {
                break;
            }
            cell += 1;
        }
        px = *x + cell;
        pywrap = *y;
        while px >= self.width {
            px -= self.width;
            pywrap += 1;
        }
        *x = px;
        *y = pywrap;
        cell = 0 as u_int;
        while cell < cell_count {
            if (*cells.offset(cell as isize)).allocated != 0 {
                free((*cells.offset(cell as isize)).d as *mut ::core::ffi::c_void);
            }
            cell += 1;
        }
        free(cells as *mut ::core::ffi::c_void);
    }
}
fn window_copy_move_left(grid: &Grid, fx: &mut u_int, fy: &mut u_int, mut wrapflag: ::core::ffi::c_int) {
    if *fx == 0 as u_int {
        if *fy == 0 as u_int {
            if wrapflag != 0 {
                *fx = grid.width - 1;
                // Trimming blank backing rows can leave an empty grid.
                *fy = (grid.history_size + grid.height).wrapping_sub(1);
            }
            return;
        }
        *fx = grid.width - 1;
        *fy -= 1;
    } else {
        *fx -= 1;
    };
}
fn window_copy_move_right(grid: &Grid, fx: &mut u_int, fy: &mut u_int, mut wrapflag: ::core::ffi::c_int) {
    if *fx == grid.width - 1 {
        // Trimming blank backing rows can leave an empty grid.
        if *fy == (grid.history_size + grid.height).wrapping_sub(1) {
            if wrapflag != 0 {
                *fx = 0 as u_int;
                *fy = 0 as u_int;
            }
            return;
        }
        *fx = 0 as u_int;
        *fy += 1;
    } else {
        *fx += 1;
    };
}
fn window_copy_is_lowercase(text: &CStr) -> i32 {
    for &byte in text.to_bytes() {
        if byte != window_copy_lowercase_byte(byte) {
            return 0 as ::core::ffi::c_int;
        }
    }
    1
}
impl Grid {
    unsafe fn copy_search_backward_overlap(
        &self,
        regex: *mut regex_t,
        match_x: *mut u_int,
        match_width: *mut u_int,
        match_row: *mut u_int,
        end_line: u_int,
    ) {
        let mut endx: u_int = 0;
        let mut endy: u32;
        let mut oldendx: u_int = 0;
        let mut oldendy: u32;
        let mut px: u_int = 0;
        let mut py: u_int = 0;
        let mut sx: u_int = 0;
        let mut found: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
        oldendx = *match_x + *match_width;
        // A match on the first history row uses C's row-before-zero sentinel.
        oldendy = (*match_row).wrapping_sub(1);
        while oldendx >= self.width {
            oldendx -= self.width;
            oldendy = oldendy.wrapping_add(1);
        }
        endx = oldendx;
        endy = oldendy;
        px = *match_x;
        py = *match_row;
        while found != 0
            && px == 0 as u_int
            && py >= 2
            && py - 1 > end_line
            && self
                .line(py - 2)
                .flags
                .contains(LineFlags::WRAPPED)
            && endx == oldendx
            && endy == oldendy
        {
            py -= 1;
            found = self.copy_search_right_to_left_regex(&raw mut px, &raw mut sx, py - 1, 0, self.width, regex);
            if found != 0 {
                endx = px + sx;
                endy = py - 1;
                while endx >= self.width {
                    endx -= self.width;
                    endy += 1;
                }
                if endx == oldendx && endy == oldendy {
                    *match_x = px;
                    *match_row = py;
                }
            }
        }
    }
}
unsafe fn window_copy_search_jump(
    grid: &Grid,
    search_grid: &Grid,
    mut fx: u_int,
    mut fy: u_int,
    mut endline: u_int,
    mut cis: ::core::ffi::c_int,
    mut wrap: ::core::ffi::c_int,
    mut direction: ::core::ffi::c_int,
    regex: ::core::ffi::c_int,
) -> Option<(u32, u32)> {
    let mut i: u_int = 0;
    let mut px: u_int = 0;
    let mut sx: u_int = 0;
    let mut ssize: u_int = 1 as u_int;
    let mut found: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut cflags: ::core::ffi::c_int = REG_EXTENDED;
    let mut sbuf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut reg: regex_t = regex_t {
        buffer: ptr::null_mut(),
        allocated: 0,
        used: 0,
        syntax: 0,
        fastmap: ptr::null_mut(),
        translate: ptr::null_mut(),
        re_nsub: 0,
        can_be_null_regs_allocated_fastmap_accurate_no_sub_not_bol_not_eol_newline_anchor: [0; 1],
        c2rust_padding: [0; 7],
    };
    if regex != 0 {
        sbuf = xmalloc(ssize as size_t) as *mut ::core::ffi::c_char;
        *sbuf.offset(0isize) = '\0' as ::core::ffi::c_char;
        sbuf = search_grid.copy_stringify(0, 0, search_grid.width, sbuf, &raw mut ssize);
        if cis != 0 {
            cflags |= REG_ICASE;
        }
        if regcomp(&raw mut reg, sbuf, cflags) != 0 as ::core::ffi::c_int {
            free(sbuf as *mut ::core::ffi::c_void);
            return None;
        }
        free(sbuf as *mut ::core::ffi::c_void);
    }
    if direction != 0 {
        i = fy;
        while i <= endline {
            if regex != 0 {
                found = grid.copy_search_left_to_right_regex(
                    &raw mut px,
                    &raw mut sx,
                    i,
                    fx,
                    grid.width,
                    &raw mut reg,
                );
            } else {
                found = window_copy_search_lr(grid, search_grid, &mut px, i, fx, grid.width, cis);
            }
            if found != 0 {
                break;
            }
            fx = 0 as u_int;
            i += 1;
        }
    } else {
        i = fy + 1;
        while endline < i {
            if regex != 0 {
                found = grid.copy_search_right_to_left_regex(
                    &raw mut px,
                    &raw mut sx,
                    i - 1,
                    0 as u_int,
                    fx + 1,
                    &raw mut reg,
                );
                if found != 0 {
                    grid.copy_search_backward_overlap(
                        &raw mut reg,
                        &raw mut px,
                        &raw mut sx,
                        &raw mut i,
                        endline,
                    );
                }
            } else {
                found = window_copy_search_rl(grid, search_grid, &mut px, i - 1, 0, fx + 1, cis);
            }
            if found != 0 {
                i -= 1;
                break;
            } else {
                fx = grid.width - 1;
                i -= 1;
            }
        }
    }
    if regex != 0 {
        regfree(&raw mut reg);
    }
    if found != 0 {
        return Some((px, i));
    }
    if wrap != 0 {
        return window_copy_search_jump(
            grid,
            search_grid,
            if direction != 0 { 0 } else { grid.width - 1 },
            if direction != 0 {
                0 as u_int
            } else {
                // An empty trimmed backing grid has no final row.
                (grid.history_size + grid.height).wrapping_sub(1)
            },
            fy,
            cis,
            0 as ::core::ffi::c_int,
            direction,
            regex,
        );
    }
    None
}
unsafe fn window_copy_search_ctx(context: &mut ModeCtx<'_>, direction: i32, mut regex: i32) -> i32 {
    let pane_pointer = context.pane();
    let pane = &mut *pane_pointer;
    let state = context.state::<CopyModeState>();
    let search = {
        let data = state.borrow();
        BString::from(CStr::from_ptr(data.searchstr).to_bytes())
    };
    let search_c = build_c_string_or_fatal(|value| value.bytes(&search));
    if regex != 0
        && *search_c
            .as_ptr()
            .offset(strcspn(search_c.as_ptr(), c"^$*+()?[].\\".as_ptr()) as isize)
            == 0
    {
        regex = 0;
    }

    let visible_only = {
        let mut data = state.borrow_mut();
        data.searchdirection = direction;
        if data.timeout != 0 {
            return 0;
        }
        let same_search = match &pane.searchstr {
            Some(previous) => previous.as_slice() == search.as_slice(),
            None => false,
        };
        let visible_only = data.searchall == 0 && pane.searchregex == regex && same_search;
        if !visible_only {
            data.searchall = 0;
        }
        if !visible_only
            && !data
                .searchmark
                .is_null()
        {
            data.searchcount = -1;
            data.searchmore = 0;
            free(
                data.searchmark
                    .cast(),
            );
            data.searchmark = ptr::null_mut();
        }
        visible_only
    };
    pane.searchstr = Some(search.clone());
    pane.searchregex = regex;

    let search_width = screen_write_strlen(|out| out.c_str(search_c.as_ptr())) as u32;
    if search_width == 0 {
        return 0;
    }
    let mut search_screen = Screen::default();
    search_screen.init(search_width, 1, 0);
    let mut writer = ScreenWriter::start(&mut search_screen);
    screen_write_nputs(&mut writer, -1, &raw const grid_default_cell, |out| out.c_str(search_c.as_ptr()));
    writer.finish();

    let window = &*pane.window();
    let core = pane.model();
    let owner = window.option_owner();
    let wrap_search = option_number(core.state(), owner, b"wrap-search") != 0;
    let case_insensitive = window_copy_is_lowercase(search_c.as_c_str());
    let mode_keys = option_number(core.state(), owner, b"mode-keys") as i32;
    let (mut column, mut row, end_line, target) = {
        let data = state.borrow();
        let backing = &*data.backing;
        let grid = backing.grid();
        let mut column = data.cx;
        let mut row = grid.history_size - data.oy + data.cy;
        let end_line = if direction != 0 {
            if mode_keys == MODEKEY_VI {
                if data
                    .searchmark
                    .is_null()
                {
                    window_copy_move_right(grid, &mut column, &mut row, i32::from(wrap_search));
                } else {
                    data.move_after_search_mark(grid, &mut column, &mut row, wrap_search);
                }
            }
            (grid.history_size + grid.height).wrapping_sub(1)
        } else {
            window_copy_move_left(grid, &mut column, &mut row, i32::from(wrap_search));
            0
        };
        let target = window_copy_search_jump(
            grid,
            search_screen.grid(),
            column,
            row,
            end_line,
            case_insensitive,
            i32::from(wrap_search),
            direction,
            regex,
        );
        (column, row, end_line, target)
    };
    let Some((found_column, found_row)) = target else {
        window_copy_redraw_screen_ctx(context);
        search_screen.free();
        return 0;
    };
    window_copy_scroll_to_ctx(context, found_column, found_row, 1);
    if !window_copy_mode_is_current(context) {
        search_screen.free();
        return 1;
    }
    window_copy_search_marks_ctx(context, &raw mut search_screen, regex, i32::from(visible_only));
    if !window_copy_mode_is_current(context) {
        search_screen.free();
        return 1;
    }

    let overlap_target = {
        let data = state.borrow();
        let backing = &*data.backing;
        let grid = backing.grid();
        column = data.cx;
        row = grid.history_size - data.oy + data.cy;
        let current_mark = data.search_mark_index(grid, column, row);
        let overlapping = match current_mark {
            Some(index)
                if direction != 0
                    && index > 0
                    && !data
                        .searchmark
                        .is_null() =>
            {
                *data
                    .searchmark
                    .offset(index as isize)
                    == *data
                        .searchmark
                        .offset(index as isize - 1)
            }
            _ => false,
        };
        if overlapping {
            data.move_after_search_mark(grid, &mut column, &mut row, wrap_search);
            window_copy_search_jump(
                grid,
                search_screen.grid(),
                column,
                row,
                end_line,
                case_insensitive,
                i32::from(wrap_search),
                direction,
                regex,
            )
        } else {
            None
        }
    };
    if let Some((overlap_column, overlap_row)) = overlap_target {
        window_copy_scroll_to_ctx(context, overlap_column, overlap_row, 1);
        if !window_copy_mode_is_current(context) {
            search_screen.free();
            return 1;
        }
    }

    {
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        let grid = backing.grid();
        column = data.cx;
        row = grid.history_size - data.oy + data.cy;
        if direction != 0 && mode_keys == MODEKEY_EMACS {
            data.move_after_search_mark(grid, &mut column, &mut row, wrap_search);
            data.cx = column;
            // An overlapping mark can move the result above the scrolled view.
            data.cy = row.wrapping_sub(grid.history_size - data.oy);
        } else if direction == 0
            && let Some(start) = data.search_mark_index(grid, column, row)
        {
            while let Some(index) = data.search_mark_index(grid, column, row) {
                if data
                    .searchmark
                    .is_null()
                    || *data
                        .searchmark
                        .offset(index as isize)
                        != *data
                            .searchmark
                            .offset(start as isize)
                {
                    break;
                }
                data.cx = column;
                // Reverse mark traversal can move the result above the scrolled view.
                data.cy = row.wrapping_sub(grid.history_size - data.oy);
                if index == 0 {
                    break;
                }
                window_copy_move_left(grid, &mut column, &mut row, 0);
            }
        }
    }
    window_copy_redraw_screen_ctx(context);
    search_screen.free();
    1
}
fn window_copy_clip_width(mut width: u_int, mut b: u_int, mut sx: u_int, mut sy: u_int) -> u_int {
    let cells = sx * sy;
    width.min(cells - b)
}
unsafe fn window_copy_search_marks_ctx(
    context: &mut ModeCtx<'_>,
    search_screen: *mut Screen,
    regex: i32,
    visible_only: i32,
) -> i32 {
    let state = context.state::<CopyModeState>();
    let mut data = state.borrow_mut();
    window_copy_search_marks_state(&mut data, search_screen, regex, visible_only)
}

unsafe fn window_copy_search_marks_state(
    data: &mut CopyModeState,
    mut ssp: *mut Screen,
    regex: i32,
    visible_only: i32,
) -> i32 {
    let mut s: *mut Screen = (*data).backing;
    let mut ss: Screen = Screen::default();
    let mut ctx;
    let backing = &*s;
    let grid = backing.grid();
    let mut gc: Cell = Cell::default();
    let mut found: ::core::ffi::c_int = 0;
    let mut cis: ::core::ffi::c_int = 0;
    let mut stopped: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut cflags: ::core::ffi::c_int = REG_EXTENDED;
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut nfound: u32 = 0;
    let mut width: u_int = 0;
    let mut ssize: u_int = 1 as u_int;
    let mut start: u_int = 0;
    let mut end: u_int = 0;
    let mut sx: u_int = grid.width;
    let mut sy: u_int = grid.height;
    let mut sbuf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut reg: regex_t = regex_t {
        buffer: ptr::null_mut(),
        allocated: 0,
        used: 0,
        syntax: 0,
        fastmap: ptr::null_mut(),
        translate: ptr::null_mut(),
        re_nsub: 0,
        can_be_null_regs_allocated_fastmap_accurate_no_sub_not_bol_not_eol_newline_anchor: [0; 1],
        c2rust_padding: [0; 7],
    };
    let mut stop: u64 = 0;
    let mut tstart: u64 = 0;
    let mut t: u64 = 0;
    if ssp.is_null() {
        width = screen_write_strlen(|out| out.c_str((*data).searchstr)) as u_int;
        ss.init(width, 1 as u_int, 0 as u_int);
        ctx = ScreenWriter::start(&mut ss);
        screen_write_nputs(&mut ctx, -1 as ssize_t, &raw const grid_default_cell, |out| {
            out.c_str((*data).searchstr)
        });
        ctx.finish();
        ssp = &raw mut ss;
    } else {
        let search_screen = &*ssp;
        let search_grid = search_screen.grid();
        width = search_grid.width;
    }
    let search_screen = &*ssp;
    let search_grid = search_screen.grid();
    cis = window_copy_is_lowercase(CStr::from_ptr((*data).searchstr));
    if regex != 0 {
        sbuf = xmalloc(ssize as size_t) as *mut ::core::ffi::c_char;
        *sbuf.offset(0isize) = '\0' as ::core::ffi::c_char;
        let search_screen = &*ssp;
        let search_grid = search_screen.grid();
        sbuf = search_grid.copy_stringify(0, 0, search_grid.width, sbuf, &raw mut ssize);
        if cis != 0 {
            cflags |= REG_ICASE;
        }
        if regcomp(&raw mut reg, sbuf, cflags) != 0 as ::core::ffi::c_int {
            free(sbuf as *mut ::core::ffi::c_void);
            free((*data).searchmark as *mut ::core::ffi::c_void);
            (*data).searchmark = ptr::null_mut();
            return 0 as ::core::ffi::c_int;
        }
        free(sbuf as *mut ::core::ffi::c_void);
    }
    tstart = get_timer();
    if visible_only != 0 {
        (start, end) = (*data).visible_lines(grid);
    } else {
        start = 0 as u_int;
        end = grid.history_size + sy;
        stop = get_timer() + WINDOW_COPY_SEARCH_ALL_TIMEOUT as u64;
    }
    loop {
        free((*data).searchmark as *mut ::core::ffi::c_void);
        (*data).searchmark = xcalloc(sx as size_t, sy as size_t) as *mut u_char;
        (*data).searchgen = 1 as u_char;
        py = start;
        while py < end {
            px = 0 as u_int;
            loop {
                if regex != 0 {
                    found = grid.copy_search_left_to_right_regex(
                        &raw mut px,
                        &raw mut width,
                        py,
                        px,
                        sx,
                        &raw mut reg,
                    );
                    if found == 0 {
                        break;
                    }
                    if px == 0 && width == 0 {
                        gc = grid_default_cell;
                    } else {
                        gc = grid.cell(px + width - 1, py);
                    }
                    if gc
                        .character
                        .width() as ::core::ffi::c_int
                        > 2 as ::core::ffi::c_int
                    {
                        width += (gc
                            .character
                            .width() as ::core::ffi::c_int
                            - 1 as ::core::ffi::c_int) as u_int;
                    }
                } else {
                    let first = px;
                    found = window_copy_search_lr(grid, search_grid, &mut px, py, first, sx, cis);
                    if found == 0 {
                        break;
                    }
                }
                nfound += 1;
                px += (*data).mark_search_match(grid, px, py, width, regex != 0);
            }
            t = get_timer();
            // Wraps like C: a backwards realtime fallback jump expires the search deadline.
            if t.wrapping_sub(tstart) > WINDOW_COPY_SEARCH_TIMEOUT as u64 {
                (*data).timeout = 1 as ::core::ffi::c_int;
                break;
            } else if stop != 0 as uint64_t && t > stop {
                stopped = 1 as ::core::ffi::c_int;
                break;
            } else {
                py += 1;
            }
        }
        if (*data).timeout != 0 {
            (*data).searchcount = -1;
            (*data).searchmore = 0;
            free(
                (*data)
                    .searchmark
                    .cast(),
            );
            (*data).searchmark = ptr::null_mut();
            break;
        } else if stopped != 0 && stop != 0 as uint64_t {
            (start, end) = (*data).visible_lines(grid);
            stop = 0 as uint64_t;
        } else {
            if visible_only == 0 {
                if stopped != 0 {
                    if nfound > 1000 as u_int {
                        (*data).searchcount = 1000 as ::core::ffi::c_int;
                    } else if nfound > 100 as u_int {
                        (*data).searchcount = 100 as ::core::ffi::c_int;
                    } else if nfound > 10 as u_int {
                        (*data).searchcount = 10 as ::core::ffi::c_int;
                    } else {
                        (*data).searchcount = -1 as ::core::ffi::c_int;
                    }
                    (*data).searchmore = 1 as ::core::ffi::c_int;
                } else {
                    (*data).searchcount = nfound as i32;
                    (*data).searchmore = 0 as ::core::ffi::c_int;
                }
            }
            break;
        }
    }
    if ssp == &raw mut ss {
        ss.free();
    }
    if regex != 0 {
        regfree(&raw mut reg);
    }
    1
}
unsafe fn window_copy_clear_marks_ctx(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    let mut data = state.borrow_mut();
    data.searchcount = -1;
    data.searchmore = 0;
    free(
        data.searchmark
            .cast(),
    );
    data.searchmark = ptr::null_mut();
}
unsafe fn window_copy_goto_line_ctx(context: &mut ModeCtx<'_>, line_text: &BStr) {
    let pane = &*context.pane();
    let window = &*pane.window();
    let Ok(lineno) = strtonum(line_text, -1, INT_MAX.into()) else {
        return;
    };
    let mut lineno = lineno as i32;
    let state = context.state::<CopyModeState>();
    {
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        let history_size = backing
            .grid()
            .history_size;
        if data.line_numbers_are_absolute(
            pane.model()
                .state(),
            window.option_owner(),
        ) {
            let line = if lineno <= 0 {
                1
            } else if lineno as u32 > history_size + 1 {
                history_size + 1
            } else {
                lineno as u32
            };
            data.oy = history_size - (line - 1);
        } else {
            if lineno < 0 || lineno as u32 > history_size {
                lineno = history_size as i32;
            }
            data.oy = lineno as u32;
        }
    }
    window_copy_update_selection_ctx(context, 1, 0);
    window_copy_redraw_screen_ctx(context);
}
unsafe fn window_copy_update_style(
    render: &CopyRenderState<'_>,
    grid: &Grid,
    mode_keys: i32,
    column: u32,
    row: u32,
    cell: &mut Cell,
    styles: &CopyLineStyle,
) {
    let mut inv = false;
    let mut found = false;
    let cursor_row = grid.history_size - render.history_offset + render.cursor_y;
    if row == cursor_row {
        if styles
            .current_line
            .foreground
            != Colour::Default
        {
            cell.foreground = styles
                .current_line
                .foreground;
        }
        if styles
            .current_line
            .background
            != Colour::Default
        {
            cell.background = styles
                .current_line
                .background;
        }
        cell.attributes
            .insert(
                styles
                    .current_line
                    .attributes,
            );
    }
    if render.show_mark && row == render.mark_y {
        cell.attributes = styles
            .mark
            .attributes;
        if column == render.mark_x {
            inv = true;
        }
        if inv {
            cell.foreground = styles
                .mark
                .background;
            cell.background = styles
                .mark
                .foreground;
        } else {
            cell.foreground = styles
                .mark
                .foreground;
            cell.background = styles
                .mark
                .background;
        }
    }
    if render
        .search_marks
        .is_null()
    {
        return;
    }
    let Some(current) = render.search_mark_index(grid, column, row) else {
        return;
    };
    let mark = *render
        .search_marks
        .offset(current as isize) as u32;
    if mark == 0 {
        return;
    }
    if let Some(cursor_index) = render.search_mark_index(grid, render.cursor_x, cursor_row) {
        let mut cursor = cursor_index;
        if cursor != 0 && mode_keys == MODEKEY_EMACS && render.search_direction != 0 {
            if *render
                .search_marks
                .offset((cursor - 1) as isize) as u32
                == mark
            {
                cursor -= 1;
                found = true;
            }
        } else if *render
            .search_marks
            .offset(cursor as isize) as u32
            == mark
        {
            found = true;
        }
        if found {
            let (start, end) = render.search_match_bounds(grid, cursor);
            if current >= start && current <= end {
                cell.attributes = styles
                    .current_search_match
                    .attributes;
                if inv {
                    cell.foreground = styles
                        .current_search_match
                        .background;
                    cell.background = styles
                        .current_search_match
                        .foreground;
                } else {
                    cell.foreground = styles
                        .current_search_match
                        .foreground;
                    cell.background = styles
                        .current_search_match
                        .background;
                }
                return;
            }
        }
    }
    cell.attributes = styles
        .search_match
        .attributes;
    if inv {
        cell.foreground = styles
            .search_match
            .background;
        cell.background = styles
            .search_match
            .foreground;
    } else {
        cell.foreground = styles
            .search_match
            .foreground;
        cell.background = styles
            .search_match
            .background;
    }
}
unsafe fn window_copy_write_one(
    render: &CopyRenderState<'_>,
    styles: &CopyLineStyle,
    mode_keys: i32,
    writer: &mut ScreenWriter<'_>,
    visible_x: u32,
    visible_y: u32,
    backing_y: u32,
    width: u32,
) {
    let backing = render.backing;
    let grid = backing.grid();
    let mut gc: Cell = Cell::default();
    screen_write_cursormove(writer, Some(visible_x), Some(visible_y), false);
    for column in 0..width {
        gc = grid.cell(column, backing_y);
        if gc
            .character
            .width() as u32
            <= width - column
        {
            window_copy_update_style(render, grid, mode_keys, column, backing_y, &mut gc, styles);
            if gc
                .flags
                .contains(CellFlags::PADDING)
            {
                if writer
                    .screen
                    .cursor_y
                    == visible_y
                    && writer
                        .screen
                        .cursor_x
                        <= visible_x + column
                {
                    gc.flags
                        .remove(CellFlags::PADDING);
                    screen_write_cursormove(writer, Some(visible_x + column), Some(visible_y), false);
                    screen_write_putc(writer, &raw mut gc, b' ');
                }
            } else if gc
                .flags
                .contains(CellFlags::TAB)
            {
                let width = gc
                    .character
                    .width();
                gc.flags
                    .remove(CellFlags::TAB);
                for _ in 0..width {
                    screen_write_putc(writer, &raw mut gc, b' ');
                }
            } else {
                screen_write_cell(writer, &raw mut gc);
            }
        } else {
            screen_write_putc(writer, &raw const grid_default_cell, b' ');
        }
    }
}
fn window_copy_cursor_line_active(core: &CoreState, owner: OptionOwner) -> i32 {
    let style = option_string(core, owner, b"copy-mode-current-line-style");
    return (style.as_slice() != b"default") as i32;
}
pub unsafe fn window_copy_set_line_numbers(mut wp: *mut Pane, enabled: i32) {
    let descriptor = (*wp).current_mode_descriptor();
    if !matches!(descriptor, Some(descriptor) if ptr::eq(descriptor, &window_copy_mode)) {
        return;
    }
    window_copy_with_current_mode(wp, |context| window_copy_set_line_numbers_ctx(context, enabled, 0));
}

unsafe fn window_copy_set_line_numbers_ctx(context: &mut ModeCtx<'_>, enabled: i32, force: i32) {
    let pane = &*context.pane();
    let window = &*pane.window();
    let core = pane.model();
    let state = context.state::<CopyModeState>();
    let mut data = state.borrow_mut();
    let active = i32::from(data.line_numbers_active(core.state(), window.option_owner()));
    let line_numbers = if enabled == 0 {
        0
    } else if force != 0
        && option_number(core.state(), window.option_owner(), b"copy-mode-line-numbers")
            == i64::from(CopyLineNumberMode::WINDOW_COPY_LINE_NUMBERS_OFF.0)
    {
        2
    } else {
        1
    };
    if data.line_numbers == line_numbers && active == enabled {
        return;
    }
    data.line_numbers = line_numbers;
    drop(data);
    window_copy_redraw_screen_ctx(context);
}
pub unsafe fn window_copy_get_current_offset(mut wp: *mut Pane, offset: *mut u32, size: *mut u32) -> i32 {
    let Some((current_offset, history_size)) = window_copy_with_current_mode(wp, |context| {
        let state = context.state::<CopyModeState>();
        let data = state.borrow();
        let backing = &*data.backing;
        let history_size = backing
            .grid()
            .history_size;
        (history_size - data.oy, history_size)
    }) else {
        return 0;
    };
    *offset = current_offset;
    *size = history_size;
    1
}
unsafe fn window_copy_prepare_line(context: &mut ModeCtx<'_>, row: u32) -> CopyLineStyle {
    let pane_pointer = context.pane();
    let pane = &*pane_pointer;
    let window = &*pane.window();
    let core = pane.model();
    let state = context.state::<CopyModeState>();
    let line_number_width = {
        let data = state.borrow();
        let backing = &*data.backing;
        data.line_number_width(backing.grid(), core.state(), window.option_owner())
    };
    let mut styles = CopyLineStyle {
        position: Cell::default(),
        search_match: Cell::default(),
        current_search_match: Cell::default(),
        mark: Cell::default(),
        current_line: Cell::default(),
        line_number: Cell::default(),
        current_line_number: Cell::default(),
        position_text: None,
    };
    let mut format = FormatTree::new_with_defaults(
        core,
        None,
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
        pane_pointer,
    );
    let format_pointer = ptr::from_mut(&mut *format);
    let options = core
        .state()
        .options(window.option_owner());
    style_apply(
        &mut styles.position,
        options,
        b"copy-mode-position-style\0".as_ptr() as *const ::core::ffi::c_char,
        format_pointer,
    );
    styles
        .position
        .flags
        .insert(CellFlags::NO_PALETTE);
    style_apply(
        &mut styles.search_match,
        options,
        b"copy-mode-match-style\0".as_ptr() as *const ::core::ffi::c_char,
        format_pointer,
    );
    styles
        .search_match
        .flags
        .insert(CellFlags::NO_PALETTE);
    style_apply(
        &mut styles.current_search_match,
        options,
        b"copy-mode-current-match-style\0".as_ptr() as *const ::core::ffi::c_char,
        format_pointer,
    );
    styles
        .current_search_match
        .flags
        .insert(CellFlags::NO_PALETTE);
    style_apply(
        &mut styles.mark,
        options,
        b"copy-mode-mark-style\0".as_ptr() as *const ::core::ffi::c_char,
        format_pointer,
    );
    styles
        .mark
        .flags
        .insert(CellFlags::NO_PALETTE);
    style_apply(
        &mut styles.current_line,
        options,
        b"copy-mode-current-line-style\0".as_ptr() as *const ::core::ffi::c_char,
        format_pointer,
    );
    styles
        .current_line
        .flags
        .insert(CellFlags::NO_PALETTE);
    if line_number_width != 0 {
        style_apply(
            &mut styles.line_number,
            options,
            b"copy-mode-line-number-style\0".as_ptr() as *const ::core::ffi::c_char,
            format_pointer,
        );
        styles
            .line_number
            .flags
            .insert(CellFlags::NO_PALETTE);
        style_apply(
            &mut styles.current_line_number,
            options,
            b"copy-mode-current-line-number-style\0".as_ptr() as *const ::core::ffi::c_char,
            format_pointer,
        );
        styles
            .current_line_number
            .flags
            .insert(CellFlags::NO_PALETTE);
    }
    if window_copy_mode_is_current(context) {
        let show_position = {
            let data = state.borrow();
            row == 0
                && data
                    .screen
                    .scroll_upper
                    < data
                        .screen
                        .scroll_lower
                && data.hide_position == 0
        };
        if show_position {
            let value = option_string(core.state(), window.option_owner(), b"copy-mode-position-format");
            if !value.is_empty() {
                let expanded = format.expand(&value);
                if !expanded.is_empty() {
                    styles.position_text = Some(expanded);
                }
            }
        }
    }
    styles
}

unsafe fn window_copy_render_line(
    render: &CopyRenderState<'_>,
    styles: &CopyLineStyle,
    mode_keys: i32,
    writer: &mut ScreenWriter<'_>,
    row: u32,
) {
    let backing = &*render.backing;
    let grid = backing.grid();
    let history_size = grid.history_size;
    let content_width = if render.line_number_width >= render.screen_width {
        1
    } else if render.line_number_width != 0 {
        render.screen_width - render.line_number_width
    } else {
        render.screen_width
    };
    if render.line_number_width != 0 {
        let current = row == render.cursor_y;
        let absolute = history_size - render.history_offset + row + 1;
        let line_number = if render.line_number_mode
            == CopyLineNumberMode::WINDOW_COPY_LINE_NUMBERS_DEFAULT.0 as i32
        {
            if row < render.history_offset {
                render.history_offset - row
            } else {
                row - render.history_offset
            }
        } else if render.line_number_mode == CopyLineNumberMode::WINDOW_COPY_LINE_NUMBERS_ABSOLUTE.0 as i32
            || render.line_number_mode == CopyLineNumberMode::WINDOW_COPY_LINE_NUMBERS_HYBRID.0 as i32 && current
        {
            absolute
        } else if row > render.cursor_y {
            row - render.cursor_y
        } else {
            render.cursor_y - row
        };
        screen_write_cursormove(writer, Some(0), Some(row), false);
        let cell = if current {
            &styles.current_line_number
        } else {
            &styles.line_number
        };
        screen_write_nputs(
            writer,
            render.line_number_width as isize,
            ptr::from_ref(cell).cast_mut(),
            // The number is right-aligned in every column but the separating
            // space; `window_copy_line_number_width` never reports less than 4.
            |out| write!(out, "{line_number:>digits$} ", digits = render.line_number_width as usize - 1),
        );
    }
    window_copy_write_one(
        render,
        styles,
        mode_keys,
        writer,
        render.line_number_width,
        row,
        history_size - render.history_offset + row,
        content_width,
    );
    if let Some(position_text) = &styles.position_text {
        screen_write_cursormove(writer, Some(render.line_number_width), Some(0), false);
        format_draw(writer, &styles.position, content_width, position_text, None, false);
    }
    if row == render.cursor_y && render.cursor_x >= content_width {
        screen_write_cursormove(writer, Some(render.cursor_offset(render.cursor_x)), Some(row), false);
        screen_write_putc(writer, &raw const grid_default_cell, b'$');
    }
}

unsafe fn window_copy_write_line_ctx(context: &mut ModeCtx<'_>, writer: &mut ScreenWriter<'_>, row: u32) {
    screen_write_cursormove(writer, Some(0), Some(row), false);
    let styles = window_copy_prepare_line(context, row);
    if !window_copy_mode_is_current(context) {
        return;
    }
    let pane = &*context.pane();
    let window = &*pane.window();
    let core = pane.model();
    let owner = window.option_owner();
    let mode_keys = option_number(core.state(), owner, b"mode-keys") as i32;
    let state = context.state::<CopyModeState>();
    let render = {
        let data = state.borrow();
        let backing = &*data.backing;
        CopyRenderState::new(&data, backing, core.state(), owner)
    };
    window_copy_render_line(&render, &styles, mode_keys, writer, row);
}

unsafe fn window_copy_write_mode_line_ctx(
    context: &mut ModeCtx<'_>,
    mut writer_state: crate::terminal::screen_write::WriterState,
    row: u32,
) -> crate::terminal::screen_write::WriterState {
    let state = context.state::<CopyModeState>();
    {
        let mut data = state.borrow_mut();
        let mut writer = ScreenWriter::resume(&mut data.screen, writer_state);
        screen_write_cursormove(&mut writer, Some(0), Some(row), false);
        writer_state = writer.into_state();
    }
    let styles = window_copy_prepare_line(context, row);
    if !window_copy_mode_is_current(context) {
        return writer_state;
    }
    let pane = &*context.pane();
    let window = &*pane.window();
    let core = pane.model();
    let owner = window.option_owner();
    let mode_keys = option_number(core.state(), owner, b"mode-keys") as i32;
    let mut data = state.borrow_mut();
    let backing = &*data.backing;
    let render = CopyRenderState::new(&data, backing, core.state(), owner);
    let mut writer = ScreenWriter::resume(&mut data.screen, writer_state);
    window_copy_render_line(&render, &styles, mode_keys, &mut writer, row);
    writer.into_state()
}

unsafe fn window_copy_redraw_selection_ctx(context: &mut ModeCtx<'_>, old_y: u32) {
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let backing = &*data.backing;
    let new_y = data.cy;
    let start = old_y.min(new_y);
    let mut end = old_y.max(new_y);
    if data.selflag == CopySelectionUnit::SEL_WORD {
        let last_row = backing
            .grid()
            .height
            + data.oy
            - 1;
        if end < last_row {
            end += 1;
        }
    }
    drop(data);
    window_copy_redraw_lines_ctx(context, start, end - start + 1);
}

unsafe fn window_copy_redraw_lines_ctx(context: &mut ModeCtx<'_>, first_row: u32, row_count: u32) {
    let pane_pointer = context.pane();
    let pane = &*pane_pointer;
    let window = &*pane.window();
    let core = pane.model();
    let owner = window.option_owner();
    let mode_keys = option_number(core.state(), owner, b"mode-keys") as i32;
    let state = context.state::<CopyModeState>();
    let (cursor_x, cursor_y, draw_mode_screen) = {
        let data = state.borrow();
        let backing = &*data.backing;
        let render = CopyRenderState::new(&data, backing, core.state(), owner);
        (
            render.cursor_offset(render.cursor_x),
            render.cursor_y,
            render.line_number_width != 0 || window_pane_scrollbar_overlay_visible(pane_pointer) != 0,
        )
    };

    if draw_mode_screen {
        let mut writer_state = {
            let mut data = state.borrow_mut();
            ScreenWriter::start(&mut data.screen).into_state()
        };
        for row in first_row..first_row + row_count {
            {
                let mut data = state.borrow_mut();
                let mut writer = ScreenWriter::resume(&mut data.screen, writer_state);
                screen_write_cursormove(&mut writer, Some(0), Some(row), false);
                writer_state = writer.into_state();
            }
            let styles = window_copy_prepare_line(context, row);
            if !window_copy_mode_is_current(context) {
                return;
            }
            let mut data = state.borrow_mut();
            let backing = &*data.backing;
            let render = CopyRenderState::new(&data, backing, core.state(), owner);
            let mut writer = ScreenWriter::resume(&mut data.screen, writer_state);
            window_copy_render_line(&render, &styles, mode_keys, &mut writer, row);
            writer_state = writer.into_state();
        }
        let mut data = state.borrow_mut();
        let mut writer = ScreenWriter::resume(&mut data.screen, writer_state);
        screen_write_cursormove(&mut writer, Some(cursor_x), Some(cursor_y), false);
        writer.finish();
        (*pane_pointer)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW | crate::mux::window::PaneFlags::REDRAWSCROLLBAR);
        return;
    }

    let mut writer = ScreenWriter::start_pane(pane_pointer, &mut *pane.screen());
    for row in first_row..first_row + row_count {
        screen_write_cursormove(&mut writer, Some(0), Some(row), false);
        let styles = window_copy_prepare_line(context, row);
        if !window_copy_mode_is_current(context) {
            writer.finish();
            return;
        }
        let render = {
            let data = state.borrow();
            let backing = &*data.backing;
            CopyRenderState::new(&data, backing, core.state(), owner)
        };
        window_copy_render_line(&render, &styles, mode_keys, &mut writer, row);
    }
    screen_write_cursormove(&mut writer, Some(cursor_x), Some(cursor_y), false);
    writer.finish();
    window_pane_scrollbar_redraw(pane_pointer);
}
unsafe fn window_copy_redraw_screen_ctx(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    let height = state
        .borrow()
        .screen
        .grid()
        .height;
    window_copy_redraw_lines_ctx(context, 0, height);
}
unsafe fn window_copy_mode_style_changed(context: &mut ModeCtx<'_>, _args: ()) {
    let state = context.state::<CopyModeState>();
    if state
        .borrow()
        .screen
        .sel
        .is_some()
    {
        window_copy_set_selection_ctx(context, 0, 1);
    }
    window_copy_redraw_screen_ctx(context);
}
unsafe fn window_copy_update_cursor_ctx(context: &mut ModeCtx<'_>, mut cursor_x: u32, cursor_y: u32) {
    let pane_pointer = context.pane();
    let pane = &*pane_pointer;
    let window = &*pane.window();
    let core = pane.model();
    let owner = window.option_owner();
    let vi_mode_value: i64 = MODEKEY_VI.into();
    let vi_mode = option_number(core.state(), owner, b"mode-keys") == vi_mode_value;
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
        let backing = &*data.backing;
        let backing_grid = backing.grid();
        let screen_grid = data
            .screen
            .grid();
        let screen_width = screen_grid.width;
        if data.rectflag == 0 && cursor_y < screen_grid.height {
            let absolute_y = backing_grid.history_size - data.oy + cursor_y;
            cursor_x = cursor_x.min(data.cursor_limit(backing_grid, absolute_y, false, vi_mode));
        }
        let old_cursor_x = data.cx;
        let old_cursor_y = data.cy;
        data.cx = cursor_x;
        data.cy = cursor_y;
        let line_numbers_active = data.line_numbers_active(core.state(), owner);
        let line_number_width = data.line_number_width(backing_grid, core.state(), owner);
        let visible_cursor_x = data.cursor_offset(backing_grid, core.state(), owner, data.cx, screen_width);
        (
            old_cursor_x,
            old_cursor_y,
            screen_width,
            data.cx,
            data.cy,
            visible_cursor_x,
            line_numbers_active,
            line_number_width,
            data.screen
                .sel
                .is_some(),
            data.lineflag != CopyLineSelection::LINE_SEL_NONE,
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
        let mut writer = ScreenWriter::start_pane(pane_pointer, &mut *pane.screen());
        screen_write_cursormove(&mut writer, Some(visible_cursor_x), Some(new_cursor_y), false);
        writer.finish();
        return;
    }

    if old_cursor_y != new_cursor_y && window_copy_cursor_line_active(core.state(), owner) != 0 {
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
    let mut writer = ScreenWriter::start_pane(pane_pointer, &mut *pane.screen());
    screen_write_cursormove(&mut writer, Some(visible_cursor_x), Some(new_cursor_y), false);
    writer.finish();
}

unsafe fn window_copy_start_selection_ctx(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    {
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        data.start_selection(backing.grid());
    }
    window_copy_set_selection_ctx(context, 1, 0);
}

unsafe fn window_copy_update_selection_ctx(context: &mut ModeCtx<'_>, may_redraw: i32, no_reset: i32) -> i32 {
    let state = context.state::<CopyModeState>();
    let has_selection = {
        let data = state.borrow();
        data.screen
            .sel
            .is_some()
            || data.lineflag != CopyLineSelection::LINE_SEL_NONE
    };
    if !has_selection {
        return 0;
    }
    window_copy_set_selection_ctx(context, may_redraw, no_reset)
}

unsafe fn window_copy_update_selection_view_ctx(
    context: &mut ModeCtx<'_>,
    may_redraw: i32,
    no_reset: i32,
) -> i32 {
    let state = context.state::<CopyModeState>();
    let (dragging, endpoints) = {
        let data = state.borrow();
        (data.cursordrag != CopyCursorDrag::CURSORDRAG_NONE, (data.selx, data.sely, data.endselx, data.endsely))
    };
    if dragging {
        return window_copy_update_selection_ctx(context, may_redraw, no_reset);
    }
    let changed = window_copy_update_selection_ctx(context, may_redraw, 1);
    if !window_copy_mode_is_current(context) {
        return changed;
    }
    let mut data = state.borrow_mut();
    (data.selx, data.sely, data.endselx, data.endsely) = endpoints;
    changed
}

unsafe fn window_copy_set_selection_ctx(context: &mut ModeCtx<'_>, may_redraw: i32, no_reset: i32) -> i32 {
    let pane_pointer = context.pane();
    let pane = &*pane_pointer;
    let window = &*pane.window();
    let core = pane.model();
    let owner = window.option_owner();
    let state = context.state::<CopyModeState>();
    {
        let vi_mode_value: i64 = MODEKEY_VI.into();
        let vi_mode = option_number(core.state(), owner, b"mode-keys") == vi_mode_value;
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        data.synchronize_cursor(backing.grid(), vi_mode, no_reset != 0);
    }
    let (mut start_x, start_y, mut end_x, end_y) = {
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        let grid = backing.grid();
        let (start_position, start_x, start_y) = data.adjust_selection(&data.screen, grid, data.selx, data.sely);
        let (end_position, end_x, end_y) = data.adjust_selection(&data.screen, grid, data.endselx, data.endsely);
        if start_position == end_position
            && start_position != CopyRelativePosition::WINDOW_COPY_REL_POS_ON_SCREEN.0 as i32
        {
            if let Some(selection) = &mut data
                .screen
                .sel
            {
                selection.hidden = true;
            }
            return 0;
        }
        (start_x, start_y, end_x, end_y)
    };

    let mut cell = Cell::default();
    let mut format = FormatTree::new_with_defaults(
        core,
        None,
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
        pane_pointer,
    );
    style_apply(
        &mut cell,
        core.state()
            .options(window.option_owner()),
        b"copy-mode-selection-style\0"
            .as_ptr()
            .cast(),
        ptr::from_mut(&mut *format),
    );
    cell.flags
        .insert(CellFlags::NO_PALETTE);
    if !window_copy_mode_is_current(context) {
        return 0;
    }

    let redraw = {
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        let grid = backing.grid();
        let screen_width = data
            .screen
            .grid()
            .width;
        let mut clip_x = data.line_number_width(grid, core.state(), owner);
        if clip_x >= screen_width {
            clip_x = screen_width - 1;
        }
        if data.line_numbers_active(core.state(), owner) {
            start_x = data.cursor_offset(grid, core.state(), owner, start_x, screen_width);
            end_x = data.cursor_offset(grid, core.state(), owner, end_x, screen_width);
        }
        data.screen
            .sel = Some(Selection {
            hidden: false,
            rectangle: data.rectflag != 0,
            mode_keys: ModeKeys::from(data.modekeys),
            start_x,
            start_y,
            end_x,
            end_y,
            clip_x,
            cell,
        });
        if data.rectflag == 0 || may_redraw == 0 {
            None
        } else {
            let selection_y = if data.cursordrag == CopyCursorDrag::CURSORDRAG_ENDSEL {
                start_y
            } else {
                end_y
            };
            let first_y = selection_y.min(data.cy);
            Some((first_y, selection_y.max(data.cy) - first_y + 1))
        }
    };
    if let Some((first_y, line_count)) = redraw {
        window_copy_redraw_lines_ctx(context, first_y, line_count);
    }
    1
}

unsafe fn window_copy_dispatch<T>(
    pane: &Pane,
    mode_id: ModeId,
    callback: impl FnOnce(&mut ModeCtx<'_>) -> T,
) -> T {
    pane.model()
        .state()
        .with_mode(mode_id, callback)
        .expect("copy mode disappeared during dispatch")
}

unsafe fn window_copy_get_selection_state(
    pane_pointer: *mut Pane,
    data: &CopyModeState,
    len: *mut usize,
) -> *mut ::core::ffi::c_void {
    let backing = &*(*data).backing;
    let backing_grid = backing.grid();
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut off: usize = 0;
    let mut xx: u32 = 0;
    let mut yy: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut ex: u32 = 0;
    let mut ey: u32 = 0;
    let mut ey_last: u32 = 0;
    let mut firstsx: u32 = 0;
    let mut lastex: u32 = 0;
    let mut restex: u32 = 0;
    let mut restsx: u32 = 0;
    let mut selx: u32 = 0;
    let mut keys: i32 = 0;
    if (*data)
        .screen
        .sel
        .is_none()
        && (*data)
            .lineflag
            .0
            == CopyLineSelection::LINE_SEL_NONE.0
    {
        let Some(search_match) = (*data).search_match_at_cursor(backing_grid) else {
            *len = 0;
            return ptr::null_mut();
        };
        *len = search_match.len();
        buf = xmalloc(*len + 1).cast();
        memcpy(
            buf.cast(),
            search_match
                .as_ptr()
                .cast(),
            *len,
        );
        *buf.offset(*len as isize) = 0;
        return buf as *mut ::core::ffi::c_void;
    }
    buf = xmalloc(1) as *mut ::core::ffi::c_char;
    off = 0;
    *buf = '\0' as ::core::ffi::c_char;
    xx = (*data).endselx;
    yy = (*data).endsely;
    if yy < (*data).sely || yy == (*data).sely && xx < (*data).selx {
        sx = xx;
        sy = yy;
        ex = (*data).selx;
        ey = (*data).sely;
    } else {
        sx = (*data).selx;
        sy = (*data).sely;
        ex = xx;
        ey = yy;
    }
    ey_last = backing_grid.line_length(ey);
    if ex > ey_last {
        ex = ey_last;
    }
    let screen = &data.screen;
    let screen_grid = screen.grid();
    xx = screen_grid.width;
    // C narrows this option to int before comparing the key mode.
    let pane = &*pane_pointer;
    let window = &*pane.window();

    let core = pane.model();
    keys = option_number(core.state(), window.option_owner(), b"mode-keys") as i32;
    if (*data).rectflag != 0 {
        if (*data)
            .cursordrag
            .0
            == CopyCursorDrag::CURSORDRAG_ENDSEL.0
        {
            selx = (*data).selx;
        } else {
            selx = (*data).endselx;
        }
        if selx < (*data).cx {
            if keys == MODEKEY_EMACS {
                lastex = (*data).cx;
                restex = (*data).cx;
            } else {
                lastex = (*data).cx + 1;
                restex = (*data).cx + 1;
            }
            firstsx = selx;
            restsx = selx;
        } else {
            lastex = selx + 1;
            restex = selx + 1;
            firstsx = (*data).cx;
            restsx = (*data).cx;
        }
    } else {
        if keys == MODEKEY_EMACS {
            lastex = ex;
        } else {
            lastex = ex + 1;
        }
        restex = xx;
        firstsx = sx;
        restsx = 0;
    }
    for row in sy..=ey {
        window_copy_copy_line(
            backing_grid,
            &raw mut buf,
            &raw mut off,
            row,
            if row == sy { firstsx } else { restsx },
            if row == ey { lastex } else { restex },
        );
    }
    if off == 0 {
        free(buf as *mut ::core::ffi::c_void);
        *len = 0;
        return NULL;
    }
    if keys == MODEKEY_EMACS || lastex <= ey_last {
        if !backing
            .grid()
            .line(ey)
            .flags
            .contains(LineFlags::WRAPPED)
            || lastex != ey_last
        {
            off -= 1;
        }
    }
    *len = off;
    return buf as *mut ::core::ffi::c_void;
}
unsafe fn window_copy_copy_buffer_ctx(
    context: &mut ModeCtx<'_>,
    prefix: Option<&BStr>,
    buffer: *mut ::core::ffi::c_void,
    length: usize,
    set_paste: i32,
    set_clip: i32,
) {
    let pane_pointer = context.pane();
    let mut redraw = crate::mux::window::PaneFlags::empty();
    let pane = &*pane_pointer;
    let window = &*pane.window();
    let core = pane.model();
    let set_clipboard = option_number(core.state(), OptionOwner::Global, b"set-clipboard");
    if set_clip != 0 && set_clipboard != 0 {
        let line_numbers_active = {
            let state = context.state::<CopyModeState>();
            state
                .borrow()
                .line_numbers_active(core.state(), window.option_owner())
        };
        if line_numbers_active
            && (*pane_pointer)
                .flags
                .contains(crate::mux::window::PaneFlags::REDRAW)
        {
            redraw = crate::mux::window::PaneFlags::REDRAW;
            (*pane_pointer)
                .flags
                .remove(crate::mux::window::PaneFlags::REDRAW);
        }
        let mut writer = ScreenWriter::start_pane(pane_pointer, &mut *pane.screen());
        screen_write_setselection(
            &mut writer,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
            buffer.cast::<u8>(),
            // The clipboard API narrows the paste buffer length to u32 like C.
            length as u32,
        );
        writer.finish();
        (*pane_pointer)
            .flags
            .insert(redraw);
        events_fire(Notification::PaneSetClipboard(NotificationData::for_pane(&mut *pane_pointer)));
    }
    if set_paste != 0 {
        if let Some(prefix) = prefix {
            paste_add(
                core.state(),
                build_c_string_or_fatal(|value| value.bytes(prefix)).as_ptr(),
                buffer.cast(),
                length,
            );
        } else {
            paste_add(core.state(), ptr::null(), buffer.cast(), length);
        }
    } else {
        free(buffer);
    }
}
unsafe fn window_copy_pipe_run(
    context: &mut ModeCtx<'_>,
    session: *mut Session,
    command: Option<&BStr>,
    length: *mut usize,
) -> *mut ::core::ffi::c_void {
    let pane_pointer = context.pane();
    let buffer = {
        let state = context.state::<CopyModeState>();
        let data = state.borrow();
        window_copy_get_selection_state(pane_pointer, &data, length)
    };
    let command = match command {
        Some(command) if !command.is_empty() => BString::from(command),
        _ => {
            let pane = &*pane_pointer;
            let core = pane.model();
            option_string(core.state(), OptionOwner::Global, b"copy-command")
        }
    };
    if !command.is_empty() {
        // window_copy_get_selection returns NULL with *len == 0 when nothing is
        // selected; upstream still starts the job and writes nothing to it.
        let bytes = if buffer.is_null() {
            Vec::new()
        } else {
            ::core::slice::from_raw_parts(buffer.cast::<u8>(), *length).to_vec()
        };
        let session = if session.is_null() {
            None
        } else {
            session_add_ref(session, c"copy job".as_ptr());
            Some(CopyJobSession {
                model: (*session).model(),
                key: (*session)
                    .key
                    .expect("registered copy-mode session has no key"),
            })
        };
        let start = CopyJobStart {
            command,
            bytes,
            session,
        };
        let item = cmdq_get_callback(c"window_copy_job_start".as_ptr(), move |item, io| {
            window_copy_job_start(item, start, io)
        });
        let core = (*pane_pointer)
            .model()
            .state();
        core.append(ptr::null_mut(), item);
    }
    buffer
}

struct CopyJobStart {
    command: BString,
    bytes: Vec<u8>,
    session: Option<CopyJobSession>,
}

struct CopyJobSession {
    model: ModelHandle,
    key: SessionKey,
}

impl CopyJobSession {
    fn pointer(&self) -> *mut Session {
        // SAFETY: the session pin keeps this registry entry alive for the duration of the lookup.
        unsafe {
            self.model
                .with_registry(|registry| {
                    let session = registry
                        .session(self.key)
                        .expect("pinned copy-mode session disappeared");
                    ptr::from_ref(session).cast_mut()
                })
        }
    }
}

impl Drop for CopyJobSession {
    fn drop(&mut self) {
        // SAFETY: the pin keeps this registry entry alive until the matching release.
        let session = self.pointer();
        // SAFETY: this owned pin keeps the resolved session alive until it is released here.
        unsafe { session_remove_ref(session, c"copy job".as_ptr()) };
    }
}

unsafe fn window_copy_job_start(
    _item: QueueItemId,
    start: CopyJobStart,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let job = job_run(
        io,
        build_c_string_or_fatal(|value| value.bytes(&start.command)).as_ptr(),
        0,
        ptr::null_mut(),
        None,
        match &start.session {
            Some(session) => session.pointer(),
            None => ptr::null_mut(),
        },
        ptr::null(),
        JobCallbacks::default(),
        JOB_NOWAIT,
        -1,
        -1,
    );
    if let Some(job) = job {
        let _ = io
            .jobs
            .write(job, &start.bytes);
    }
    Ok(CmdFlow::Normal)
}
unsafe fn window_copy_copy_pipe(
    context: &mut ModeCtx<'_>,
    session: *mut Session,
    prefix: Option<&BStr>,
    command: Option<&BStr>,
    set_paste: i32,
    set_clip: i32,
) {
    let mut length = 0;
    let buffer = window_copy_pipe_run(context, session, command, &raw mut length);
    if !buffer.is_null() {
        window_copy_copy_buffer_ctx(context, prefix, buffer, length, set_paste, set_clip);
    }
}
unsafe fn window_copy_copy_selection(
    context: &mut ModeCtx<'_>,
    prefix: Option<&BStr>,
    set_paste: i32,
    set_clip: i32,
) {
    let pane = context.pane();
    let mut length = 0;
    let buffer = {
        let state = context.state::<CopyModeState>();
        let data = state.borrow();
        window_copy_get_selection_state(pane, &data, &raw mut length).cast::<::core::ffi::c_char>()
    };
    if !buffer.is_null() {
        window_copy_copy_buffer_ctx(context, prefix, buffer.cast(), length, set_paste, set_clip);
    }
}
unsafe fn window_copy_append_selection(context: &mut ModeCtx<'_>) {
    let pane_pointer = context.pane();
    let mut length = 0;
    let buffer = {
        let state = context.state::<CopyModeState>();
        let data = state.borrow();
        window_copy_get_selection_state(pane_pointer, &data, &raw mut length).cast::<::core::ffi::c_char>()
    };
    if buffer.is_null() {
        return;
    }
    let core = (*pane_pointer).model();
    let set_clipboard = option_number(core.state(), OptionOwner::Global, b"set-clipboard");
    if set_clipboard != 0 {
        let mut writer = ScreenWriter::start_pane(pane_pointer, &mut *(*pane_pointer).screen());
        screen_write_setselection(
            &mut writer,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
            buffer.cast::<u8>(),
            // The clipboard API narrows the paste buffer length to u32 like C.
            length as u32,
        );
        writer.finish();
        events_fire(Notification::PaneSetClipboard(NotificationData::for_pane(&mut *pane_pointer)));
    }
    let selection = std::slice::from_raw_parts(buffer.cast(), length);
    let top = paste_get_top(core.state());
    let mut combined = top
        .as_ref()
        .map_or_else(Vec::new, |buffer| {
            buffer
                .data()
                .to_vec()
        });
    combined.extend_from_slice(selection);
    free(buffer.cast());
    let name = top
        .as_ref()
        .map(|buffer| {
            buffer
                .name()
                .as_ref()
        });
    let _ = paste_set_bytes(core.state(), combined, name);
}
unsafe fn window_copy_copy_line(
    backing_grid: &Grid,
    mut buf: *mut *mut ::core::ffi::c_char,
    mut off: *mut usize,
    mut sy: u32,
    mut sx: u32,
    mut ex: u32,
) {
    let mut gc: Cell = Cell::default();
    let mut ud: Utf8Char = Utf8Char::EMPTY;
    let mut xx: u32 = 0;
    let mut wrapped = false;
    if sx > ex {
        return;
    }
    let line = backing_grid.line(sy);
    if line
        .flags
        .contains(LineFlags::WRAPPED)
        && line.stored_cell_count() <= backing_grid.width
    {
        wrapped = true;
    }
    if wrapped {
        xx = line.stored_cell_count();
    } else {
        xx = backing_grid.line_length(sy);
    }
    if ex > xx {
        ex = xx;
    }
    if sx > xx {
        sx = xx;
    }
    if sx < ex {
        for column in sx..ex {
            gc = backing_grid.cell(column, sy);
            if !gc
                .flags
                .contains(CellFlags::PADDING)
            {
                if gc
                    .flags
                    .contains(CellFlags::TAB)
                {
                    ud = Utf8Char::from_byte(b'\t');
                } else {
                    ud.copy_from(&gc.character);
                }
                if ud.len() == 1
                    && gc
                        .attributes
                        .contains(CellAttributes::CHARSET)
                {
                    if let Some(drawn) = tty_acs_get(ptr::null_mut(), ud.first_byte())
                        && drawn.len() <= size_of::<[u8; 32]>()
                    {
                        ud.set_bytes(drawn);
                    }
                }
                let next_offset = *off + ud.len();
                *buf = xrealloc(*buf as *mut ::core::ffi::c_void, next_offset) as *mut ::core::ffi::c_char;
                memcpy(
                    (*buf).offset(*off as isize) as *mut ::core::ffi::c_void,
                    ud.as_ptr() as *const ::core::ffi::c_void,
                    ud.len(),
                );
                *off = next_offset;
            }
        }
    }
    if !wrapped || ex != xx {
        let next_offset = *off + 1;
        *buf = xrealloc(*buf as *mut ::core::ffi::c_void, next_offset) as *mut ::core::ffi::c_char;
        *(*buf).offset(*off as isize) = '\n' as ::core::ffi::c_char;
        *off = next_offset;
    }
}
unsafe fn window_copy_clear_selection_ctx(context: &mut ModeCtx<'_>) {
    let pane = &*context.pane();
    let window = &*pane.window();
    let vi_mode_value: i64 = MODEKEY_VI.into();
    let vi_mode = option_number(
        pane.model()
            .state(),
        window.option_owner(),
        b"mode-keys",
    ) == vi_mode_value;
    let state = context.state::<CopyModeState>();
    let cursor = {
        let mut data = state.borrow_mut();
        data.screen
            .sel = None;
        data.cursordrag = CopyCursorDrag::CURSORDRAG_NONE;
        data.lineflag = CopyLineSelection::LINE_SEL_NONE;
        data.selflag = CopySelectionUnit::SEL_CHAR;
        let backing = &*data.backing;
        let grid = backing.grid();
        let absolute_y = grid.history_size - data.oy + data.cy;
        let cursor_limit = data.cursor_limit(grid, absolute_y, data.rectflag != 0, vi_mode);
        (data.cx > cursor_limit).then_some((cursor_limit, data.cy))
    };
    if let Some((cursor_x, cursor_y)) = cursor {
        window_copy_update_cursor_ctx(context, cursor_x, cursor_y);
    }
}
unsafe fn window_copy_cursor_start_of_line(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let backing = &*data.backing;
    let grid = backing.grid();
    let mut reader = GridReader::new(grid, data.cx, data.visible_row(grid, data.cy));
    reader.cursor_start_of_line(true);
    let (x, y) = reader.cursor();
    let (history_size, scroll, old_y) = (grid.history_size, data.oy, data.cy);
    drop(data);
    window_copy_acquire_cursor_up(context, history_size, scroll, old_y, x, y);
}
unsafe fn window_copy_cursor_back_to_indentation(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let backing = &*data.backing;
    let grid = backing.grid();
    let mut reader = GridReader::new(grid, data.cx, data.visible_row(grid, data.cy));
    reader.cursor_back_to_indentation();
    let (x, y) = reader.cursor();
    let (history_size, scroll, old_y) = (grid.history_size, data.oy, data.cy);
    drop(data);
    window_copy_acquire_cursor_up(context, history_size, scroll, old_y, x, y);
}
unsafe fn window_copy_cursor_end_of_line(context: &mut ModeCtx<'_>) {
    let pane = &*context.pane();
    let window = &*pane.window();
    let vi_mode_value: i64 = MODEKEY_VI.into();
    let vi_mode = option_number(
        pane.model()
            .state(),
        window.option_owner(),
        b"mode-keys",
    ) == vi_mode_value;
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let backing = &*data.backing;
    let grid = backing.grid();
    let rectangle_selection = data
        .screen
        .sel
        .is_some()
        && data.rectflag != 0;
    let mut reader = GridReader::new(grid, data.cx, data.visible_row(grid, data.cy));
    reader.cursor_end_of_line(true, rectangle_selection);
    let (mut x, y) = reader.cursor();
    if !rectangle_selection {
        x = data.cursor_limit(grid, y, false, vi_mode);
    }
    let (history_size, height, scroll, old_y) = (grid.history_size, grid.height, data.oy, data.cy);
    drop(data);
    window_copy_acquire_cursor_down(context, history_size, height, scroll, old_y, x, y, 0);
}
unsafe fn window_copy_other_end(context: &mut ModeCtx<'_>) {
    let pane = &*context.pane();
    let window = &*pane.window();
    let vi_mode_value: i64 = MODEKEY_VI.into();
    let vi_mode = option_number(
        pane.model()
            .state(),
        window.option_owner(),
        b"mode-keys",
    ) == vi_mode_value;
    let state = context.state::<CopyModeState>();
    {
        let mut data = state.borrow_mut();
        if data
            .screen
            .sel
            .is_none()
            && data.lineflag == CopyLineSelection::LINE_SEL_NONE
        {
            return;
        }
        if data.lineflag == CopyLineSelection::LINE_SEL_LEFT_RIGHT {
            data.lineflag = CopyLineSelection::LINE_SEL_RIGHT_LEFT;
        } else if data.lineflag == CopyLineSelection::LINE_SEL_RIGHT_LEFT {
            data.lineflag = CopyLineSelection::LINE_SEL_LEFT_RIGHT;
        }
        data.cursordrag = match data.cursordrag {
            CopyCursorDrag::CURSORDRAG_NONE | CopyCursorDrag::CURSORDRAG_SEL => {
                CopyCursorDrag::CURSORDRAG_ENDSEL
            }
            CopyCursorDrag::CURSORDRAG_ENDSEL => CopyCursorDrag::CURSORDRAG_SEL,
            other => other,
        };
        let (selection_x, selection_y) = if data.cursordrag == CopyCursorDrag::CURSORDRAG_SEL {
            (data.selx, data.sely)
        } else {
            (data.endselx, data.endsely)
        };
        data.cx = selection_x;
        let backing = &*data.backing;
        let grid = backing.grid();
        let history_size = grid.history_size;
        let screen_height = data
            .screen
            .grid()
            .height;
        if selection_y < history_size - data.oy {
            data.oy = history_size - selection_y;
            data.cy = 0;
        } else if selection_y > history_size - data.oy + screen_height {
            // A selection endpoint retained after history trimming can lie beyond the new grid end.
            data.oy = (history_size + screen_height - 1).wrapping_sub(selection_y);
            data.cy = screen_height - 1;
        } else {
            data.cy = selection_y - (history_size - data.oy);
        }
        let absolute_y = grid.history_size - data.oy + data.cy;
        let cursor_limit = data.cursor_limit(grid, absolute_y, data.rectflag != 0, vi_mode);
        if data.cx > cursor_limit {
            data.cx = cursor_limit;
        }
    }
    window_copy_update_selection_ctx(context, 1, 1);
    window_copy_redraw_screen_ctx(context);
}
unsafe fn window_copy_cursor_left(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let backing = &*data.backing;
    let grid = backing.grid();
    let mut reader = GridReader::new(grid, data.cx, data.visible_row(grid, data.cy));
    reader.cursor_left(true);
    let (x, y) = reader.cursor();
    let (history_size, scroll, old_y) = (grid.history_size, data.oy, data.cy);
    drop(data);
    window_copy_acquire_cursor_up(context, history_size, scroll, old_y, x, y);
}
unsafe fn window_copy_cursor_right(context: &mut ModeCtx<'_>, all: i32) {
    let pane = context.pane();
    let pane_ref = &*pane;
    let window = &*pane_ref.window();

    let core = pane_ref.model();
    let one_more = option_number(core.state(), window.option_owner(), b"mode-keys") != i64::from(MODEKEY_VI);
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let backing = &*data.backing;
    let grid = backing.grid();
    let mut reader = GridReader::new(grid, data.cx, data.visible_row(grid, data.cy));
    reader.cursor_right(true, all != 0, one_more);
    let (x, y) = reader.cursor();
    let (history_size, height, scroll, old_y) = (grid.history_size, grid.height, data.oy, data.cy);
    drop(data);
    window_copy_acquire_cursor_down(context, history_size, height, scroll, old_y, x, y, 0);
}

unsafe fn window_copy_cursor_vertical(context: &mut ModeCtx<'_>, upward: bool, scroll_only: bool) {
    let pane = &*context.pane();
    let window = &*pane.window();
    let core = pane.model();
    let owner = window.option_owner();
    let vi_mode = option_number(core.state(), owner, b"mode-keys") == i64::from(MODEKEY_VI);
    let state = context.state::<CopyModeState>();
    let (no_rectangle_selection, screen_height, swap_end) = {
        let mut data = state.borrow_mut();
        let no_rectangle_selection = data
            .screen
            .sel
            .is_none()
            || data.rectflag == 0;
        let backing = &*data.backing;
        let grid = backing.grid();
        let absolute_y = grid.history_size - data.oy + data.cy;
        let line_length = grid.line_length(absolute_y);
        if no_rectangle_selection && data.cx != line_length {
            data.lastcx = data.cx;
            data.lastsx = line_length;
        }
        let swap_end = if upward {
            data.lineflag == CopyLineSelection::LINE_SEL_LEFT_RIGHT && absolute_y == data.sely
        } else {
            data.lineflag == CopyLineSelection::LINE_SEL_RIGHT_LEFT && absolute_y == data.endsely
        };
        (
            no_rectangle_selection,
            data.screen
                .grid()
                .height,
            swap_end,
        )
    };
    if swap_end {
        window_copy_other_end(context);
    }

    if scroll_only && vi_mode {
        let cursor = {
            let data = state.borrow();
            if upward && data.cy < screen_height - 1 {
                Some((data.cx, data.cy + 1))
            } else if !upward && data.cy > 0 {
                Some((data.cx, data.cy - 1))
            } else {
                None
            }
        };
        if let Some((cursor_x, cursor_y)) = cursor {
            window_copy_update_cursor_ctx(context, cursor_x, cursor_y);
        }
    }

    let at_edge = {
        let data = state.borrow();
        if upward {
            data.cy == 0
        } else {
            data.cy == screen_height - 1
        }
    };
    if scroll_only || at_edge {
        if no_rectangle_selection {
            let last_cursor_x = state
                .borrow()
                .lastcx;
            state
                .borrow_mut()
                .cx = last_cursor_x;
        }
        if upward {
            window_copy_scroll_lines(context, false, 1);
        } else {
            window_copy_scroll_lines(context, true, 1);
        }
        if scroll_only {
            let cursor_y = state
                .borrow()
                .cy;
            if upward {
                let count = if cursor_y == screen_height - 1 { 1 } else { 2 };
                window_copy_redraw_lines_ctx(context, cursor_y, count);
            } else if cursor_y > 0 {
                window_copy_redraw_lines_ctx(context, cursor_y - 1, 2);
            }
        }
    } else {
        let (cursor_x, cursor_y) = {
            let data = state.borrow();
            let cursor_x = if no_rectangle_selection { data.lastcx } else { data.cx };
            let cursor_y = if upward { data.cy - 1 } else { data.cy + 1 };
            (cursor_x, cursor_y)
        };
        window_copy_update_cursor_ctx(context, cursor_x, cursor_y);
        if window_copy_update_selection_ctx(context, 1, 0) != 0 {
            let cursor_y = state
                .borrow()
                .cy;
            if upward {
                let count = if cursor_y == screen_height - 1 { 1 } else { 2 };
                window_copy_redraw_lines_ctx(context, cursor_y, count);
            } else {
                window_copy_redraw_lines_ctx(context, cursor_y - 1, 2);
            }
        }
    }

    if no_rectangle_selection {
        let correction = {
            let data = state.borrow();
            let backing = &*data.backing;
            let grid = backing.grid();
            let line_length = grid.line_length(grid.history_size - data.oy + data.cy);
            (data.cx >= data.lastsx && data.cx != line_length || data.cx > line_length)
                .then_some((line_length, data.cy))
        };
        if let Some((cursor_x, cursor_y)) = correction {
            window_copy_update_cursor_ctx(context, cursor_x, cursor_y);
            if window_copy_update_selection_ctx(context, 1, 0) != 0 {
                let cursor_y = state
                    .borrow()
                    .cy;
                window_copy_redraw_lines_ctx(context, cursor_y, 1);
            }
        }
    }
    let line_selection_cursor = {
        let data = state.borrow();
        let backing = &*data.backing;
        let grid = backing.grid();
        if data.lineflag == CopyLineSelection::LINE_SEL_LEFT_RIGHT {
            let absolute_y = grid.history_size - data.oy + data.cy;
            let cursor_x = if data.rectflag != 0 {
                grid.width
            } else {
                grid.line_length(absolute_y)
            };
            Some((cursor_x, data.cy))
        } else if data.lineflag == CopyLineSelection::LINE_SEL_RIGHT_LEFT {
            Some((0, data.cy))
        } else {
            None
        }
    };
    if let Some((cursor_x, cursor_y)) = line_selection_cursor {
        window_copy_update_cursor_ctx(context, cursor_x, cursor_y);
        if window_copy_update_selection_ctx(context, 1, 0) != 0 {
            let cursor_y = state
                .borrow()
                .cy;
            window_copy_redraw_lines_ctx(context, cursor_y, 1);
        }
    }
}
unsafe fn window_copy_cursor_jump(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let backing = &*data.backing;
    let grid = backing.grid();
    let mut reader = GridReader::new(grid, data.cx + 1, data.visible_row(grid, data.cy));
    let target = if reader.cursor_jump(&*data.jumpchar) {
        let (x, y) = reader.cursor();
        Some((grid.history_size, grid.height, data.oy, data.cy, x, y))
    } else {
        None
    };
    drop(data);
    if let Some((history_size, height, scroll, old_y, x, y)) = target {
        window_copy_acquire_cursor_down(context, history_size, height, scroll, old_y, x, y, 0);
    }
}
unsafe fn window_copy_cursor_jump_back(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let backing = &*data.backing;
    let grid = backing.grid();
    let mut reader = GridReader::new(grid, data.cx, data.visible_row(grid, data.cy));
    reader.cursor_left(false);
    let target = if reader.cursor_jump_back(&*data.jumpchar) {
        let (x, y) = reader.cursor();
        Some((grid.history_size, data.oy, data.cy, x, y))
    } else {
        None
    };
    drop(data);
    if let Some((history_size, scroll, old_y, x, y)) = target {
        window_copy_acquire_cursor_up(context, history_size, scroll, old_y, x, y);
    }
}
unsafe fn window_copy_cursor_jump_to(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let backing = &*data.backing;
    let grid = backing.grid();
    let mut reader = GridReader::new(grid, data.cx + 2, data.visible_row(grid, data.cy));
    let target = if reader.cursor_jump(&*data.jumpchar) {
        reader.cursor_left(true);
        let (x, y) = reader.cursor();
        Some((grid.history_size, grid.height, data.oy, data.cy, x, y))
    } else {
        None
    };
    drop(data);
    if let Some((history_size, height, scroll, old_y, x, y)) = target {
        window_copy_acquire_cursor_down(context, history_size, height, scroll, old_y, x, y, 0);
    }
}
unsafe fn window_copy_cursor_jump_to_back(context: &mut ModeCtx<'_>) {
    let pane = &*context.pane();
    let window = &*pane.window();
    let core = pane.model();
    let one_more = option_number(core.state(), window.option_owner(), b"mode-keys") != i64::from(MODEKEY_VI);
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let backing = &*data.backing;
    let grid = backing.grid();
    let mut reader = GridReader::new(grid, data.cx, data.visible_row(grid, data.cy));
    reader.cursor_left(false);
    reader.cursor_left(false);
    let target = if reader.cursor_jump_back(&*data.jumpchar) {
        reader.cursor_right(true, false, one_more);
        let (x, y) = reader.cursor();
        Some((grid.history_size, data.oy, data.cy, x, y))
    } else {
        None
    };
    drop(data);
    if let Some((history_size, scroll, old_y, x, y)) = target {
        window_copy_acquire_cursor_up(context, history_size, scroll, old_y, x, y);
    }
}
unsafe fn window_copy_cursor_next_word(context: &mut ModeCtx<'_>, separators: &BStr) {
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let backing = &*data.backing;
    let grid = backing.grid();
    let mut reader = GridReader::new(grid, data.cx, data.visible_row(grid, data.cy));
    reader.cursor_next_word(separators);
    let (x, y) = reader.cursor();
    let (history_size, height, scroll, old_y) = (grid.history_size, grid.height, data.oy, data.cy);
    drop(data);
    window_copy_acquire_cursor_down(context, history_size, height, scroll, old_y, x, y, 0);
}
unsafe fn window_copy_cursor_next_word_end(context: &mut ModeCtx<'_>, separators: &BStr, no_reset: i32) {
    let pane = &*context.pane();
    let window = &*pane.window();
    let core = pane.model();
    let vi_mode = option_number(core.state(), window.option_owner(), b"mode-keys") == i64::from(MODEKEY_VI);
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let backing = &*data.backing;
    let grid = backing.grid();
    let mut reader = GridReader::new(grid, data.cx, data.visible_row(grid, data.cy));
    if vi_mode {
        if reader.in_set(GridReader::WHITESPACE) == 0 {
            reader.cursor_right(false, false, false);
        }
        reader.cursor_next_word_end(separators);
        reader.cursor_left(true);
    } else {
        reader.cursor_next_word_end(separators);
    }
    let (x, y) = reader.cursor();
    let (history_size, height, scroll, old_y) = (grid.history_size, grid.height, data.oy, data.cy);
    drop(data);
    window_copy_acquire_cursor_down(context, history_size, height, scroll, old_y, x, y, no_reset);
}
unsafe fn window_copy_cursor_previous_word(context: &mut ModeCtx<'_>, separators: &BStr, already: i32) {
    let pane = &*context.pane();
    let window = &*pane.window();
    let core = pane.model();
    let stop_at_end_of_line =
        option_number(core.state(), window.option_owner(), b"mode-keys") == i64::from(MODEKEY_EMACS);
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let backing = &*data.backing;
    let grid = backing.grid();
    let mut reader = GridReader::new(grid, data.cx, data.visible_row(grid, data.cy));
    reader.cursor_previous_word(separators, already != 0, stop_at_end_of_line);
    let (x, y) = reader.cursor();
    let (history_size, scroll, old_y) = (grid.history_size, data.oy, data.cy);
    drop(data);
    window_copy_acquire_cursor_up(context, history_size, scroll, old_y, x, y);
}
unsafe fn window_copy_cursor_prompt(context: &mut ModeCtx<'_>, direction: i32, start_output: i32) {
    let line_flag = if start_output != 0 {
        LineFlags::START_OUTPUT
    } else {
        LineFlags::START_PROMPT
    };
    let state = context.state::<CopyModeState>();
    {
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        let grid = backing.grid();
        let line = data.visible_row(grid, data.cy);
        let matched_line = if direction == 0 {
            (0..line)
                .rev()
                .find(|&row| {
                    grid.line(row)
                        .flags
                        .contains(line_flag)
                })
        } else {
            // Copy-mode -s can trim every visible blank line, leaving no final row.
            let last_row = (grid.history_size + grid.height).wrapping_sub(1);
            if line >= last_row {
                return;
            }
            (line + 1..=last_row).find(|&row| {
                grid.line(row)
                    .flags
                    .contains(line_flag)
            })
        };
        let Some(line) = matched_line else {
            return;
        };
        data.cx = 0;
        if line > grid.history_size {
            data.cy = line - grid.history_size;
            data.oy = 0;
        } else {
            data.cy = 0;
            data.oy = grid.history_size - line;
        }
    }
    window_copy_update_selection_ctx(context, 1, 0);
    window_copy_redraw_screen_ctx(context);
}

unsafe fn window_copy_scroll_lines(context: &mut ModeCtx<'_>, delete_lines: bool, count: u32) {
    let pane_pointer = context.pane();
    let pane = &*pane_pointer;
    let window = &*pane.window();
    let core = pane.model();
    let owner = window.option_owner();
    let state = context.state::<CopyModeState>();
    let (count, screen_height, search_regex) = {
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        let history_size = backing
            .grid()
            .history_size;
        let count = if delete_lines {
            count.min(data.oy)
        } else {
            if count > history_size {
                return;
            }
            count.min(history_size - data.oy)
        };
        if count == 0 {
            return;
        }
        if delete_lines {
            data.oy -= count;
        } else {
            data.oy += count;
        }
        let search_regex = (!data
            .searchmark
            .is_null()
            && data.timeout == 0)
            .then_some(data.searchregex);
        (
            count,
            data.screen
                .grid()
                .height,
            search_regex,
        )
    };
    window_pane_scrollbar_show(pane_pointer, 1);
    if let Some(search_regex) = search_regex {
        window_copy_search_marks_ctx(context, ptr::null_mut(), search_regex, 1);
        if !window_copy_mode_is_current(context) {
            return;
        }
    }
    window_copy_update_selection_view_ctx(context, 0, 0);

    let (cursor_x, cursor_y, selection_active, line_numbers_active, line_number_mode) = {
        let data = state.borrow();
        let backing = &*data.backing;
        (
            data.cursor_offset(
                backing.grid(),
                core.state(),
                owner,
                data.cx,
                data.screen
                    .grid()
                    .width,
            ),
            data.cy,
            data.screen
                .sel
                .is_some(),
            data.line_numbers_active(core.state(), owner),
            data.line_number_mode(core.state(), owner),
        )
    };
    if window_copy_cursor_line_active(core.state(), owner) != 0
        || line_numbers_active
            && line_number_mode != CopyLineNumberMode::WINDOW_COPY_LINE_NUMBERS_ABSOLUTE.0 as i32
    {
        window_copy_redraw_screen_ctx(context);
        return;
    }
    let draw_mode_screen = line_numbers_active || window_pane_scrollbar_overlay_visible(pane_pointer) != 0;
    if draw_mode_screen {
        let mut writer_state = {
            let mut data = state.borrow_mut();
            let mut writer = ScreenWriter::start(&mut data.screen);
            screen_write_cursormove(&mut writer, Some(0), Some(0), false);
            if delete_lines {
                screen_write_deleteline(&mut writer, count, Colour::Default);
            } else {
                screen_write_insertline(&mut writer, count, Colour::Default);
            }
            writer.into_state()
        };
        if delete_lines {
            // A repeat larger than the view made C's wrapped start exceed the end: no lines were written.
            if count <= screen_height {
                for row in screen_height - count..screen_height {
                    writer_state = window_copy_write_mode_line_ctx(context, writer_state, row);
                }
            }
            writer_state = window_copy_write_mode_line_ctx(context, writer_state, 0);
            if screen_height > 1 {
                writer_state = window_copy_write_mode_line_ctx(context, writer_state, 1);
            }
            if screen_height > 3 {
                writer_state = window_copy_write_mode_line_ctx(context, writer_state, screen_height - 2);
            }
            if selection_active && screen_height > count {
                writer_state = window_copy_write_mode_line_ctx(context, writer_state, screen_height - count - 1);
            }
        } else {
            for row in 0..count {
                writer_state = window_copy_write_mode_line_ctx(context, writer_state, row);
            }
            if selection_active && screen_height > count {
                writer_state = window_copy_write_mode_line_ctx(context, writer_state, count);
            } else if count == 1 {
                writer_state = window_copy_write_mode_line_ctx(context, writer_state, 1);
            }
        }
        let mut data = state.borrow_mut();
        let mut writer = ScreenWriter::resume(&mut data.screen, writer_state);
        screen_write_cursormove(&mut writer, Some(cursor_x), Some(cursor_y), false);
        writer.finish();
        (*pane_pointer)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW | crate::mux::window::PaneFlags::REDRAWSCROLLBAR);
        return;
    }

    let mut writer = ScreenWriter::start_pane(pane_pointer, &mut *pane.screen());
    screen_write_cursormove(&mut writer, Some(0), Some(0), false);
    if delete_lines {
        screen_write_deleteline(&mut writer, count, Colour::Default);
        if count <= screen_height {
            for row in screen_height - count..screen_height {
                window_copy_write_line_ctx(context, &mut writer, row);
            }
        }
        window_copy_write_line_ctx(context, &mut writer, 0);
        if screen_height > 1 {
            window_copy_write_line_ctx(context, &mut writer, 1);
        }
        if screen_height > 3 {
            window_copy_write_line_ctx(context, &mut writer, screen_height - 2);
        }
        if selection_active && screen_height > count {
            window_copy_write_line_ctx(context, &mut writer, screen_height - count - 1);
        }
    } else {
        screen_write_insertline(&mut writer, count, Colour::Default);
        for row in 0..count {
            window_copy_write_line_ctx(context, &mut writer, row);
        }
        if selection_active && screen_height > count {
            window_copy_write_line_ctx(context, &mut writer, count);
        } else if count == 1 {
            window_copy_write_line_ctx(context, &mut writer, 1);
        }
    }
    screen_write_cursormove(&mut writer, Some(cursor_x), Some(cursor_y), false);
    writer.finish();
    window_pane_scrollbar_redraw(pane_pointer);
}
unsafe fn window_copy_rectangle_set_ctx(context: &mut ModeCtx<'_>, rectangle: i32) {
    let pane = &*context.pane();
    let window = &*pane.window();
    let vi_mode_value: i64 = MODEKEY_VI.into();
    let vi_mode = option_number(
        pane.model()
            .state(),
        window.option_owner(),
        b"mode-keys",
    ) == vi_mode_value;
    let state = context.state::<CopyModeState>();
    let cursor = {
        let mut data = state.borrow_mut();
        data.rectflag = rectangle;
        let backing = &*data.backing;
        let grid = backing.grid();
        let absolute_y = grid.history_size - data.oy + data.cy;
        let cursor_limit = data.cursor_limit(grid, absolute_y, data.rectflag != 0, vi_mode);
        (data.cx > cursor_limit).then_some((cursor_limit, data.cy))
    };
    if let Some((cursor_x, cursor_y)) = cursor {
        window_copy_update_cursor_ctx(context, cursor_x, cursor_y);
    }
    window_copy_update_selection_ctx(context, 1, 0);
    window_copy_redraw_screen_ctx(context);
}
unsafe fn window_copy_move_mouse(m: &mut MouseEvent) {
    let pane_pointer = cmd_mouse_pane(m, ptr::null_mut(), ptr::null_mut());
    if pane_pointer.is_null() {
        return;
    }
    let pane = &*pane_pointer;
    let Some(mode_id) = window_copy_mode_id(pane) else {
        return;
    };
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    if cmd_mouse_at(pane_pointer, m, &raw mut x, &raw mut y, 0) != 0 {
        return;
    }
    window_copy_dispatch(pane, mode_id, |context| {
        let pane = &*pane_pointer;
        let window = &*pane.window();
        let state = context.state::<CopyModeState>();
        let data = state.borrow();
        let backing = &*data.backing;
        x = data.cursor_unoffset(
            backing.grid(),
            pane.model()
                .state(),
            window.option_owner(),
            x,
            data.screen
                .grid()
                .width,
        );
        drop(data);
        window_copy_update_cursor_ctx(context, x, y);
    });
}
pub unsafe fn window_copy_start_drag(mut c: *mut Client, mut m: *mut MouseEvent) {
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    if c.is_null() {
        return;
    }
    let pane_pointer = cmd_mouse_pane(m, ptr::null_mut(), ptr::null_mut());
    if pane_pointer.is_null() {
        return;
    }
    let pane = &*pane_pointer;
    let Some(mode_id) = window_copy_mode_id(pane) else {
        return;
    };
    if cmd_mouse_at(pane_pointer, m, &raw mut x, &raw mut y, 1) != 0 {
        return;
    }
    (*c).tty
        .mouse_drag_update = Some(window_copy_drag_update);
    (*c).tty
        .mouse_drag_release = Some(window_copy_drag_release);
    window_copy_dispatch(pane, mode_id, |context| {
        window_copy_start_drag_ctx(context, pane_pointer, &mut x, &mut y);
    });
    window_copy_drag_update(c, m);
}

unsafe fn window_copy_start_drag_ctx(
    context: &mut ModeCtx<'_>,
    pane_pointer: *mut Pane,
    x: &mut u32,
    y: &mut u32,
) {
    let pane = &*pane_pointer;
    let window = &*pane.window();
    let core = pane.model();
    let owner = window.option_owner();
    let state = context.state::<CopyModeState>();
    let (inside_selection, on_start, on_end, history_size, selection_unit, separators) = {
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        let grid = backing.grid();
        let selection_position = data.mouse_selection_position(grid, core.state(), owner, *x, *y);
        *x = data.cursor_unoffset(
            grid,
            core.state(),
            owner,
            *x,
            data.screen
                .grid()
                .width,
        );
        let (inside_selection, on_start, on_end) = match selection_position {
            Some((on_start, on_end)) => (true, on_start, on_end),
            None => (false, false, false),
        };
        let backing_y = grid.history_size - data.oy + *y;
        if on_start
            || on_end
            || !inside_selection
            || *x < data.selrx
            || *x > data.endselrx
            || backing_y != data.selry
        {
            data.lineflag = CopyLineSelection::LINE_SEL_NONE;
            data.selflag = CopySelectionUnit::SEL_CHAR;
        }
        let separators = data
            .separators
            .as_deref()
            .cloned();
        (inside_selection, on_start, on_end, grid.history_size, data.selflag, separators)
    };
    match selection_unit {
        CopySelectionUnit::SEL_WORD => {
            if let Some(separators) = separators {
                window_copy_update_cursor_ctx(context, *x, *y);
                let data = state.borrow();
                let backing = &*data.backing;
                (*x, *y) = data.previous_word_position(backing.grid(), separators.as_bstr());
                // Selecting a word that begins on a prior wrapped line returns a row above the view.
                *y = y.wrapping_sub(history_size - data.oy);
            }
            window_copy_update_cursor_ctx(context, *x, *y);
        }
        CopySelectionUnit::SEL_LINE => window_copy_update_cursor_ctx(context, 0, *y),
        CopySelectionUnit::SEL_CHAR => {
            window_copy_update_cursor_ctx(context, *x, *y);
            if !inside_selection {
                window_copy_start_selection_ctx(context);
            } else {
                let mut data = state.borrow_mut();
                if on_start {
                    data.cursordrag = CopyCursorDrag::CURSORDRAG_SEL;
                } else if on_end {
                    data.cursordrag = CopyCursorDrag::CURSORDRAG_ENDSEL;
                }
                drop(data);
                window_copy_update_selection_ctx(context, 1, 0);
            }
        }
        _ => {}
    }
    window_copy_redraw_screen_ctx(context);
}

unsafe fn window_copy_drag_update(mut c: *mut Client, mut m: *mut MouseEvent) {
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    if c.is_null() {
        return;
    }
    let pane_pointer = cmd_mouse_pane(m, ptr::null_mut(), ptr::null_mut());
    if pane_pointer.is_null() {
        return;
    }
    let pane = &*pane_pointer;
    let Some(mode_id) = window_copy_mode_id(pane) else {
        return;
    };
    pane.model()
        .disarm(mode_id.deadline_owner(), DeadlineKind::CopyDrag);
    if cmd_mouse_at(pane_pointer, m, &raw mut x, &raw mut y, 0) != 0 {
        return;
    }
    window_copy_dispatch(pane, mode_id, |context| window_copy_drag_update_ctx(context, pane_pointer, x, y));
}

unsafe fn window_copy_drag_update_ctx(context: &mut ModeCtx<'_>, pane_pointer: *mut Pane, mut x: u32, y: u32) {
    let pane = &*pane_pointer;
    let window = &*pane.window();
    let state = context.state::<CopyModeState>();
    let (screen_height, old_x, old_y) = {
        let data = state.borrow();
        let backing = &*data.backing;
        let grid = data
            .screen
            .grid();
        x = data.cursor_unoffset(
            backing.grid(),
            pane.model()
                .state(),
            window.option_owner(),
            x,
            grid.width,
        );
        (grid.height, data.cx, data.cy)
    };
    window_copy_update_cursor_ctx(context, x, y);
    if window_copy_update_selection_ctx(context, 1, 0) != 0 {
        window_copy_redraw_selection_ctx(context, old_y);
    }
    let data = state.borrow();
    let keep_scrolling = old_y != data.cy || old_x == data.cx;
    drop(data);
    if keep_scrolling && y == 0 {
        window_copy_arm_deadline_ctx(context, DeadlineKind::CopyDrag);
        window_copy_cursor_vertical(context, true, true);
    } else if keep_scrolling && y == screen_height - 1 {
        window_copy_arm_deadline_ctx(context, DeadlineKind::CopyDrag);
        window_copy_cursor_vertical(context, false, true);
    }
}

unsafe fn window_copy_drag_release(mut c: *mut Client, mut m: *mut MouseEvent) {
    if c.is_null() {
        return;
    }
    let pane_pointer = cmd_mouse_pane(m, ptr::null_mut(), ptr::null_mut());
    if pane_pointer.is_null() {
        return;
    }
    let pane = &*pane_pointer;
    let Some(mode_id) = window_copy_mode_id(pane) else {
        return;
    };
    window_copy_dispatch(pane, mode_id, |context| {
        let pane = &*pane_pointer;
        let window = &*pane.window();
        let state = context.state::<CopyModeState>();
        let line_numbers_active = state
            .borrow()
            .line_numbers_active(
                pane.model()
                    .state(),
                window.option_owner(),
            );
        if line_numbers_active {
            window_copy_drag_update(c, m);
            if !window_copy_mode_is_current(context) {
                return;
            }
        }
        state
            .borrow_mut()
            .cursordrag = CopyCursorDrag::CURSORDRAG_NONE;
        let (core, owner) = context.deadline_owner();
        core.disarm(owner, DeadlineKind::CopyDrag);
    });
}
unsafe fn window_copy_jump_to_mark(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    {
        let mut data = state.borrow_mut();
        let backing = &*data.backing;
        data.jump_to_mark(backing.grid());
    }
    window_copy_update_selection_ctx(context, 0, 0);
    window_copy_redraw_screen_ctx(context);
}
unsafe fn window_copy_acquire_cursor_up(
    context: &mut ModeCtx<'_>,
    hsize: u32,
    oy: u32,
    oldy: u32,
    px: u32,
    py: u32,
) {
    let view_top = hsize - oy;
    let (cursor_y, scroll_count, redraw_count);
    if py < view_top {
        scroll_count = view_top - py;
        cursor_y = 0;
        redraw_count = 1;
    } else {
        scroll_count = 0;
        cursor_y = py - view_top;
        redraw_count = oldy - cursor_y + 1;
    }
    for _ in 0..scroll_count {
        window_copy_cursor_vertical(context, true, true);
    }
    window_copy_update_cursor_ctx(context, px, cursor_y);
    if window_copy_update_selection_ctx(context, 1, 0) != 0 {
        window_copy_redraw_lines_ctx(context, cursor_y, redraw_count);
    }
}
unsafe fn window_copy_acquire_cursor_down(
    context: &mut ModeCtx<'_>,
    hsize: u32,
    sy: u32,
    oy: u32,
    mut oldy: u32,
    px: u32,
    py: u32,
    no_reset: i32,
) {
    let cursor_y = py - (hsize - oy);
    // The copied backing grid can have zero rows after trimming trailing blanks.
    let last_row = sy.wrapping_sub(1);
    let (scroll_count, redraw_count);
    if cursor_y > last_row {
        scroll_count = cursor_y - last_row;
        oldy = last_row;
        redraw_count = 1;
    } else {
        scroll_count = 0;
        redraw_count = cursor_y - oldy + 1;
    }
    for _ in 0..scroll_count {
        window_copy_cursor_vertical(context, false, true);
    }
    if cursor_y > last_row {
        window_copy_update_cursor_ctx(context, px, last_row);
    } else {
        window_copy_update_cursor_ctx(context, px, cursor_y);
    }
    if window_copy_update_selection_ctx(context, 1, no_reset) != 0 {
        window_copy_redraw_lines_ctx(context, oldy, redraw_count);
    }
}

#[cfg(test)]
mod tests {
    use super::{Utf8Char, window_copy_characters_match, window_copy_clip_width};

    #[test]
    fn search_mark_width_stops_at_view_boundary() {
        assert_eq!(window_copy_clip_width(4, 6, 4, 2), 2);
        assert_eq!(window_copy_clip_width(2, 4, 4, 2), 2);
    }

    #[test]
    fn search_character_comparison_preserves_raw_bytes() {
        let maximum = [0x80; Utf8Char::CAPACITY];
        for character in [
            Utf8Char::EMPTY,
            Utf8Char::from_byte(0),
            Utf8Char::from_parts(&[0xff], 1),
            Utf8Char::from_parts(&maximum, 1),
        ] {
            assert!(window_copy_characters_match(&character, &character, false));
        }
        assert!(!window_copy_characters_match(
            &Utf8Char::from_parts(&[0xff], 1),
            &Utf8Char::from_parts(&[0xfe], 1),
            false,
        ));
    }
}
