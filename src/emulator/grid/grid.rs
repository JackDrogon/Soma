use super::{HistoryClock, Line, LineFlags, PackedCell, Screen};
use crate::emulator::hyperlinks::Hyperlinks;
use crate::kernel::attributes::CellAttributes;
use crate::kernel::cell::{Cell, CellFlags, DEFAULT_CELL, GRID_DEFAULT_CELL, PADDING_CELL};
use crate::kernel::colour::Colour;
use crate::kernel::packed_char::utf8_build_one;
use crate::platform::text_diagnostics::{LoggedCharacterTable, Utf8CharExt, WidthTableExt};
use crate::text::c_string_bytes;
use crate::text::utf8::Utf8Char;
use crate::text::width::WidthTable;
use bstr::BString;
use smallvec::{SmallVec, smallvec};
use std::{mem, rc::Rc};

bitflags::bitflags! {
    /// Capture policy for [`Grid::string_cells`] (tmux `GRID_STRING_*`): controls
    /// sequence emission, escaping and which stored columns contribute text.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    #[repr(transparent)]
    pub struct GridStringFlags: u8 {
        const WITH_SEQUENCES = 0x1;
        const ESCAPE_SEQUENCES = 0x2;
        const TRIM_SPACES = 0x4;
        const EMPTY_CELLS = 0x10;
    }
}
bitflags::bitflags! {
    /// Whether a grid keeps lines that scroll off the top (tmux `GRID_HISTORY`).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    #[repr(transparent)]
    pub struct GridFlags: u32 {
        /// Scroll lines into history.
        const HISTORY = 0x1;
    }
}
/// Bytes per line that the `history_bytes` and `history_all_bytes` formats
/// count: tmux's `sizeof(struct grid_line)` on the baseline platform, kept so
/// the formats print what tmux prints whatever [`Line`] occupies.
pub const HISTORY_LINE_BYTES: usize = 40;
/// Bytes per stored cell for the same formats: tmux's packed
/// `sizeof(struct grid_cell_entry)`.
pub const HISTORY_CELL_BYTES: usize = 5;
/// Bytes per extended cell for the same formats: tmux's packed
/// `sizeof(struct grid_extd_entry)`.
pub const HISTORY_EXTENDED_CELL_BYTES: usize = 23;

/// The scratch array the two grid walks below filled cell by cell, and the walk
/// `utf8_tocstr` then made over it.
///
/// C kept whole `Utf8Char` cells and only turned them into bytes at the end,
/// where that second walk stopped at the first cell whose `size` was 0: the
/// terminator slot written past the last cell, but equally a collected cell
/// that carries no bytes of its own. Appending each cell's bytes as it arrives
/// keeps that rule at the step which decides it, and leaves one buffer where C
/// grew two.
#[derive(Default)]
struct GridCells {
    bytes: Vec<u8>,
    /// Cells collected, not bytes: C produced a value as soon as one cell had
    /// been appended, including a cell that contributed nothing.
    collected: usize,
    /// Set by the first zero-size cell, which ends `utf8_tocstr`'s walk. Later
    /// cells are still collected, but none of their bytes are visible.
    ended: bool,
}

impl GridCells {
    /// Appends one cell without allocating a second scratch array of cells.
    fn push(&mut self, data: &Utf8Char) {
        self.collected += 1;
        if self.ended {
            return;
        }
        if data.is_empty() {
            self.ended = true;
            return;
        }

        self.bytes
            .extend_from_slice(data.as_bytes());
    }

    /// The collected value, or nothing when the walk reached no cell at all.
    /// That is how C told a missing word or line from an empty one, so a walk
    /// that collected only zero-size cells still has a value.
    ///
    /// The owned bytes are cut at the first NUL the way a C string reader stops.
    fn into_value(mut self) -> Option<BString> {
        if self.collected == 0 {
            return None;
        }
        let visible = c_string_bytes(&self.bytes).len();
        self.bytes
            .truncate(visible);
        Some(
            self.bytes
                .into(),
        )
    }
}

/// A pane's lines (tmux `struct grid`): `history_size` history lines, oldest
/// first, then the `height` visible ones.
/// Owns line storage and scroll counters; copied/reflowed lines retain the shared
/// character registry so extended character identities remain valid. The width
/// table is shared independently and can be refreshed without replacing storage.
#[derive(Clone)]
pub struct Grid {
    widths: Rc<WidthTable>,
    characters: Rc<LoggedCharacterTable>,
    flags: GridFlags,
    width: u32,
    height: u32,
    history_scrolled: u32,
    history_size: u32,
    history_limit: u32,
    scroll_added: u32,
    scroll_collected: u32,
    scroll_generation: u32,
    /// History first; lines beyond `history_size + height` stay allocated but empty after trimming.
    lines: Vec<Line>,
}
impl Grid {
    /// Creates empty visible rows, sharing the supplied width and character tables.
    /// A nonzero history limit enables history; no history exists initially.
    /// Port of `grid_create()`.
    pub(crate) fn new(
        widths: Rc<WidthTable>,
        characters: Rc<LoggedCharacterTable>,
        width: u32,
        height: u32,
        history_limit: u32,
    ) -> Self {
        Self {
            widths,
            characters,
            width,
            height,
            flags: if history_limit != 0 {
                GridFlags::HISTORY
            } else {
                GridFlags::empty()
            },
            history_limit,
            lines: vec![Line::default(); height as usize],
            history_scrolled: 0,
            history_size: 0,
            scroll_added: 0,
            scroll_collected: 0,
            scroll_generation: 0,
        }
    }

    /// The role-local character registry shared by copied lines and drawing snapshots.
    pub fn character_table(&self) -> &Rc<LoggedCharacterTable> {
        &self.characters
    }

    /// Shared role-local width policy; refreshes affect this grid without replacing its character storage.
    pub fn widths(&self) -> &Rc<WidthTable> {
        &self.widths
    }

    /// Visible column count in cells, also the target width used by reflow.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Visible rows; history lines sit above them.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Number of retained history rows preceding the visible area in line storage.
    pub fn history_size(&self) -> u32 {
        self.history_size
    }

    /// Configured history-row limit; zero disables history on initial grid creation.
    pub fn history_limit(&self) -> u32 {
        self.history_limit
    }

    /// History lines that arrived by scrolling the visible area, as opposed to clearing it.
    pub fn history_scrolled(&self) -> u32 {
        self.history_scrolled
    }

    /// Wrapping cumulative count of rows added by history scrolling, used by output consumers.
    pub fn scroll_added(&self) -> u32 {
        self.scroll_added
    }

    /// Wrapping cumulative count of history rows collected from the oldest end.
    pub fn scroll_collected(&self) -> u32 {
        self.scroll_collected
    }

    /// Wrapping generation invalidating consumer scroll offsets after history clear or reflow.
    pub fn scroll_generation(&self) -> u32 {
        self.scroll_generation
    }

    /// Grid history/reflow policy bits, distinct from each line's storage and shell-marker flags.
    pub(crate) fn grid_flags(&self) -> GridFlags {
        self.flags
    }

    /// Line `y`, counting from the oldest history line.
    /// Requires an allocated row. Port of `grid_get_line()`.
    #[inline]
    pub fn line(&self, y: u32) -> &Line {
        &self.lines[y as usize]
    }
    /// Line `y`, or `None` when it is not in use.
    /// Logs an out-of-range row. Port of `grid_peek_line()`.
    pub fn peek_line(&self, y: u32) -> Option<&Line> {
        self.has_line("grid_peek_line", y)
            .then(|| self.line(y))
    }
    /// The cell at column `x` of line `y`: the default cell for a line out of
    /// range or a column past the stored ones.
    /// Logs an out-of-range row. Port of `grid_get_cell()`.
    pub fn cell(&self, x: u32, y: u32) -> Cell {
        if !self.has_line("grid_get_cell", y) {
            return DEFAULT_CELL;
        }
        self.line(y)
            .cell_at(&self.characters, x)
    }
    /// Whether both grids have the same dimensions, stored row lengths and cells
    /// in rows `0..height` (history-relative, as in tmux). Cell equality applies
    /// its drawing-state exclusions. Port of `grid_compare()` with boolean equality.
    pub fn has_same_cells(&self, other: &Self) -> bool {
        if self.width != other.width || self.height != other.height {
            return false;
        }
        for y in 0..self.height {
            let stored = self
                .line(y)
                .stored_cell_count();
            if stored
                != other
                    .line(y)
                    .stored_cell_count()
            {
                return false;
            }
            for x in 0..stored {
                if self.cell(x, y) != other.cell(x, y) {
                    return false;
                }
            }
        }
        true
    }

    /// The word at given coordinates: the cells around them that no word separator
    /// interrupts, following a wrapped line in either direction.
    /// Requires a valid history-relative row. Skips padding and returns `None` if
    /// no character is collected; bytes end at a zero-size cell or NUL, as in C.
    /// Port of `format_grid_word()`.
    pub fn word_at(&self, word_separators: &[u8], mut x: u32, mut y: u32) -> Option<BString> {
        let widths = &self.widths;
        // Step 1: walk back to the separator in front of the word. Reaching the
        // start of the text instead leaves `found` unset, so the collecting walk
        // starts on the current cell rather than after it.
        let mut found = false;
        loop {
            let cell = self.cell(x, y);
            if !cell
                .flags
                .contains(CellFlags::PADDING)
                && is_word_separator(widths, word_separators, &cell)
            {
                found = true;
                break;
            }
            if x == 0 {
                if y == 0 {
                    break;
                }
                let line = self.line(y - 1);
                if !line
                    .flags()
                    .contains(LineFlags::WRAPPED)
                {
                    break;
                }
                y -= 1;
                x = self.line_length(y);
                if x == 0 {
                    break;
                }
            }
            x -= 1;
        }

        // Step 2: collect forward until the next separator or the end of the
        // wrapped line. Padding cells belong to the character before them, so they
        // are stepped over rather than collected.
        let mut cells = GridCells::default();
        loop {
            if found {
                let end = self.line_length(y);
                if end == 0 || x == end - 1 {
                    if y == self.history_size() + self.height() - 1 {
                        break;
                    }
                    let line = self.line(y);
                    if !line
                        .flags()
                        .contains(LineFlags::WRAPPED)
                    {
                        break;
                    }
                    y += 1;
                    x = 0;
                } else {
                    x += 1;
                }
            }
            found = true;

            let cell = self.cell(x, y);
            if cell
                .flags
                .contains(CellFlags::PADDING)
            {
                continue;
            }
            if is_word_separator(widths, word_separators, &cell) {
                break;
            }
            cells.push(&cell.character);
        }
        cells.into_value()
    }

    /// The line at the given coordinate, up to its last non-space column.
    /// Requires a valid history-relative row. Trims trailing spaces, skips padding
    /// and restores tabs; `None` means no cell was collected, not an empty C string.
    /// Port of `format_grid_line()`.
    pub fn line_text(&self, y: u32) -> Option<BString> {
        let mut cells = GridCells::default();
        for x in 0..self.line_length(y) {
            let cell = self.cell(x, y);
            if cell
                .flags
                .contains(CellFlags::PADDING)
            {
                continue;
            }
            if cell
                .flags
                .contains(CellFlags::TAB)
            {
                // A tab reads back as the tab itself, not as the spacing the
                // cell holds.
                cells.push(&Utf8Char::from_byte(b'\t'));
            } else {
                cells.push(&cell.character);
            }
        }
        cells.into_value()
    }

    /// The hyperlink at given coordinates, or nothing when the cell carries none.
    /// Resolves padding to its leading cell and looks up the grid's link identity
    /// in `links`; `None` also covers a missing link or padding without a leader.
    /// Port of `format_grid_hyperlink()`.
    pub fn hyperlink_uri(&self, mut x: u32, y: u32, links: &Hyperlinks) -> Option<BString> {
        // A padding cell continues the character to its left, which is the cell
        // that carries the link.
        let cell = loop {
            let cell = self.cell(x, y);
            if !cell
                .flags
                .contains(CellFlags::PADDING)
            {
                break cell;
            }
            if x == 0 {
                return None;
            }
            x -= 1;
        };

        let hyperlink = links.get(cell.link?)?;
        Some(
            hyperlink
                .uri()
                .into(),
        )
    }

    /// Columns up to the last non-space character of line `y`, at most the grid width.
    /// Requires an allocated row; padding counts as occupied. Port of `grid_line_length()`.
    pub fn line_length(&self, y: u32) -> u32 {
        let mut length = self
            .line(y)
            .stored_cell_count()
            .min(self.width);
        while length > 0 {
            let cell = self.cell(length - 1, y);
            if cell
                .flags
                .contains(CellFlags::PADDING)
                || cell
                    .character
                    .as_bytes()
                    != b" "
            {
                break;
            }
            length -= 1;
        }
        length
    }

    /// Last column starting a character on line `y`, before its trailing spaces.
    /// Requires an allocated row; an empty line yields zero. Port of `grid_line_limit()`.
    pub fn line_limit(&self, y: u32) -> u32 {
        let length = self.line_length(y);
        if length == 0 {
            return 0;
        }
        let mut x = length - 1;
        while x > 0
            && self
                .cell(x, y)
                .flags
                .contains(CellFlags::PADDING)
        {
            x -= 1;
        }
        x
    }

    /// Width of the character at (`x`, `y`) when it is in `set`, otherwise zero.
    /// Whitespace includes expanded tabs; their padding yields the remaining
    /// width, while an ordinary character-set match yields one. Port of `grid_in_set()`.
    pub fn in_set(&self, x: u32, y: u32, set: &[u8]) -> u32 {
        let has_tab = set.contains(&b'\t');
        let has_space = set.contains(&b' ');
        let cell = self.cell(x, y);
        if cell
            .flags
            .contains(CellFlags::PADDING)
        {
            if (!has_tab && !has_space) || x == 0 {
                return 0;
            }
            let mut start_x = x;
            let start = loop {
                start_x -= 1;
                let start = self.cell(start_x, y);
                if !(start_x > 0
                    && start
                        .flags
                        .contains(CellFlags::PADDING))
                {
                    break start;
                }
            };
            let starts_with_whitespace = start
                .character
                .has_whitespace();
            if ((has_tab || has_space)
                && start
                    .flags
                    .contains(CellFlags::TAB))
                || (has_space && starts_with_whitespace)
            {
                return u32::from(
                    start
                        .character
                        .width(),
                ) - (x - start_x);
            }
            return 0;
        }
        if (has_tab || has_space)
            && cell
                .flags
                .contains(CellFlags::TAB)
        {
            return cell
                .character
                .width()
                .into();
        }
        if has_space
            && cell
                .character
                .has_whitespace()
        {
            return cell
                .character
                .width()
                .max(1)
                .into();
        }
        u32::from(
            self.widths
                .contains(set, &cell.character),
        )
    }

    /// Converts `(x, y)` to a position counted in unwrapped lines. The first
    /// result is `None` past the end of the line's text.
    /// Requires a valid history-relative row. Port of `grid_wrap_position()`.
    pub fn wrap_position(&self, x: u32, y: u32) -> (Option<u32>, u32) {
        let mut unwrapped_x = 0;
        let mut unwrapped_y = 0;
        for row in 0..y {
            let line = self.line(row);
            if line
                .flags()
                .contains(LineFlags::WRAPPED)
            {
                unwrapped_x += line.used_cell_count();
            } else {
                unwrapped_x = 0;
                unwrapped_y += 1;
            }
        }
        let unwrapped_x = if x
            >= self
                .line(y)
                .used_cell_count()
        {
            None
        } else {
            Some(unwrapped_x + x)
        };
        (unwrapped_x, unwrapped_y)
    }

    /// The reverse of [`Self::wrap_position`].
    /// Requires a nonempty grid and a valid logical column within its wrapped run.
    /// `None` selects the run's end; the row search stops at the last stored row.
    /// Port of `grid_unwrap_position()`.
    pub fn unwrap_position(&self, unwrapped_x: Option<u32>, unwrapped_y: u32) -> (u32, u32) {
        let is_wrapped = |y: u32| {
            self.line(y)
                .flags()
                .contains(LineFlags::WRAPPED)
        };
        let last = self.history_size + self.height - 1;
        let mut y = 0;
        let mut current_unwrapped_y = 0;
        while y < last && current_unwrapped_y != unwrapped_y {
            if !is_wrapped(y) {
                current_unwrapped_y += 1;
            }
            y += 1;
        }
        let x = match unwrapped_x {
            None => {
                while y < last && is_wrapped(y) {
                    y += 1;
                }
                self.line(y)
                    .used_cell_count()
            }
            Some(mut x) => {
                while is_wrapped(y) {
                    let used = self
                        .line(y)
                        .used_cell_count();
                    if x < used {
                        break;
                    }
                    x -= used;
                    y += 1;
                }
                x
            }
        };
        (x, y)
    }

    /// The text of `count` columns of line `y` from `x`.
    ///
    /// With [`GridStringFlags::WITH_SEQUENCES`] and a `last_cell`, each cell is
    /// preceded by the escape sequences that change the terminal from the
    /// previous cell. The caller keeps `last_cell` across lines.
    /// Skips padding, converts expanded tabs back to tabs and applies capture
    /// escaping/trimming. An invalid row is logged and yields empty bytes; an open
    /// hyperlink is closed at the end. Port of `grid_string_cells()`.
    pub fn string_cells(
        &self,
        x: u32,
        y: u32,
        count: u32,
        mut last_cell: Option<&mut Cell>,
        flags: GridStringFlags,
        screen: Option<&Screen>,
    ) -> Vec<u8> {
        let with_sequences = last_cell.is_some() && flags.contains(GridStringFlags::WITH_SEQUENCES);
        let escape = flags.contains(GridStringFlags::ESCAPE_SEQUENCES);

        if !self.has_line("grid_peek_line", y) {
            return Vec::new();
        }
        let line = self.line(y);
        let end = if flags.contains(GridStringFlags::EMPTY_CELLS) {
            line.stored_cell_count()
        } else {
            line.used_cell_count()
        };
        let mut text = Vec::new();
        let mut code = Vec::new();
        let mut has_link = false;
        for column in x..(x + count).min(end) {
            let cell = self.cell(column, y);
            if cell
                .flags
                .contains(CellFlags::PADDING)
            {
                continue;
            }
            if with_sequences {
                let previous = last_cell
                    .as_deref_mut()
                    .expect("sequence state checked above");
                code = escape_sequences_between(previous, &cell, escape, screen, &mut has_link);
                text.extend_from_slice(&code);
                *previous = cell;
            }
            let character = cell
                .character
                .as_bytes();
            let data: &[u8] = if cell
                .flags
                .contains(CellFlags::TAB)
            {
                b"\t"
            } else if escape && character == b"\\" {
                b"\\\\"
            } else {
                character
            };
            text.extend_from_slice(data);
        }
        if has_link {
            // tmux ends the link by appending to the last cell's code, so that
            // code is written a second time.
            push_hyperlink(&mut code, b"", b"", escape);
            code.truncate(CODE_BUFFER_SIZE - 1);
            text.extend_from_slice(&code);
        }
        if flags.contains(GridStringFlags::TRIM_SPACES) {
            while text.last() == Some(&b' ') {
                text.pop();
            }
        }
        text
    }

    /// The cell at visible coordinate (`x`, `y`).
    pub fn view_cell(&self, x: u32, y: u32) -> Cell {
        self.cell(x, self.view_row(y))
    }

    /// The text of `count` cells from (`x`, `y`) without escape sequences.
    pub fn view_string_cells(&self, x: u32, y: u32, count: u32) -> Vec<u8> {
        self.string_cells(x, self.view_row(y), count, None, GridStringFlags::empty(), None)
    }

    /// tmux's consistency check, which only does anything in its debug builds.
    pub(crate) fn check_is_clear(&self) {}

    /// Enables selected grid policy bits without modifying lines or history counters.
    pub fn insert_grid_flags(&mut self, flags: GridFlags) {
        self.flags
            .insert(flags);
    }

    /// Clears selected grid policy bits without collecting or freeing existing history.
    pub(crate) fn remove_grid_flags(&mut self, flags: GridFlags) {
        self.flags
            .remove(flags);
    }

    /// The `history-limit` change path; the caller collects the excess history afterwards.
    pub fn set_history_limit(&mut self, limit: u32) {
        self.history_limit = limit;
    }

    /// A screen resize sets the new width before reflowing its lines (C `screen_resize_cursor`).
    pub(crate) fn set_width(&mut self, width: u32) {
        self.width = width;
    }

    /// Copy mode installs the shape of the grid it mirrors after duplicating its lines.
    pub fn set_height(&mut self, height: u32) {
        self.height = height;
    }

    /// Repartitions already prepared line storage; the caller keeps history plus visible rows allocated.
    pub fn set_history_size(&mut self, history_size: u32) {
        self.history_size = history_size;
    }

    /// Restores the count of history rows produced by scrolling after screen resize/copy operations.
    pub fn set_history_scrolled(&mut self, history_scrolled: u32) {
        self.history_scrolled = history_scrolled;
    }

    /// Blanks one visible cell while preserving its background colour.
    pub(crate) fn clear_cell_keeping_background(&mut self, x: u32, y: u32) {
        let mut cell = GRID_DEFAULT_CELL;
        cell.background = self
            .view_cell(x, y)
            .background;
        self.view_set_cell(x, y, &cell);
    }

    /// Mutably borrows an allocated history-relative row without changing counters.
    /// Mutable counterpart of tmux `grid_get_line()`.
    #[inline]
    pub fn line_mut(&mut self, y: u32) -> &mut Line {
        &mut self.lines[y as usize]
    }

    /// Sets the number of lines stored; lines it adds are empty.
    /// Dropped rows release their cells; shape/history counters are the caller's.
    /// Port of `grid_adjust_lines()`.
    pub fn set_line_count(&mut self, count: u32) {
        self.lines
            .resize_with(count as usize, Line::default);
    }
    /// Empties line `y`, filling it with `background` unless that is the
    /// default.
    /// Requires an allocated row; clears its metadata and releases old cell storage.
    /// Port of `grid_empty_line()`.
    pub(crate) fn empty_line(&mut self, y: u32, background: Colour) {
        *self.line_mut(y) = Line::default();
        if !background.is_default_or_terminal() {
            self.expand_line(y, self.width, background);
        }
    }
    /// Writes a history-relative cell, growing row storage and its used count,
    /// selecting packed or extended representation. An invalid row is logged and
    /// ignored. Port of `grid_set_cell()`.
    pub(crate) fn set_cell(&mut self, x: u32, y: u32, cell: &Cell) {
        if !self.has_line("grid_set_cell", y) {
            return;
        }
        let end = x + 1;
        self.expand_line(y, end, Colour::Default);
        let line = &mut self.lines[y as usize];
        line.extend_used(end);
        let column = x as usize;
        if line.cells()[column].needs_extended_cell(cell) {
            line.store_extended_cell(&self.characters, column, cell);
        } else {
            line.cells_mut()[column].store(
                cell,
                cell.character
                    .first_byte(),
            );
        }
    }
    /// Writes a wide-character continuation column in `background`, using the
    /// ordinary cell-storage path and its row validation. Port of `grid_set_padding()`.
    pub(crate) fn set_padding(&mut self, x: u32, y: u32, background: Colour) {
        let padding = Cell {
            background,
            ..PADDING_CELL
        };
        self.set_cell(x, y, &padding);
    }
    /// Frees the `count` oldest lines and moves the others up, leaving
    /// `count` empty lines at the end of the `hsize + sy` in use; the counters
    /// are the caller's.
    /// Requires `count` not to exceed the history rows. Port of `grid_trim_history()`.
    pub fn trim_history(&mut self, count: u32) {
        let in_use = (self.history_size + self.height) as usize;
        let lines = &mut self.lines[..in_use];
        lines[..count as usize].fill_with(Line::default);
        lines.rotate_left(count as usize);
    }
    /// At the history limit, drops the oldest tenth of the limit, or all excess
    /// when `all`, always at least one row. Updates collection and scroll counters;
    /// below the limit or without history, does nothing. Port of `grid_collect_history()`.
    pub fn collect_history(&mut self, all: bool) {
        if self.history_size == 0 || self.history_size < self.history_limit {
            return;
        }
        let count = if all {
            self.history_size - self.history_limit
        } else {
            self.history_limit / 10
        };
        let count = count.clamp(1, self.history_size);
        self.trim_history(count);
        self.history_size -= count;
        // Wraps like C: copy mode diffs this counter with wrapping subtraction.
        self.scroll_collected = self
            .scroll_collected
            .wrapping_add(count);
        self.history_scrolled = self
            .history_scrolled
            .min(self.history_size);
    }
    /// Removes the `count` newest history lines, the last ones in use.
    /// Ignores counts larger than history; other scroll counters are unchanged.
    /// Port of `grid_remove_history()`.
    pub fn remove_history(&mut self, count: u32) {
        if count > self.history_size {
            return;
        }
        let start = self.history_size + self.height - count;
        for y in start..start + count {
            *self.line_mut(y) = Line::default();
        }
        self.history_size -= count;
    }
    /// Removes every history line, resets the scroll position and advances the
    /// scroll generation. Port of `grid_clear_history()`.
    pub fn clear_history(&mut self) {
        self.trim_history(self.history_size);
        self.history_scrolled = 0;
        self.history_size = 0;
        // Wraps like C: the generation is a sequence number.
        self.scroll_generation = self
            .scroll_generation
            .wrapping_add(1);
        self.set_line_count(self.height);
    }
    /// Empties history-relative rows to `background` and removes the preceding
    /// row's wrap marker. Invalid endpoints are logged and ignored; wrapped counts
    /// may still unmark the predecessor without clearing rows. Port of `grid_clear_lines()`.
    pub(crate) fn clear_lines(&mut self, first: u32, count: u32, background: Colour) {
        if count == 0 || self.height == 0 && self.history_size == 0 {
            return;
        }
        // C validates the wrapped last row even when its forward loop is empty;
        // in that case it still unmarks the line immediately before `first`.
        // Wraps like C: a wrapped last row still undergoes validation before the empty forward loop.
        let end = first.wrapping_add(count);
        let Some(last) = end.checked_sub(1) else {
            return;
        };
        if !self.has_line("grid_clear_lines", first) || !self.has_line("grid_clear_lines", last) {
            return;
        }
        for y in first..end {
            self.empty_line(y, background);
        }
        if first != 0 {
            self.line_mut(first - 1)
                .remove_flags(LineFlags::WRAPPED);
        }
    }
    /// Moves `count` columns of line `y` from `source` to `destination`,
    /// clearing the columns left behind to `background`.
    /// Supports overlap, retains extended indexes and expands storage as needed.
    /// Invalid rows are logged; overflowing ranges do nothing. Port of `grid_move_cells()`.
    pub(crate) fn move_cells(&mut self, destination: u32, source: u32, y: u32, count: u32, background: Colour) {
        if count == 0 || source == destination {
            return;
        }
        if !self.has_line("grid_move_cells", y) {
            return;
        }
        let (Some(source_end), Some(destination_end)) =
            (source.checked_add(count), destination.checked_add(count))
        else {
            return;
        };
        self.expand_line(y, source_end, Colour::Default);
        self.expand_line(y, destination_end, Colour::Default);
        let line = &mut self.lines[y as usize];
        line.cells_mut()
            .copy_within(source as usize..source_end as usize, destination as usize);
        line.extend_used(destination_end);
        let moved_to = destination..destination_end;
        for x in source..source_end {
            if !moved_to.contains(&x) {
                line.clear_cell(&self.characters, x as usize, background, true);
            }
        }
    }
    /// Moves the top visible line into history, adding an empty line of `background` at the bottom.
    /// Compacts/stamps the old top row before increasing history, then advances
    /// the scroll-added counter. Port of `grid_scroll_history()`.
    pub(crate) fn scroll_history(&mut self, clock: HistoryClock, background: Colour) {
        let new_line = self.history_size + self.height;
        self.set_line_count(new_line + 1);
        self.empty_line(new_line, background);
        self.history_scrolled += 1;
        let history = self.history_size;
        let history_line = self.line_mut(history);
        history_line.compact_extended_cells();
        history_line.set_time(clock);
        self.history_size += 1;
        // Wraps like C: copy mode diffs this counter with wrapping subtraction.
        self.scroll_added = self
            .scroll_added
            .wrapping_add(1);
    }

    /// Moves the top line of `upper..=lower` into history and the rest of the region up.
    /// Bounds are valid history-relative rows before opening the history slot.
    /// Stamps the saved row, clears the new bottom and updates scroll counters.
    /// Port of `grid_scroll_history_region()`.
    pub(crate) fn scroll_history_region(
        &mut self,
        clock: HistoryClock,
        upper: u32,
        lower: u32,
        background: Colour,
    ) {
        let new_line = self.history_size + self.height;
        self.set_line_count(new_line + 1);
        let history = self.history_size as usize;
        let lines = &mut self.lines;
        // Open a history slot at `hsize` by moving the visible lines down one; the
        // new last line comes round into the slot.
        lines[history..=new_line as usize].rotate_right(1);
        let (upper, lower) = (upper + 1, lower + 1);
        // The region's top line becomes history and the rest of the region moves up,
        // leaving its bottom line to be emptied.
        let history_line = mem::take(&mut lines[upper as usize]);
        lines[upper as usize..=lower as usize].rotate_left(1);
        lines[history] = history_line;
        lines[history].set_time(clock);
        self.empty_line(lower, background);
        self.history_scrolled += 1;
        self.history_size += 1;
        // Wraps like C: copy mode diffs this counter with wrapping subtraction.
        self.scroll_added = self
            .scroll_added
            .wrapping_add(1);
    }
    /// Writes the one-column characters of `text` from (`x`, `y`) in `cell`'s style.
    /// Grows storage/used count without decoding UTF-8; invalid rows are logged
    /// and coordinate overflow is ignored. Port of `grid_set_cells()`.
    pub(crate) fn set_cells(&mut self, x: u32, y: u32, cell: &Cell, text: &[u8]) {
        if !self.has_line("grid_set_cells", y) {
            return;
        }
        // C truncates size_t to u_int for its end coordinate.
        let Some(end) = u32::try_from(text.len())
            .ok()
            .and_then(|length| x.checked_add(length))
        else {
            return;
        };
        self.expand_line(y, end, Colour::Default);
        let line = &mut self.lines[y as usize];
        line.extend_used(end);
        for (x, &byte) in (x as usize..).zip(text) {
            if line.cells()[x].needs_extended_cell(cell) {
                line.store_extended_cell(&self.characters, x, cell)
                    .set_character(utf8_build_one(byte));
            } else {
                line.cells_mut()[x].store(cell, byte);
            }
        }
    }

    /// Clears the `width` by `height` area at (`x`, `y`) to `background`.
    /// Invalid rows are logged and ignored; overflowing ranges are skipped.
    /// Full-width clears reset line metadata, partial clears reuse cell storage.
    /// Port of `grid_clear()`.
    pub(crate) fn clear(&mut self, x: u32, y: u32, width: u32, height: u32, background: Colour) {
        if width == 0 || height == 0 {
            return;
        }
        if x == 0 && width == self.width {
            self.clear_lines(y, height, background);
            return;
        }
        let Some(end) = y.checked_add(height) else {
            return;
        };
        if !self.has_line("grid_clear", y) || !self.has_line("grid_clear", end - 1) {
            return;
        }
        for y in y..end {
            let stored = self
                .line(y)
                .stored_cell_count()
                .min(self.width);
            let mut count = width;
            // Columns past the stored ones already read as the default background.
            if background.is_default_or_terminal() {
                if x > stored {
                    continue;
                }
                let Some(requested_end) = x.checked_add(width) else {
                    // C's wrapped end is before `px`, so its clear loop is empty.
                    continue;
                };
                if requested_end > stored {
                    count = stored - x;
                }
            }
            let Some(clear_end) = x.checked_add(count) else {
                continue;
            };
            self.expand_line(y, clear_end, Colour::Default);
            let line = &mut self.lines[y as usize];
            for x in x..clear_end {
                line.clear_cell(&self.characters, x as usize, background, false);
            }
        }
    }
    /// Moves `ny` lines from `py` to `dy`; source lines not overwritten are emptied to `bg`.
    /// Transfers owned storage in overlap-safe order and removes wrap markers at
    /// the moved boundaries. Invalid rows are logged; overflowing ranges do nothing.
    /// Port of `grid_move_lines()`.
    pub(crate) fn move_lines(&mut self, dy: u32, py: u32, ny: u32, bg: Colour) {
        if ny == 0 || py == dy {
            return;
        }
        let (Some(source_end), Some(destination_end)) = (py.checked_add(ny), dy.checked_add(ny)) else {
            return;
        };
        for y in [py, source_end - 1, dy, destination_end - 1] {
            if !self.has_line("grid_move_lines", y) {
                return;
            }
        }
        let moved_to = dy..destination_end;
        if dy != 0 {
            self.line_mut(dy - 1)
                .remove_flags(LineFlags::WRAPPED);
        }
        // Move each line in `memmove` order (forwards when moving up), so a source
        // is taken before an overlapping move overwrites it; sources outside the
        // destination are left empty for the loop below.
        let lines = &mut self.lines;
        let (destination, source, count) = (dy as usize, py as usize, ny as usize);
        if destination < source {
            for i in 0..count {
                lines[destination + i] = mem::take(&mut lines[source + i]);
            }
        } else {
            for i in (0..count).rev() {
                lines[destination + i] = mem::take(&mut lines[source + i]);
            }
        }
        for y in py..source_end {
            if !moved_to.contains(&y) {
                self.empty_line(y, bg);
            }
        }
        if py != 0 && !moved_to.contains(&py) {
            self.line_mut(py - 1)
                .remove_flags(LineFlags::WRAPPED);
        }
    }

    /// Copies `count` lines from `source_y` of `source` over those from
    /// `destination_y`, fewer if either grid ends first.
    /// Both starting rows must be in range and share the same character registry.
    /// Replaces destination storage/metadata with independent line clones, leaving
    /// counters unchanged. Port of `grid_duplicate_lines()`.
    pub fn duplicate_lines(&mut self, destination_y: u32, source: &Grid, source_y: u32, count: u32) {
        debug_assert!(
            Rc::ptr_eq(&self.characters, &source.characters),
            "copied lines must share their UTF-8 registry"
        );
        let target_end = self.history_size + self.height;
        let source_end = source.history_size + source.height;
        let mut count = count;
        if destination_y + count > target_end {
            count = target_end - destination_y;
        }
        if source_y + count > source_end {
            count = source_end - source_y;
        }
        for offset in 0..count {
            let copy = source
                .line(source_y + offset)
                .clone();
            *self.line_mut(destination_y + offset) = copy;
        }
    }

    /// Rewraps every line to width `sx`: wider lines are split and wrapped lines
    /// joined, and history grows or shrinks to keep the visible lines last.
    /// Requires nonzero `sx`; the caller sets the grid width separately. Transfers
    /// lines through a temporary grid sharing both tables, clamps the history
    /// scroll position and advances the scroll generation. Port of `grid_reflow()`.
    pub(crate) fn reflow(&mut self, sx: u32) {
        let mut target = Grid::new(Rc::clone(&self.widths), Rc::clone(&self.characters), self.width, 0, 0);
        for yy in 0..self.history_size + self.height {
            let line = self.line(yy);
            let flags = line.flags();
            if flags.contains(LineFlags::DEAD) {
                continue;
            }
            // The line's width and the column at which it no longer fits `sx`.
            let (width, at) = if !flags.contains(LineFlags::EXTENDED) {
                let width = line.used_cell_count();
                (width, width.min(sx))
            } else {
                let mut width = 0;
                let mut at = 0;
                for x in 0..line.used_cell_count() {
                    let columns = u32::from(
                        line.cell_at(&self.characters, x)
                            .character
                            .width(),
                    );
                    if at == 0 && width + columns > sx {
                        at = x;
                    }
                    width += columns;
                }
                (width, at)
            };
            if width > sx {
                target.split_reflow_line(self, sx, yy, at);
            } else if width < sx && flags.contains(LineFlags::WRAPPED) {
                target.join_wrapped_lines(self, sx, yy, width, false);
            } else {
                target.reflow_move(self.line_mut(yy));
            }
        }
        if target.height < self.height {
            target.reflow_add(self.height - target.height);
        }
        self.history_size = target.height - self.height;
        self.history_scrolled = self
            .history_scrolled
            .min(self.history_size);
        // Every source line has been moved into the target or marked dead.
        self.lines = mem::take(&mut target.lines);
        // Wraps like C: the generation is a sequence number.
        self.scroll_generation = self
            .scroll_generation
            .wrapping_add(1);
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
    pub(crate) fn view_clear_history(&mut self, clock: HistoryClock, background: Colour) {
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
            self.scroll_history(clock, background);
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
        clock: HistoryClock,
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
            self.scroll_history(clock, background);
        } else {
            let upper = self.view_row(upper);
            let lower = self.view_row(lower);
            self.scroll_history_region(clock, upper, lower, background);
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

    /// The grid row holding visible screen row `y`.
    fn view_row(&self, y: u32) -> u32 {
        // A cursor row from screen_write can be UINT_MAX; C adds history modulo u32.
        self.history_size
            .wrapping_add(y)
    }

    /// Whether line `y` is in use; tmux logs `caller` for one that is not.
    /// Port of `grid_check_y()`; an out-of-range row is logged and returns false.
    fn has_line(&self, caller: &str, y: u32) -> bool {
        if y >= self.history_size + self.height {
            crate::log_debug!("{caller}: y out of range: {y}");
            return false;
        }
        true
    }
    /// Makes line `y` store at least `width` columns, clearing the new ones to
    /// `background`. As in tmux, growth is rounded up to a quarter, half or
    /// all of the grid width so that a line written a column at a time is not
    /// reallocated for every column.
    /// Requires an allocated row. Port of `grid_expand_line()`.
    fn expand_line(&mut self, y: u32, width: u32, background: Colour) {
        let stored = self
            .line(y)
            .stored_cell_count();
        if width <= stored {
            return;
        }
        let width = if width < self.width / 4 {
            self.width / 4
        } else if width < self.width / 2 {
            self.width / 2
        } else {
            width.max(self.width)
        };
        let line = &mut self.lines[y as usize];
        line.cells_mut()
            .resize(width as usize, PackedCell::default());
        for x in stored..width {
            line.clear_cell(&self.characters, x as usize, background, false);
        }
    }

    /// Appends `count` empty lines to a reflow target and returns the index
    /// of the first.
    /// Used only on the temporary target whose height counts accumulated rows,
    /// not visible rows. Port of `grid_reflow_add()`.
    fn reflow_add(&mut self, count: u32) -> u32 {
        let first = self.height;
        self.height = first + count;
        self.set_line_count(self.height);
        first
    }
    /// Moves `line` to a new last line of a reflow target, leaving it dead,
    /// and returns the new line's index.
    /// Transfers cell storage and metadata before retiring the source slot.
    /// Port of `grid_reflow_move()`.
    fn reflow_move(&mut self, line: &mut Line) -> u32 {
        let to = self.reflow_add(1);
        *self.line_mut(to) = mem::take(line);
        line.retire_reflow_line();
        to
    }

    /// Joins the wrapped run after `source_y` onto this reflow target's last line,
    /// stopping at `target_width` display columns. Port of `grid_reflow_join()`.
    ///
    /// The grids share a character registry. Unless `already_moved`, the source
    /// row is moved first; otherwise this target already has a last row of `width`
    /// columns. Consumed source rows become `DEAD`; a partial suffix stays in the
    /// source. Wrapping and the source's scroll position are adjusted afterwards.
    fn join_wrapped_lines(
        &mut self,
        source: &mut Grid,
        target_width: u32,
        source_y: u32,
        mut width: u32,
        already_moved: bool,
    ) {
        // Step 1: select the destination row, transferring the source first unless it was already moved.
        let target_y = if already_moved {
            self.height - 1
        } else {
            self.reflow_move(source.line_mut(source_y))
        };
        let mut target_x = self
            .line(target_y)
            .used_cell_count();

        // Step 2: copy fitting cells and shell marks, retaining the last row and first uncopied column.
        let source_end = source.history_size + source.height;
        let mut lines = 0;
        let mut wrapped = true;
        let mut last_source = None;
        let mut source_x = 0;
        while source_y + 1 + lines != source_end {
            let y = source_y + 1 + lines;
            let line = source.line(y);
            let flags = line.flags();
            if !flags.contains(LineFlags::WRAPPED) {
                wrapped = false;
            }
            let used = line.used_cell_count();
            if used == 0 && !wrapped && !flags.intersects(LineFlags::OSC133) {
                break;
            }
            let copied = self.append_reflow_prefix(line, target_x, target_y, target_width, &mut width);
            if used != 0 && copied == 0 {
                // A nonfitting first cell must leave the last consumed row selected for cleanup.
                break;
            }
            last_source = Some(y);
            source_x = copied;
            source
                .line_mut(y)
                .move_shell_marks_to(self.line_mut(target_y), target_x, source_x, source_x == used);
            target_x += source_x;
            lines += 1;
            // Empty wrapped rows still carry marks even when the destination is full.
            if !wrapped || source_x != used || (used != 0 && width == target_width) {
                break;
            }
        }
        let Some(last_source) = last_source else {
            return;
        };

        // Step 3: keep the uncopied suffix, then retire only fully consumed rows before adjusting history.
        let used = source
            .line(last_source)
            .used_cell_count();
        let left = used - source_x;
        if left != 0 {
            source.move_cells(0, source_x, source_y + lines, left, Colour::Default);
            source
                .line_mut(last_source)
                .truncate_to_used(left);
            lines -= 1;
        } else if !wrapped {
            self.line_mut(target_y)
                .remove_flags(LineFlags::WRAPPED);
        }
        for y in source_y + 1..source_y + 1 + lines {
            source
                .line_mut(y)
                .retire_reflow_line();
        }
        if source.history_scrolled > target_y + lines {
            source.history_scrolled -= lines;
        } else if source.history_scrolled > target_y {
            source.history_scrolled = target_y;
        }
    }

    /// Appends the fitting prefix of a row sharing this grid's character registry.
    /// Counts stored cells separately from display columns, stopping before the first nonfitting cell.
    fn append_reflow_prefix(
        &mut self,
        line: &Line,
        target_x: u32,
        target_y: u32,
        target_width: u32,
        width: &mut u32,
    ) -> u32 {
        let mut copied = 0;
        for x in 0..line.used_cell_count() {
            let cell = line.cell_at(&self.characters, x);
            let columns = u32::from(
                cell.character
                    .width(),
            );
            if *width + columns > target_width {
                break;
            }
            *width += columns;
            self.set_cell(target_x + copied, target_y, &cell);
            copied += 1;
        }
        copied
    }

    /// Splits a wider source row into this reflow target at `split_column`, the
    /// first cell that does not fit `target_width`. Port of `grid_reflow_split()`.
    ///
    /// Requires a nonzero width and a shared character registry. Copies the suffix
    /// before moving the prefix and retiring the source slot, preserves wrapping,
    /// and adjusts the source scroll position. A wrapped final row with spare
    /// columns then joins following source rows.
    fn split_reflow_line(&mut self, source: &mut Grid, target_width: u32, source_y: u32, split_column: u32) {
        let line = source.line(source_y);
        let used = line.used_cell_count();
        let flags = line.flags();
        let lines = if !flags.contains(LineFlags::EXTENDED) {
            1 + (used - 1) / target_width
        } else {
            let mut lines = 2;
            let mut width = 0;
            for x in split_column..used {
                let cell = line.cell_at(&source.characters, x);
                let character = cell.character;
                let columns = u32::from(character.width());
                if width + columns > target_width {
                    lines += 1;
                    width = 0;
                }
                width += columns;
            }
            lines
        };

        // The first segment retains cell storage but only markers within its own columns.
        let mut target_y = self.height + 1;
        let first = self.reflow_add(lines);
        let mut prefix = Line::default();
        prefix.set_stored_time(line.time());
        prefix.set_flags(
            flags
                .difference(LineFlags::OSC133)
                .union(LineFlags::WRAPPED),
        );
        source
            .line_mut(source_y)
            .move_shell_marks_to(&mut prefix, 0, split_column, false);
        *self.line_mut(first) = prefix;
        let mut width = 0;
        let mut target_x = 0;
        for x in split_column..used {
            let cell = source
                .line(source_y)
                .cell_at(&source.characters, x);
            let character = cell.character;
            let columns = u32::from(character.width());
            if width + columns > target_width {
                self.line_mut(target_y)
                    .insert_flags(LineFlags::WRAPPED);
                source
                    .line_mut(source_y)
                    .move_shell_marks_to(self.line_mut(target_y), 0, target_x, false);
                target_y += 1;
                width = 0;
                target_x = 0;
            }
            width += columns;
            self.set_cell(target_x, target_y, &cell);
            target_x += 1;
        }
        if flags.contains(LineFlags::WRAPPED) {
            self.line_mut(target_y)
                .insert_flags(LineFlags::WRAPPED);
        }
        source
            .line_mut(source_y)
            .move_shell_marks_to(self.line_mut(target_y), 0, target_x, true);
        let line = source.line_mut(source_y);
        // Transfer cell ownership only after the suffix has been read, without cloning its storage.
        line.truncate_to_used(split_column);
        let prefix = mem::take(self.line_mut(first));
        let mut moved = mem::take(line);
        moved.set_flags(prefix.flags());
        moved.set_marks(prefix.marks());
        *self.line_mut(first) = moved;
        line.retire_reflow_line();
        if source_y <= source.history_scrolled {
            source.history_scrolled += lines - 1;
        }
        if width < target_width && flags.contains(LineFlags::WRAPPED) {
            self.join_wrapped_lines(source, target_width, source_y, width, true);
        }
    }
}
/// SGR parameters for one colour of a cell; at most five (`38;2;r;g;b`).
type SgrParameters = SmallVec<[i32; 5]>;
/// The SGR parameters selecting `colour` as the foreground (`base` 30) or the
/// background (`base` 40).
/// Colour selection used by `grid_string_cells_fg()` and `grid_string_cells_bg()`;
/// terminal colours emit no parameters, theme/unset follow tmux's fallback.
fn colour_sgr_parameters(colour: Colour, base: i32) -> SgrParameters {
    match colour {
        Colour::Theme(theme) => smallvec![
            base + theme
                .terminal_colour()
                .index() as i32
        ],
        Colour::Palette(index) => smallvec![base + 8, 5, index.into()],
        Colour::Rgb(red, green, blue) => {
            smallvec![base + 8, 2, red.into(), green.into(), blue.into()]
        }
        Colour::Basic(ansi) => smallvec![base + i32::from(ansi.index())],
        // tmux tests the theme flag first, which -1 has set; its index past the
        // theme table then falls back to the default colour.
        Colour::Default | Colour::Unset => smallvec![base + 9],
        Colour::Bright(ansi) => smallvec![base + 60 + i32::from(ansi.index())],
        Colour::Terminal => SmallVec::new(),
    }
}
/// The SGR parameters selecting `colour` as the underline colour; nothing for
/// the default or a basic colour.
/// Port of `grid_string_cells_us()`; unset emits the default reset parameter.
fn underline_sgr_parameters(colour: Colour) -> SgrParameters {
    match colour {
        // As for the foreground: tmux prints -1 as the default underline colour.
        Colour::Unset => smallvec![59],
        Colour::Theme(theme) => smallvec![
            58,
            5,
            theme
                .terminal_colour()
                .index() as i32
        ],
        Colour::Palette(index) => smallvec![58, 5, index.into()],
        Colour::Rgb(red, green, blue) => smallvec![58, 2, red.into(), green.into(), blue.into()],
        Colour::Default | Colour::Terminal | Colour::Basic(_) | Colour::Bright(_) => SmallVec::new(),
    }
}
/// tmux assembles each cell's escape sequences in a buffer of this size: a
/// hyperlink must fit it and anything longer is cut short.
const CODE_BUFFER_SIZE: usize = 8192;
/// The attributes `capture-pane -e` prints and their SGR parameters, in
/// tmux's order.
const SGR_ATTRIBUTES: [(CellAttributes, i32); 13] = [
    (CellAttributes::BRIGHT, 1),
    (CellAttributes::DIM, 2),
    (CellAttributes::ITALICS, 3),
    (CellAttributes::UNDERSCORE, 4),
    (CellAttributes::BLINK, 5),
    (CellAttributes::REVERSE, 7),
    (CellAttributes::HIDDEN, 8),
    (CellAttributes::STRIKETHROUGH, 9),
    (CellAttributes::DOUBLE_UNDERSCORE, 42),
    (CellAttributes::CURLY_UNDERSCORE, 43),
    (CellAttributes::DOTTED_UNDERSCORE, 44),
    (CellAttributes::DASHED_UNDERSCORE, 45),
    (CellAttributes::OVERLINE, 53),
];
/// The control sequence introducer, spelled out for `capture-pane -C`.
fn csi(escape: bool) -> &'static [u8] {
    if escape { b"\\033[" } else { b"\x1b[" }
}
/// Appends an SGR parameter as ASCII decimal bytes without a delimiter.
fn push_decimal(code: &mut Vec<u8>, number: i32) {
    code.extend_from_slice(
        number
            .to_string()
            .as_bytes(),
    );
}
/// Appends the SGR sequence for colour parameters `new`, unless the terminal
/// already has them: `old` is unchanged, or an attribute reset (`reset`)
/// has just restored the default colour.
/// Port of `grid_string_cells_add_code()`; appends parameters in their supplied order.
fn push_colour_code(code: &mut Vec<u8>, reset: bool, new: &[i32], old: &[i32], escape: bool) {
    let Some(&first) = new.first() else {
        return;
    };
    if (!reset && new == old) || (reset && (first == 49 || first == 39)) {
        return;
    }
    code.extend_from_slice(csi(escape));
    for (i, &parameter) in new
        .iter()
        .enumerate()
    {
        if i != 0 {
            code.push(b';');
        }
        push_decimal(code, parameter);
    }
    code.push(b'm');
}
/// Appends an OSC 8 hyperlink to `uri`, or the end of one when `uri` is
/// empty. Returns false, appending nothing, for a link too long for tmux's
/// code buffer.
/// Port of `grid_string_cells_add_hyperlink()`; emits raw or capture-escaped sequences.
fn push_hyperlink(code: &mut Vec<u8>, id: &[u8], uri: &[u8], escape: bool) -> bool {
    if uri.len() + id.len() + 17 >= CODE_BUFFER_SIZE {
        return false;
    }
    code.extend_from_slice(if escape { b"\\033]8;" } else { b"\x1b]8;" });
    if !id.is_empty() {
        code.extend_from_slice(b"id=");
        code.extend_from_slice(id);
    }
    code.push(b';');
    code.extend_from_slice(uri);
    code.extend_from_slice(if escape { b"\\033\\\\" } else { b"\x1b\\" });
    true
}
/// The escape sequences taking the terminal from cell `last` to `cell`:
/// attributes, colours, the line-drawing charset and, when `screen` has
/// hyperlinks, the link. `has_link` tracks whether a link is open.
/// Emits attributes, colours, charset and hyperlink changes in that order, then
/// truncates to tmux's code-buffer limit. Port of `grid_string_cells_code()`.
fn escape_sequences_between(
    last: &Cell,
    cell: &Cell,
    escape: bool,
    screen: Option<&Screen>,
    has_link: &mut bool,
) -> Vec<u8> {
    let attributes = cell.attributes;
    let mut last_attributes = last.attributes;

    // Step 1: attribute parameters. Removing any attribute, or the underline
    // colour, needs a reset (0), after which every attribute is set afresh.
    let mut parameters: Vec<i32> = Vec::new();
    let attribute_removed = SGR_ATTRIBUTES
        .iter()
        .any(|&(mask, _)| !attributes.contains(mask) && last_attributes.contains(mask));
    let underline_colour_removed =
        last.underline_colour != Colour::Default && cell.underline_colour == Colour::Default;
    if attribute_removed || underline_colour_removed {
        parameters.push(0);
        last_attributes &= CellAttributes::CHARSET;
    }
    for &(mask, parameter) in &SGR_ATTRIBUTES {
        if attributes.contains(mask) && !last_attributes.contains(mask) {
            parameters.push(parameter);
        }
    }
    let mut code = Vec::new();
    push_attribute_code(&mut code, &parameters, escape);

    // Step 2: colours, each only when it changed.
    let reset = parameters.first() == Some(&0);
    push_colour_code(
        &mut code,
        reset,
        &colour_sgr_parameters(cell.foreground, 30),
        &colour_sgr_parameters(last.foreground, 30),
        escape,
    );
    push_colour_code(
        &mut code,
        reset,
        &colour_sgr_parameters(cell.background, 40),
        &colour_sgr_parameters(last.background, 40),
        escape,
    );
    push_colour_code(
        &mut code,
        reset,
        &underline_sgr_parameters(cell.underline_colour),
        &underline_sgr_parameters(last.underline_colour),
        escape,
    );

    // Step 3: shift in or out of the line-drawing charset.
    let charset = attributes.contains(CellAttributes::CHARSET);
    let last_charset = last_attributes.contains(CellAttributes::CHARSET);
    if charset && !last_charset {
        code.extend_from_slice(if escape { b"\\016" } else { b"\x0e" });
    }
    if !charset && last_charset {
        code.extend_from_slice(if escape { b"\\017" } else { b"\x0f" });
    }

    // Step 4: open, switch or close the hyperlink.
    if let Some(screen) = screen
        && let Some(hyperlinks) = screen.hyperlinks()
        && last.link != cell.link
    {
        if let Some(hyperlink) = cell
            .link
            .and_then(|link| hyperlinks.get(link))
        {
            *has_link = push_hyperlink(&mut code, hyperlink.internal_id(), hyperlink.uri(), escape);
        } else if *has_link {
            push_hyperlink(&mut code, b"", b"", escape);
            *has_link = false;
        }
    }
    code.truncate(CODE_BUFFER_SIZE - 1);
    code
}

/// Serializes the selected SGR attributes into the caller's capture buffer, without allocating a second one.
/// Port of the attribute-emission phase in `grid_string_cells_code()`; two-digit codes are colon pairs,
/// so tmux's internal underline code 42 is emitted as `4:2`, not decimal `42`.
fn push_attribute_code(code: &mut Vec<u8>, parameters: &[i32], escape: bool) {
    if parameters.is_empty() {
        return;
    }
    code.extend_from_slice(csi(escape));
    for (index, &parameter) in parameters
        .iter()
        .enumerate()
    {
        if index != 0 {
            code.push(b';');
        }
        if parameter < 10 {
            push_decimal(code, parameter);
        } else {
            push_decimal(code, parameter / 10);
            code.push(b':');
            push_decimal(code, parameter % 10);
        }
    }
    code.push(b'm');
}

/// Copy-mode word boundary rule: the configured character set, expanded tabs and
/// plain spaces are separators. Uses the current width policy without changing it.
fn is_word_separator(widths: &WidthTable, word_separators: &[u8], cell: &Cell) -> bool {
    let listed = widths.contains(word_separators, &cell.character);
    listed
        || cell
            .flags
            .contains(CellFlags::TAB)
        || cell
            .character
            .len()
            == 1
            && cell
                .character
                .first_byte()
                == b' '
}
#[cfg(test)]
mod tests {
    mod reflow_join {
        use super::super::*;
        use crate::emulator::test_support::grid::standalone_grid;

        /// A source and an empty reflow target sharing character and width tables.
        fn grids() -> (Grid, Grid) {
            let source = standalone_grid(4, 4, 0);
            let target = Grid::new(Rc::clone(&source.widths), Rc::clone(&source.characters), 4, 0, 0);
            (source, target)
        }

        #[test]
        fn fully_consumed_lines_are_retired_without_touching_the_next_run() {
            for scrolled in 0u32..=3 {
                let (mut source, mut target) = grids();
                source.set_cells(0, 0, &GRID_DEFAULT_CELL, b"ab");
                source
                    .line_mut(0)
                    .insert_flags(LineFlags::WRAPPED);
                source.set_cells(0, 1, &GRID_DEFAULT_CELL, b"cd");
                source.set_cells(0, 2, &GRID_DEFAULT_CELL, b"ef");
                source.history_scrolled = scrolled;

                target.join_wrapped_lines(&mut source, 6, 0, 2, false);

                assert_eq!(target.view_string_cells(0, 0, 6), b"abcd");
                assert!(
                    !target
                        .line(0)
                        .flags()
                        .contains(LineFlags::WRAPPED)
                );
                assert_eq!(
                    source
                        .line(0)
                        .flags(),
                    LineFlags::DEAD
                );
                assert_eq!(
                    source
                        .line(1)
                        .flags(),
                    LineFlags::DEAD
                );
                assert_eq!(source.view_string_cells(0, 2, 4), b"ef");
                assert_eq!(source.history_scrolled, scrolled.saturating_sub(1));
            }
        }

        #[test]
        fn partially_consumed_lines_keep_their_suffix_and_wrap_flag() {
            let (mut source, mut target) = grids();
            source.set_cells(0, 0, &GRID_DEFAULT_CELL, b"ab");
            source
                .line_mut(0)
                .insert_flags(LineFlags::WRAPPED);
            source.set_cells(0, 1, &GRID_DEFAULT_CELL, b"cdef");
            source
                .line_mut(1)
                .insert_flags(LineFlags::WRAPPED);
            source.set_cells(0, 2, &GRID_DEFAULT_CELL, b"gh");
            source.history_scrolled = 2;

            target.join_wrapped_lines(&mut source, 4, 0, 2, false);

            assert_eq!(target.view_string_cells(0, 0, 4), b"abcd");
            assert!(
                target
                    .line(0)
                    .flags()
                    .contains(LineFlags::WRAPPED)
            );
            assert_eq!(source.view_string_cells(0, 1, 4), b"ef");
            assert_eq!(
                source
                    .line(1)
                    .used_cell_count(),
                2
            );
            assert_eq!(
                source
                    .line(1)
                    .stored_cell_count(),
                2
            );
            assert_eq!(
                source
                    .line(1)
                    .flags(),
                LineFlags::WRAPPED
            );
            assert_eq!(source.view_string_cells(0, 2, 4), b"gh");
            assert_eq!(source.history_scrolled, 2);
        }

        #[test]
        fn wide_boundary_cells_keep_their_padding_and_display_width() {
            // Packed padding reads back with width one, so it consumes its own reflow column.
            for (width, copied, remaining) in [(4, 0, 3), (5, 1, 2), (6, 2, 1), (7, 3, 0)] {
                let (mut source, mut target) = grids();
                source.set_cells(0, 0, &GRID_DEFAULT_CELL, b"abc");
                source
                    .line_mut(0)
                    .insert_flags(LineFlags::WRAPPED);
                let wide = Cell {
                    character: Utf8Char::from_parts("世".as_bytes(), 2),
                    ..GRID_DEFAULT_CELL
                };
                source.set_cell(0, 1, &wide);
                source.set_padding(1, 1, Colour::Default);
                source.set_cells(2, 1, &GRID_DEFAULT_CELL, b"x");

                target.join_wrapped_lines(&mut source, width, 0, 3, false);

                assert_eq!(
                    target
                        .line(0)
                        .used_cell_count(),
                    3 + copied
                );
                assert_eq!(
                    target
                        .line(0)
                        .flags()
                        .contains(LineFlags::WRAPPED),
                    remaining != 0
                );
                assert_eq!(
                    source
                        .line(1)
                        .used_cell_count(),
                    remaining
                );
                if copied == 0 {
                    assert_eq!(source.cell(0, 1), wide);
                    assert!(
                        source
                            .cell(1, 1)
                            .flags
                            .contains(CellFlags::PADDING)
                    );
                    continue;
                }
                assert_eq!(target.cell(3, 0), wide);
                if copied == 1 {
                    assert!(
                        source
                            .cell(0, 1)
                            .flags
                            .contains(CellFlags::PADDING)
                    );
                    continue;
                }
                assert!(
                    target
                        .cell(4, 0)
                        .flags
                        .contains(CellFlags::PADDING)
                );
                if remaining == 0 {
                    assert_eq!(
                        target
                            .cell(5, 0)
                            .character
                            .as_bytes(),
                        b"x"
                    );
                    assert_eq!(
                        source
                            .line(1)
                            .flags(),
                        LineFlags::DEAD
                    );
                } else {
                    assert_eq!(
                        source
                            .cell(0, 1)
                            .character
                            .as_bytes(),
                        b"x"
                    );
                }
            }
        }

        #[test]
        fn a_nonfitting_first_cell_does_not_replace_the_last_consumed_line() {
            let (mut source, mut target) = grids();
            for (y, text) in [(0, b"ab".as_slice()), (1, b"c".as_slice())] {
                source.set_cells(0, y, &GRID_DEFAULT_CELL, text);
                source
                    .line_mut(y)
                    .insert_flags(LineFlags::WRAPPED);
            }
            let wide = Cell {
                character: Utf8Char::from_parts("世".as_bytes(), 2),
                ..GRID_DEFAULT_CELL
            };
            source.set_cell(0, 2, &wide);
            source.set_padding(1, 2, Colour::Default);
            source.history_scrolled = 3;

            target.join_wrapped_lines(&mut source, 4, 0, 2, false);

            assert_eq!(target.view_string_cells(0, 0, 4), b"abc");
            // C observes the next row's wrap flag before discovering that its first cell does not fit.
            assert!(
                !target
                    .line(0)
                    .flags()
                    .contains(LineFlags::WRAPPED)
            );
            assert_eq!(
                source
                    .line(1)
                    .flags(),
                LineFlags::DEAD
            );
            assert_eq!(source.cell(0, 2), wide);
            assert!(
                source
                    .cell(1, 2)
                    .flags
                    .contains(CellFlags::PADDING)
            );
            assert_eq!(source.history_scrolled, 2);
        }

        #[test]
        fn trailing_empty_wrapped_lines_are_consumed_without_ending_the_wrap() {
            let (mut source, mut target) = grids();
            source.set_cells(0, 0, &GRID_DEFAULT_CELL, b"ab");
            source.set_cells(0, 1, &GRID_DEFAULT_CELL, b"cd");
            for y in 0..4 {
                source
                    .line_mut(y)
                    .insert_flags(LineFlags::WRAPPED);
            }

            target.join_wrapped_lines(&mut source, 8, 0, 2, false);

            assert_eq!(target.view_string_cells(0, 0, 8), b"abcd");
            assert!(
                target
                    .line(0)
                    .flags()
                    .contains(LineFlags::WRAPPED)
            );
            for y in 0..4 {
                assert_eq!(
                    source
                        .line(y)
                        .flags(),
                    LineFlags::DEAD
                );
            }
        }
    }

    #[test]
    fn reflow_moves_shell_markers_with_split_joined_and_empty_segments() {
        use crate::emulator::test_support::grid::standalone_grid;
        let mut grid = standalone_grid(12, 2, 0);
        grid.set_cells(0, 0, &GRID_DEFAULT_CELL, b"abcdefghijkl");
        grid.line_mut(0)
            .start_prompt(1);
        grid.line_mut(0)
            .start_command(4);
        grid.line_mut(0)
            .start_output(8);
        grid.line_mut(0)
            .end_output(12, 7);
        grid.reflow(4);
        assert_eq!(
            grid.line(0)
                .marks()
                .prompt_column,
            1
        );
        assert_eq!(
            grid.line(1)
                .marks()
                .command_column,
            0
        );
        assert_eq!(
            grid.line(2)
                .marks()
                .output_start_column,
            0
        );
        assert_eq!(
            grid.line(2)
                .marks()
                .output_end_column,
            4
        );
        assert_eq!(
            grid.line(2)
                .marks()
                .exit_status,
            7
        );
        grid.reflow(12);
        assert_eq!(
            grid.line(0)
                .marks()
                .command_column,
            4
        );
        assert_eq!(
            grid.line(0)
                .marks()
                .output_start_column,
            8
        );
        assert_eq!(
            grid.line(0)
                .marks()
                .output_end_column,
            12
        );
        assert_eq!(
            grid.line(0)
                .marks()
                .exit_status,
            7
        );

        let mut grid = standalone_grid(4, 2, 0);
        grid.set_cells(0, 0, &GRID_DEFAULT_CELL, b"abcd");
        grid.line_mut(0)
            .insert_flags(super::LineFlags::WRAPPED);
        grid.line_mut(1)
            .end_output(0, 3);
        grid.reflow(8);
        assert!(
            grid.line(0)
                .flags()
                .contains(super::LineFlags::END_OUTPUT)
        );
        assert_eq!(
            grid.line(0)
                .marks()
                .output_end_column,
            4
        );
        assert_eq!(
            grid.line(0)
                .marks()
                .exit_status,
            3
        );
        assert!(
            !grid
                .line(0)
                .flags()
                .contains(super::LineFlags::WRAPPED)
        );
    }
    mod grid_cells {
        mod value_growth {
            use super::super::super::GridCells;
            use crate::text::utf8::Utf8Char;

            /// Given spare capacity and an embedded NUL, when terminated, then hidden bytes are discarded.
            #[test]
            fn terminated_values_ignore_spare_capacity_and_hidden_bytes() {
                // Given
                let mut cells = GridCells {
                    bytes: Vec::with_capacity(4096),
                    ..GridCells::default()
                };
                cells.push(&Utf8Char::from_parts(b"\xffvisible\0hidden", 1));
                // When
                let value = cells
                    .into_value()
                    .unwrap();
                // Then
                assert_eq!(value.as_slice(), b"\xffvisible");
                let mut cells = GridCells::default();
                cells.push(&Utf8Char::EMPTY);
                assert_eq!(
                    cells
                        .into_value()
                        .unwrap()
                        .as_slice(),
                    b""
                );
            }
        }
    }

    use super::super::Osc133Marks;
    use super::*;
    use crate::app::role::server::tests::message::global_options_guard;
    use crate::app::{
        CoreOwner,
        core::{CoreState, test_support::test_core},
    };
    use crate::config::options::{OptionDef, OptionOwner};
    use crate::emulator::test_support::grid::standalone_grid;
    use crate::format::format_grid_word;
    use crate::kernel::colour::AnsiColour;
    use std::sync::MutexGuard;

    mod isolated_construction {
        use super::*;

        /// Given dimensions and history limits, when constructed, then storage starts empty
        /// and character registries are isolated.
        #[test]
        fn dimensions_history_policy_and_character_registries_are_independent() {
            for (width, height, history_limit) in [(0, 0, 0), (4, 2, 0), (8, 3, 20)] {
                // Given / When
                let grid = standalone_grid(width, height, history_limit);
                let other = standalone_grid(width, height, history_limit);

                // Then
                assert_eq!((grid.width(), grid.height(), grid.history_limit()), (width, height, history_limit));
                assert_eq!((grid.history_size(), grid.history_scrolled()), (0, 0));
                assert_eq!(
                    grid.grid_flags()
                        .contains(GridFlags::HISTORY),
                    history_limit != 0
                );
                assert!(!Rc::ptr_eq(grid.character_table(), other.character_table()));
                assert!(!Rc::ptr_eq(grid.widths(), other.widths()));
                for row in 0..height {
                    assert_eq!(
                        grid.line(row)
                            .stored_cell_count(),
                        0
                    );
                    assert_eq!(
                        grid.line(row)
                            .used_cell_count(),
                        0
                    );
                }
            }
        }
    }

    mod packed_storage {
        use super::*;

        /// Given packed and extended cells, when overwritten and moved, then all their attributes survive.
        #[test]
        fn extended_overwrites_and_line_moves_preserve_cells() {
            // Given
            let mut grid = standalone_grid(6, 3, 0);
            let plain = Cell {
                character: Utf8Char::from_byte(b'p'),
                ..GRID_DEFAULT_CELL
            };
            let extended = Cell {
                character: Utf8Char::from_parts("界".as_bytes(), 2),
                foreground: Colour::Rgb(12, 34, 56),
                attributes: CellAttributes::CURLY_UNDERSCORE,
                ..GRID_DEFAULT_CELL
            };
            grid.set_cell(0, 0, &plain);
            grid.set_cell(1, 0, &extended);

            // When
            grid.set_cell(0, 0, &extended);
            grid.set_cell(1, 0, &plain);
            grid.move_lines(1, 0, 1, Colour::Default);

            // Then
            assert_eq!(grid.cell(0, 1), extended, "extended overwrite changed");
            assert_eq!(grid.cell(1, 1), plain, "extended slot did not accept a plain cell");
            assert_eq!(grid.cell(0, 0), GRID_DEFAULT_CELL, "source line was not cleared");
        }
    }

    mod default_grid_cell {
        use super::*;

        /// Given an unwritten grid, when reading a column, then it is a plain default-colour space.
        #[test]
        fn unwritten_columns_use_the_shared_blank_cell() {
            // Given
            let grid = standalone_grid(4, 1, 0);

            // When
            let cell = grid.cell(2, 0);

            // Then
            assert_eq!(cell, GRID_DEFAULT_CELL);
            assert_eq!(
                cell.character
                    .as_bytes(),
                b" "
            );
            assert_eq!(
                cell.character
                    .width(),
                1
            );
            assert_eq!(cell.attributes, CellAttributes::empty());
            assert_eq!(cell.flags, CellFlags::empty());
            assert_eq!([cell.foreground, cell.background, cell.underline_colour], [Colour::Default; 3]);
            assert_eq!(cell.link, None);
            assert_ne!(cell, Cell::default());
        }
    }

    mod line_metadata {
        use super::*;

        /// A written line carrying shell-integration marks and a history timestamp.
        fn marked_grid() -> Grid {
            let mut grid = standalone_grid(4, 3, 0);
            grid.set_cell(0, 1, &GRID_DEFAULT_CELL);
            let line = grid.line_mut(1);
            line.set_flags(LineFlags::WRAPPED | LineFlags::OSC133);
            line.set_stored_time(7);
            line.set_marks(Osc133Marks {
                prompt_column: 1,
                command_column: 2,
                output_start_column: 3,
                output_end_column: 4,
                exit_status: 255,
            });
            grid
        }

        /// Given a marked line, when duplicated and its source cleared, then the copy keeps all metadata.
        #[test]
        fn duplicated_metadata_is_independent_of_the_source() {
            // Given
            let mut source = marked_grid();
            let mut target = Grid::new(Rc::clone(source.widths()), Rc::clone(source.character_table()), 4, 1, 0);

            // When
            target.duplicate_lines(0, &source, 1, 1);
            source.empty_line(1, Colour::Default);

            // Then
            let line = target.line(0);
            assert_eq!(line.flags(), LineFlags::WRAPPED | LineFlags::OSC133);
            assert_eq!(line.time(), 7);
            assert_eq!(
                line.marks()
                    .prompt_column,
                1
            );
            assert_eq!(
                line.marks()
                    .command_column,
                2
            );
            assert_eq!(
                line.marks()
                    .output_start_column,
                3
            );
            assert_eq!(
                line.marks()
                    .output_end_column,
                4
            );
            assert_eq!(
                line.marks()
                    .exit_status,
                255
            );
            assert_eq!(line.used_cell_count(), 1);
        }

        /// Given a marked wrapped predecessor, when the next line is cleared, then only its wrap flag is removed.
        #[test]
        fn clearing_the_next_line_preserves_shell_marks_and_time() {
            // Given
            let mut grid = marked_grid();

            // When
            grid.clear_lines(2, 1, Colour::Default);

            // Then
            let line = grid.line(1);
            assert_eq!(line.flags(), LineFlags::OSC133);
            assert_eq!(line.time(), 7);
            assert_eq!(
                line.marks()
                    .prompt_column,
                1
            );
            assert_eq!(
                line.marks()
                    .command_column,
                2
            );
            assert_eq!(
                line.marks()
                    .output_start_column,
                3
            );
            assert_eq!(
                line.marks()
                    .output_end_column,
                4
            );
            assert_eq!(
                line.marks()
                    .exit_status,
                255
            );
        }

        /// Given a marked destination predecessor, when moved down, then shell marks transfer without wrapping.
        #[test]
        fn moving_a_line_transfers_and_resets_metadata() {
            // Given
            let mut grid = marked_grid();

            // When
            grid.move_lines(2, 1, 1, Colour::Default);

            // Then
            let moved = grid.line(2);
            assert_eq!(moved.flags(), LineFlags::OSC133);
            assert_eq!(moved.time(), 7);
            assert_eq!(
                moved
                    .marks()
                    .exit_status,
                255
            );
            let emptied = grid.line(1);
            assert_eq!(emptied.flags(), LineFlags::empty());
            assert_eq!(emptied.time(), 0);
            assert_eq!(
                emptied
                    .marks()
                    .prompt_column,
                0
            );
            assert_eq!(
                emptied
                    .marks()
                    .command_column,
                0
            );
            assert_eq!(
                emptied
                    .marks()
                    .output_start_column,
                0
            );
            assert_eq!(
                emptied
                    .marks()
                    .output_end_column,
                0
            );
            assert_eq!(
                emptied
                    .marks()
                    .exit_status,
                0
            );
        }
    }

    /// Given two grids of one role, when lines are duplicated, then long character bytes survive.
    #[test]
    fn duplicate_lines_keeps_long_characters_of_one_role() {
        // Given
        let core = crate::app::core::test_support::test_core();
        let mut source = Grid::new(
            Rc::clone(
                core.mux_borrow()
                    .widths(),
            ),
            Rc::clone(
                core.format_borrow()
                    .characters(),
            ),
            4,
            1,
            0,
        );
        let mut target = Grid::new(Rc::clone(source.widths()), Rc::clone(source.character_table()), 4, 1, 0);
        let cell = Cell {
            character: Utf8Char::from_parts("😀".as_bytes(), 2),
            ..GRID_DEFAULT_CELL
        };
        source.set_cell(0, 0, &cell);

        // When
        target.duplicate_lines(0, &source, 0, 1);

        // Then
        assert_eq!(
            target
                .cell(0, 0)
                .character
                .as_bytes(),
            "😀".as_bytes()
        );
    }

    #[test]
    fn empty_and_wrapped_grid_ranges_follow_c_loop_and_line_flags() {
        let mut empty = standalone_grid(0, 0, 0);
        empty.clear_lines(0, u32::MAX, Colour::Default);
        empty.clear(0, 0, 1, 1, Colour::Default);
        empty.move_lines(1, 0, u32::MAX, Colour::Default);
        assert_eq!(
            empty
                .lines
                .len(),
            0
        );

        let mut grid = standalone_grid(4, 5, 0);
        grid.line_mut(2)
            .insert_flags(LineFlags::WRAPPED);
        // C's wrapped end is row 1: the loop from row 3 to row 1 is
        // empty, but the predecessor loses its wrap marker.
        grid.clear_lines(3, u32::MAX - 1, Colour::Default);
        assert!(
            !grid
                .line(2)
                .flags()
                .contains(LineFlags::WRAPPED)
        );
        grid.line_mut(2)
            .insert_flags(LineFlags::WRAPPED);
        grid.clear_lines(3, 0, Colour::Default);
        assert!(
            grid.line(2)
                .flags()
                .contains(LineFlags::WRAPPED)
        );
        grid.move_lines(2, 1, u32::MAX, Colour::Default);
        assert!(
            grid.line(2)
                .flags()
                .contains(LineFlags::WRAPPED)
        );
    }

    /// A cell read back after storing it at the start of a fresh grid, and
    /// whether the grid had to keep it as an extended entry.
    fn store_and_read(cell: &Cell) -> (Cell, bool) {
        let mut grid = standalone_grid(4, 1, 0);
        grid.set_cell(0, 0, cell);
        let read = grid.cell(0, 0);
        let extended = grid
            .line(0)
            .extended_cell_count()
            != 0;
        (read, extended)
    }

    fn default_cell() -> Cell {
        GRID_DEFAULT_CELL
    }

    #[test]
    fn packed_cells_keep_attributes_and_flags() {
        let mut cell = default_cell();
        cell.attributes = CellAttributes::BRIGHT | CellAttributes::CHARSET | CellAttributes::HIDDEN;
        cell.flags = CellFlags::SELECTED | CellFlags::NO_PALETTE;

        let (read, extended) = store_and_read(&cell);
        assert!(!extended);
        assert_eq!(read.attributes, cell.attributes);
        assert_eq!(read.flags, cell.flags);
    }

    /// The palette markers only describe the packed colour bytes, so they are
    /// consumed on read rather than showing up on the cell.
    #[test]
    fn packed_palette_colours_do_not_leak_entry_flags() {
        let mut cell = default_cell();
        cell.foreground = Colour::Palette(200);
        cell.background = Colour::Palette(17);

        let (read, extended) = store_and_read(&cell);
        assert!(!extended);
        assert_eq!(read.flags, CellFlags::empty());
        assert_eq!((read.foreground, read.background), (cell.foreground, cell.background));
    }

    /// Every colour encoding, with RGB sampled.
    fn sample_colours() -> Vec<Colour> {
        use crate::kernel::colour::ThemeColour;
        let mut colours = vec![Colour::Default, Colour::Terminal, Colour::Unset];
        colours.extend(AnsiColour::ALL.map(Colour::Basic));
        colours.extend(AnsiColour::ALL.map(Colour::Bright));
        colours.extend((0..=255).map(Colour::Palette));
        colours.extend(ThemeColour::ALL.map(Colour::Theme));
        colours.extend(
            [(0, 0, 0), (0xff, 0xff, 0xff), (0x12, 0x34, 0x56)]
                .map(|(red, green, blue)| Colour::Rgb(red, green, blue)),
        );
        colours
    }

    #[test]
    fn every_colour_survives_packed_and_extended_storage() {
        for colour in sample_colours() {
            // As in tmux, whose -1 has the RGB and theme flag bits set.
            let wide = matches!(colour, Colour::Rgb(..) | Colour::Theme(_) | Colour::Unset);

            let mut cell = default_cell();
            cell.foreground = colour;
            cell.background = colour;
            let (read, extended) = store_and_read(&cell);
            assert_eq!(
                (read.foreground, read.background, read.underline_colour),
                (colour, colour, Colour::Default),
                "{colour:?}"
            );
            assert_eq!(extended, wide, "{colour:?}");

            // Any underline colour but the default needs an extended entry.
            let mut cell = default_cell();
            cell.underline_colour = colour;
            let (read, extended) = store_and_read(&cell);
            assert_eq!(read.underline_colour, colour, "{colour:?}");
            assert_eq!(extended, colour != Colour::Default, "{colour:?}");
        }
    }

    /// `capture-pane -e` prints tmux's -1 as the default colours: SGR 39, 49
    /// and 59, since its theme flag bit sends it down the theme path.
    #[test]
    fn unset_is_captured_as_the_default_colours() {
        let mut last = default_cell();
        last.foreground = Colour::Basic(AnsiColour::Red);
        last.background = Colour::Basic(AnsiColour::Red);
        last.underline_colour = Colour::Palette(3);
        let mut cell = default_cell();
        cell.foreground = Colour::Unset;
        cell.background = Colour::Unset;
        cell.underline_colour = Colour::Unset;

        let mut has_link = false;
        let code = escape_sequences_between(&last, &cell, false, None, &mut has_link);
        assert_eq!(code, b"\x1b[39m\x1b[49m\x1b[59m");
    }

    #[test]
    fn cleared_cells_keep_their_background() {
        for colour in sample_colours() {
            let mut grid = standalone_grid(4, 1, 0);
            grid.set_cell(3, 0, &default_cell());
            grid.clear(1, 0, 1, 1, colour);
            let read = grid.cell(1, 0);
            assert_eq!((read.foreground, read.background), (Colour::Default, colour), "{colour:?}");
        }
    }

    #[test]
    fn extended_cells_keep_attributes_and_flags() {
        // Attributes above 0xff do not fit the packed entry's one byte.
        let mut cell = default_cell();
        cell.attributes = CellAttributes::DOUBLE_UNDERSCORE | CellAttributes::OVERLINE | CellAttributes::DIM;
        cell.flags = CellFlags::SELECTED | CellFlags::NO_PALETTE;

        let (read, extended) = store_and_read(&cell);
        assert!(extended);
        assert_eq!(read.attributes, cell.attributes);
        assert_eq!(read.flags, cell.flags);
    }

    #[test]
    fn the_cleared_flag_is_not_stored() {
        for attr in [CellAttributes::BRIGHT, CellAttributes::DASHED_UNDERSCORE] {
            let mut cell = default_cell();
            cell.attributes = attr;
            cell.flags = CellFlags::CLEARED | CellFlags::NO_PALETTE;

            let (read, _) = store_and_read(&cell);
            assert_eq!(read.flags, CellFlags::NO_PALETTE, "{attr:?}");
        }
    }

    #[test]
    fn tab_cells_keep_the_tab_flag_and_width() {
        let mut cell = default_cell();
        cell.set_tab(4);

        let (read, extended) = store_and_read(&cell);
        assert!(extended);
        assert_eq!(read.flags, CellFlags::TAB);
        assert_eq!(
            read.character
                .width(),
            4
        );
    }

    /// Owns the grid and the role options read by the word producer.
    struct GridFixture {
        grid: Grid,
        _options: MutexGuard<'static, ()>,
        core: CoreOwner,
    }

    impl GridFixture {
        fn core(&self) -> &CoreState {
            &self.core
        }

        fn new(width: u32, height: u32) -> Self {
            let guard = global_options_guard();
            let core = test_core();
            let options = core
                .mux_borrow()
                .globals()
                .global_session_options();
            let definition = OptionDef::find(b"word-separators").expect("word-separators is a known option");
            options
                .borrow_mut()
                .set_default(definition, None);
            Self {
                grid: standalone_grid(width, height, 0),
                _options: guard,
                core,
            }
        }

        fn write(&mut self, x: u32, y: u32, text: &[u8]) {
            for (offset, byte) in text
                .iter()
                .enumerate()
            {
                self.put(x + offset as u32, y, &[*byte], 1, CellFlags::empty());
            }
        }

        fn put(&mut self, x: u32, y: u32, bytes: &[u8], width: u8, flags: CellFlags) {
            let mut cell = GRID_DEFAULT_CELL;
            cell.character = Utf8Char::from_parts(bytes, width);
            cell.flags
                .insert(flags);
            self.grid
                .set_cell(x, y, &cell);
        }

        fn wrap(&mut self, y: u32) {
            self.grid
                .line_mut(y)
                .insert_flags(LineFlags::WRAPPED);
        }

        fn word(&self, x: u32, y: u32) -> Option<Vec<u8>> {
            let word_separators = self
                .core()
                .options(OptionOwner::GlobalSession)
                .string(b"word-separators");
            format_grid_word(&word_separators, &self.grid, x, y).map(Vec::from)
        }

        fn line(&self, y: u32) -> Option<Vec<u8>> {
            self.grid
                .line_text(y)
                .map(Vec::from)
        }
    }

    mod text_rules {
        use super::*;

        /// Given a separator at a wrapped row end, when read, then the following row starts the word.
        #[test]
        fn a_separator_at_a_wrapped_boundary_reads_the_next_word() {
            let mut fixture = GridFixture::new(4, 2);
            fixture.write(0, 0, b"abc-");
            fixture.wrap(0);
            fixture.write(0, 1, b"de");

            let word = fixture
                .grid
                .word_at(b"-", 3, 0)
                .unwrap();

            assert_eq!(word.as_slice(), b"de");
        }

        /// Given only padding cells, when a line is read, then no character was collected.
        #[test]
        fn a_padding_only_line_has_no_value() {
            let mut fixture = GridFixture::new(4, 1);
            for x in 0..4 {
                fixture
                    .grid
                    .set_padding(x, 0, Colour::Default);
            }

            let line = fixture
                .grid
                .line_text(0);

            assert!(line.is_none());
        }

        /// Given several padding columns, when read, then the linked character to their left supplies the URI.
        #[test]
        fn a_hyperlink_is_read_through_all_padding_columns() {
            with_linked_cell(|fixture, screen| {
                for x in 1..4 {
                    fixture
                        .grid
                        .set_padding(x, 0, Colour::Default);
                }

                let uri = fixture
                    .grid
                    .hyperlink_uri(
                        3,
                        0,
                        screen
                            .hyperlinks()
                            .unwrap(),
                    );

                assert_eq!(
                    uri.as_ref()
                        .map(|value| value.as_slice()),
                    Some(b"https://example.invalid/".as_slice())
                );
            });
        }

        /// Given custom separators and raw bytes, when read, then word and line extraction keep distinct rules.
        #[test]
        fn custom_word_separators_do_not_change_line_bytes() {
            // Given
            let mut fixture = GridFixture::new(8, 1);
            fixture.write(0, 0, b"a\xff-b");

            // When
            let word = fixture
                .grid
                .word_at(b"-", 1, 0)
                .unwrap();
            let line = fixture
                .grid
                .line_text(0)
                .unwrap();

            // Then
            assert_eq!(word.as_slice(), b"a\xff");
            assert_eq!(line.as_slice(), b"a\xff-b");
        }

        /// Given padding in the first column, when looking for a link, then no preceding character is read.
        #[test]
        fn leading_padding_has_no_hyperlink() {
            // Given
            let mut fixture = GridFixture::new(4, 1);
            fixture
                .grid
                .set_padding(0, 0, Colour::Default);
            let mut screen = Screen::default();
            screen.set_hyperlinks(Some(Hyperlinks::new(Rc::clone(
                fixture
                    .core()
                    .ui_borrow()
                    .hyperlinks(),
            ))));

            // When / Then
            assert!(
                fixture
                    .grid
                    .hyperlink_uri(
                        0,
                        0,
                        screen
                            .hyperlinks()
                            .unwrap()
                    )
                    .is_none()
            );
        }
    }

    mod history_boundary {
        use super::*;

        /// Given a word spanning history and the last visible row, when read, then wrapping stops at the grid end.
        #[test]
        fn wrapped_words_include_history_without_reading_past_the_last_row() {
            // Given
            let fixture = GridFixture::new(4, 2);
            let mut grid = standalone_grid(4, 2, 8);
            let mut cell = GRID_DEFAULT_CELL;
            cell.character = Utf8Char::from_byte(b'a');
            grid.set_cell(0, 0, &cell);
            grid.line_mut(0)
                .insert_flags(LineFlags::WRAPPED);
            grid.scroll_history(
                fixture
                    .core()
                    .ui_borrow()
                    .history_clock(),
                Colour::Default,
            );
            cell.character = Utf8Char::from_byte(b'b');
            grid.set_cell(0, 1, &cell);
            grid.line_mut(1)
                .insert_flags(LineFlags::WRAPPED);
            cell.character = Utf8Char::from_byte(b'c');
            grid.set_cell(0, 2, &cell);
            grid.line_mut(2)
                .insert_flags(LineFlags::WRAPPED);

            // When / Then
            let word_separators = fixture
                .core()
                .options(OptionOwner::GlobalSession)
                .string(b"word-separators");
            assert_eq!(
                format_grid_word(&word_separators, &grid, 0, 2)
                    .unwrap()
                    .as_slice(),
                b"abc"
            );
        }
    }

    #[test]
    fn a_word_is_the_run_of_cells_around_the_coordinate() {
        let mut grid = GridFixture::new(20, 2);
        grid.write(0, 0, b"one two three");
        assert_eq!(grid.word(5, 0), Some(b"two".to_vec()));
        assert_eq!(grid.word(0, 0), Some(b"one".to_vec()));
    }

    #[test]
    fn a_word_stops_at_a_separator() {
        let mut grid = GridFixture::new(20, 2);
        grid.write(0, 0, b"ab-cd ef");
        assert_eq!(grid.word(1, 0), Some(b"ab".to_vec()));
        assert_eq!(grid.word(4, 0), Some(b"cd".to_vec()));
    }

    #[test]
    fn a_coordinate_on_a_separator_reads_the_word_after_it() {
        let mut grid = GridFixture::new(20, 2);
        grid.write(0, 0, b"ab-cd");
        assert_eq!(grid.word(2, 0), Some(b"cd".to_vec()));
    }

    #[test]
    fn a_word_on_an_empty_grid_has_no_value() {
        let grid = GridFixture::new(20, 2);
        assert_eq!(grid.word(0, 0), None);
    }

    #[test]
    fn a_word_keeps_wide_and_combining_bytes_once() {
        let mut grid = GridFixture::new(20, 2);
        grid.put(0, 0, "你".as_bytes(), 2, CellFlags::empty());
        grid.grid
            .set_padding(1, 0, Colour::Default);
        grid.put(2, 0, "e\u{301}".as_bytes(), 1, CellFlags::empty());
        assert_eq!(
            grid.word(0, 0),
            Some(
                "你e\u{301}"
                    .as_bytes()
                    .to_vec()
            )
        );
        assert_eq!(
            grid.word(1, 0),
            Some(
                "你e\u{301}"
                    .as_bytes()
                    .to_vec()
            )
        );
    }

    #[test]
    fn a_word_follows_a_wrapped_line() {
        let mut grid = GridFixture::new(4, 3);
        grid.write(0, 0, b"abcd");
        grid.wrap(0);
        grid.write(0, 1, b"ef g");
        assert_eq!(grid.word(2, 0), Some(b"abcdef".to_vec()));
        assert_eq!(grid.word(0, 1), Some(b"abcdef".to_vec()));
    }

    #[test]
    fn a_word_does_not_cross_an_unwrapped_line() {
        let mut grid = GridFixture::new(4, 3);
        grid.write(0, 0, b"abcd");
        grid.write(0, 1, b"ef");
        assert_eq!(grid.word(0, 1), Some(b"ef".to_vec()));
    }

    #[test]
    fn a_line_is_read_up_to_its_last_used_cell() {
        let mut grid = GridFixture::new(20, 2);
        grid.write(0, 0, b"a b c");
        assert_eq!(grid.line(0), Some(b"a b c".to_vec()));
    }

    #[test]
    fn an_empty_line_has_no_value() {
        let grid = GridFixture::new(20, 2);
        assert_eq!(grid.line(0), None);
    }

    #[test]
    fn a_line_skips_padding_cells() {
        let mut grid = GridFixture::new(20, 2);
        grid.put(0, 0, "你".as_bytes(), 2, CellFlags::empty());
        grid.grid
            .set_padding(1, 0, Colour::Default);
        grid.put(2, 0, b"x", 1, CellFlags::empty());
        assert_eq!(
            grid.line(0),
            Some(
                "你x"
                    .as_bytes()
                    .to_vec()
            )
        );
    }

    #[test]
    fn a_line_reads_a_tab_cell_as_one_tab() {
        let mut grid = GridFixture::new(20, 2);
        grid.write(0, 0, b"a");
        let mut cell = GRID_DEFAULT_CELL;
        cell.set_tab(4);
        grid.grid
            .set_cell(1, 0, &cell);
        // The columns a tab covers are its padding, as they are on a screen.
        for x in 2..5 {
            grid.grid
                .set_padding(x, 0, Colour::Default);
        }
        grid.write(5, 0, b"b");
        assert_eq!(grid.line(0), Some(b"a\tb".to_vec()));
    }

    #[test]
    fn a_zero_size_cell_ends_the_value_without_removing_it() {
        let mut grid = GridFixture::new(20, 2);
        grid.write(0, 0, b"ab");
        grid.put(2, 0, b"", 2, CellFlags::empty());
        grid.write(3, 0, b"cd");
        assert_eq!(grid.line(0), Some(b"ab".to_vec()));
        assert_eq!(grid.word(0, 0), Some(b"ab".to_vec()));
    }

    #[test]
    fn a_leading_zero_size_cell_leaves_an_empty_value_rather_than_none() {
        let mut grid = GridFixture::new(20, 2);
        grid.put(0, 0, b"", 2, CellFlags::empty());
        grid.write(1, 0, b"cd");
        assert_eq!(grid.line(0), Some(Vec::new()));
        assert_eq!(grid.word(0, 0), Some(Vec::new()));
    }

    #[test]
    fn a_nul_byte_cell_ends_what_a_reader_sees() {
        let mut grid = GridFixture::new(20, 2);
        grid.write(0, 0, b"ab");
        grid.put(2, 0, b"\0", 1, CellFlags::empty());
        grid.write(3, 0, b"cd");
        assert_eq!(grid.line(0), Some(b"ab".to_vec()));
        assert_eq!(grid.word(0, 0), Some(b"ab".to_vec()));
    }

    fn with_linked_cell(body: impl FnOnce(&mut GridFixture, &Screen)) {
        let mut grid = GridFixture::new(20, 2);
        let mut screen = Screen::default();
        screen.set_hyperlinks(Some(Hyperlinks::new(Rc::clone(
            grid.core()
                .ui_borrow()
                .hyperlinks(),
        ))));
        let inner = screen
            .hyperlinks()
            .expect("the screen has a hyperlink registry")
            .put(b"https://example.invalid/", Some(b"id"));
        let mut cell = GRID_DEFAULT_CELL;
        cell.character
            .set_bytes(b"a");
        cell.link = inner;
        grid.grid
            .set_cell(0, 0, &cell);
        body(&mut grid, &screen);
    }

    #[test]
    fn a_hyperlink_is_read_from_the_cell_that_carries_it() {
        with_linked_cell(|grid, screen| {
            let uri = grid
                .grid
                .hyperlink_uri(
                    0,
                    0,
                    screen
                        .hyperlinks()
                        .unwrap(),
                );
            assert_eq!(
                uri.as_ref()
                    .map(|value| value.as_slice()),
                Some(b"https://example.invalid/".as_slice())
            );
        });
    }

    #[test]
    fn a_hyperlink_is_read_through_padding() {
        with_linked_cell(|grid, screen| {
            grid.grid
                .set_padding(1, 0, Colour::Default);
            let uri = grid
                .grid
                .hyperlink_uri(
                    1,
                    0,
                    screen
                        .hyperlinks()
                        .unwrap(),
                );
            assert_eq!(
                uri.as_ref()
                    .map(|value| value.as_slice()),
                Some(b"https://example.invalid/".as_slice())
            );
        });
    }

    #[test]
    fn a_cell_without_a_link_has_no_hyperlink() {
        with_linked_cell(|grid, screen| {
            let uri = grid
                .grid
                .hyperlink_uri(
                    5,
                    0,
                    screen
                        .hyperlinks()
                        .unwrap(),
                );
            assert!(uri.is_none(), "an unlinked cell produced a hyperlink");
        });
    }

    #[test]
    fn a_screen_without_hyperlinks_has_no_hyperlink() {
        let mut grid = GridFixture::new(20, 2);
        grid.write(0, 0, b"a");
        let screen = Screen::default();
        let uri = screen
            .hyperlinks()
            .and_then(|links| {
                grid.grid
                    .hyperlink_uri(0, 0, links)
            });
        assert!(uri.is_none(), "a screen with no links produced one");
    }

    mod value_growth {
        use super::*;

        const LINE_CELLS: usize = 2049;
        const URI_LEN: usize = 997;

        fn line_bytes() -> Vec<u8> {
            let mut bytes = vec![b'a'; LINE_CELLS - 1];
            bytes.push(0xff);
            bytes
        }

        /// Given a long raw line, when collected, then growth and termination preserve its visible bytes.
        #[test]
        fn long_lines_keep_raw_bytes_and_termination() {
            // Given
            let mut grid = GridFixture::new(LINE_CELLS as u32, 1);
            for (x, byte) in line_bytes()
                .into_iter()
                .enumerate()
            {
                grid.put(x as u32, 0, &[byte], 1, CellFlags::empty());
            }
            // When
            let bytes = grid
                .grid
                .line_text(0)
                .expect("a line of cells has a value");
            // Then
            assert_eq!(bytes, line_bytes(), "the line producer dropped raw bytes");
            assert_size_zero_sentinel_and_first_nul();
        }

        /// Given a long stored URI, when read from its cell, then the complete hyperlink is copied.
        #[test]
        fn long_hyperlinks_keep_the_complete_uri() {
            // Given
            let mut grid = GridFixture::new(4, 1);
            let mut screen = Screen::default();
            let uri = vec![b'h'; URI_LEN];
            screen.set_hyperlinks(Some(Hyperlinks::new(Rc::clone(
                grid.core()
                    .ui_borrow()
                    .hyperlinks(),
            ))));
            let inner = screen
                .hyperlinks()
                .expect("the screen has a hyperlink registry")
                .put(&uri, Some(b"id"));
            assert!(inner.is_some(), "the hyperlink registry rejected the URI");
            let mut cell = GRID_DEFAULT_CELL;
            cell.character
                .set_bytes(b"a");
            cell.link = inner;
            grid.grid
                .set_cell(0, 0, &cell);
            // When
            let bytes = grid
                .grid
                .hyperlink_uri(
                    0,
                    0,
                    screen
                        .hyperlinks()
                        .unwrap(),
                )
                .expect("the linked cell has a hyperlink");
            // Then
            assert_eq!(bytes, vec![b'h'; URI_LEN], "the hyperlink copy dropped bytes");
        }

        fn assert_size_zero_sentinel_and_first_nul() {
            let mut grid = standalone_grid(8, 1, 0);
            let mut cell = GRID_DEFAULT_CELL;
            cell.character = Utf8Char::from_parts(b"", 2);
            grid.set_cell(0, 0, &cell);
            cell.character = Utf8Char::from_parts(b"c", 1);
            grid.set_cell(1, 0, &cell);
            let leading = grid.line_text(0);
            assert_eq!(leading.map(Vec::from), Some(Vec::new()), "a leading zero-size cell removed the value");
            let mut grid = standalone_grid(8, 1, 0);
            for (x, bytes) in [b"a", b"b", b"\0", b"d"]
                .iter()
                .enumerate()
            {
                cell.character = Utf8Char::from_parts(*bytes, 1);
                grid.set_cell(x as u32, 0, &cell);
            }
            let cut = grid.line_text(0);
            assert_eq!(
                cut.map(Vec::from),
                Some(b"ab".to_vec()),
                "an embedded NUL did not end what a reader sees"
            );
        }
    }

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
            grid.view_scroll_region_up(
                core.ui_borrow()
                    .history_clock(),
                0,
                1,
                Colour::Default,
            );

            // When
            grid.view_delete_cells(1, 0, 2, Colour::Default);

            // Then
            assert_eq!(grid.view_string_cells(0, 0, 5), b"ade  ", "visible deletion changed");
            assert_eq!(
                grid.string_cells(0, 0, 3, None, GridStringFlags::empty(), None),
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
            grid.view_scroll_region_up(
                core.ui_borrow()
                    .history_clock(),
                0,
                1,
                Colour::Default,
            );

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

        grid.view_clear_history(
            _core
                .ui_borrow()
                .history_clock(),
            Colour::Default,
        );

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
        grid.view_clear_history(
            core.ui_borrow()
                .history_clock(),
            Colour::Default,
        );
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

    mod storage_snapshot {
        //! Differential corpus for the line storage.
        //!
        //! One scenario drives the public grid functions through cell writes (ASCII,
        //! wide with padding, combining, extended attributes and colours, links,
        //! tabs, cleared cells), area and line clears, cell and line moves, history
        //! scrolling, collection, trimming and removal, scroll regions, line
        //! duplication, reflow narrower and wider, and height changes. After each of
        //! its 19 steps it records every observable result: the grid counters, each
        //! line's flags, time and cell counts, every stored cell as `grid_get_cell`
        //! returns it, line length and limit, and `grid_string_cells` output plain,
        //! with escaped sequences, and with empty cells trimmed.
        //!
        //! The digest was taken on the C-layout storage (raw `linedata`, `celldata`
        //! and `extddata` arrays) before lines became owned vectors; the
        //! representation change must leave it untouched.

        use super::super::*;
        use crate::app::core::CoreState;
        use crate::emulator::test_support::grid::standalone_grid;
        use crate::kernel::colour::{AnsiColour, ThemeColour};
        use crate::kernel::link::LinkId;
        use core::fmt::Write as _;

        /// SHA-256 of the recorded corpus (1,370 lines of text, 19 steps).
        const CORPUS_SHA256: &str = "5916deb80a1c78d4203a4c59d3b7c7de22ecd7245e6347800116aec031613e75";

        fn cell_with(bytes: &[u8], width: u8) -> Cell {
            let mut cell = GRID_DEFAULT_CELL;
            cell.character = Utf8Char::from_parts(bytes, width);
            cell
        }

        /// The per-line counts: columns used, cells stored and extended cells.
        fn line_counts(grid: &Grid, y: u32) -> (u32, u32, u32) {
            let line = grid.line(y);
            (line.used_cell_count(), line.stored_cell_count(), line.extended_cell_count())
        }

        fn line_string(grid: &mut Grid, y: u32, flags: GridStringFlags) -> String {
            let mut last_cell = DEFAULT_CELL;
            let width = grid.width;
            let bytes = grid.string_cells(0, y, width + 4, Some(&mut last_cell), flags, None);
            // Not `str::escape_debug`: newer std also escapes combining marks, which
            // would make the recorded digest depend on the toolchain.
            let mut escaped = String::new();
            for character in String::from_utf8_lossy(&bytes).chars() {
                if character.is_control() || matches!(character, '\\' | '\'' | '"') {
                    escaped.extend(character.escape_default());
                } else {
                    escaped.push(character);
                }
            }
            escaped
        }

        fn record(out: &mut String, label: &str, grid: &mut Grid) {
            writeln!(
                    out,
                    "== {label}: sx={} sy={} hsize={} hscrolled={} hlimit={} flags={} added={} collected={} generation={}",
                    grid.width, grid.height, grid.history_size, grid.history_scrolled, grid.history_limit,
                    grid.flags.bits(), grid.scroll_added, grid.scroll_collected, grid.scroll_generation
                )
                .unwrap();
            for y in 0..grid.history_size + grid.height {
                let line = grid.line(y);
                let (used, size, extended) = line_counts(grid, y);
                writeln!(
                        out,
                        "line {y}: flags={:#x} time={} used={used} size={size} extended={extended} length={} limit={}",
                        line.flags().bits(), line.time(), grid.line_length(y), grid.line_limit(y)
                    )
                    .unwrap();
                for x in 0..size {
                    let cell = grid.cell(x, y);
                    writeln!(
                        out,
                        "  {x}: {:02x?} w={} attr={:#x} flags={:#x} fg={} bg={} us={} link={}",
                        cell.character
                            .as_bytes(),
                        cell.character
                            .width(),
                        cell.attributes
                            .bits(),
                        cell.flags
                            .bits(),
                        i32::from(cell.foreground),
                        i32::from(cell.background),
                        i32::from(cell.underline_colour),
                        cell.link
                            .map_or(0, u32::from)
                    )
                    .unwrap();
                }
                writeln!(out, "  plain: {}", line_string(grid, y, GridStringFlags::empty())).unwrap();
                writeln!(
                    out,
                    "  sequences: {}",
                    line_string(grid, y, GridStringFlags::WITH_SEQUENCES | GridStringFlags::ESCAPE_SEQUENCES,)
                )
                .unwrap();
                writeln!(
                    out,
                    "  trimmed: {}",
                    line_string(grid, y, GridStringFlags::EMPTY_CELLS | GridStringFlags::TRIM_SPACES,)
                )
                .unwrap();
            }
        }

        fn write_text(grid: &mut Grid, x: u32, y: u32, cell: &Cell, text: &[u8]) {
            grid.set_cells(x, y, cell, text);
        }

        /// The history bookkeeping `screen_resize_y` does around the grid calls.
        fn resize_height(grid: &mut Grid, sy: u32) {
            let old = grid.height;
            if sy < old {
                grid.history_scrolled += old - sy;
                grid.history_size += old - sy;
            }
            grid.set_line_count(grid.history_size + sy);
            if sy > old {
                let needed = sy - old;
                let available = grid
                    .history_scrolled
                    .min(needed);
                grid.history_scrolled -= available;
                grid.history_size -= available;
                for y in grid.history_size + sy - (needed - available)..grid.history_size + sy {
                    grid.empty_line(y, Colour::Default);
                }
            }
            grid.height = sy;
        }

        fn scenario(core: &CoreState, out: &mut String) {
            let mut grid = standalone_grid(8, 4, 6);
            let plain = GRID_DEFAULT_CELL;

            // Step 1: every kind of cell.
            write_text(&mut grid, 0, 0, &plain, b"hello");
            grid.set_cell(5, 0, &cell_with("世".as_bytes(), 2));
            grid.set_padding(6, 0, Colour::Default);
            grid.set_cell(0, 1, &cell_with("e\u{301}".as_bytes(), 1));
            let mut overline = cell_with(b"o", 1);
            overline.attributes = CellAttributes::OVERLINE | CellAttributes::BRIGHT;
            grid.set_cell(1, 1, &overline);
            let mut rgb = cell_with(b"r", 1);
            rgb.foreground = Colour::Rgb(1, 2, 3);
            grid.set_cell(2, 1, &rgb);
            let mut palette = cell_with(b"p", 1);
            palette.background = Colour::Palette(200);
            palette.foreground = Colour::Bright(AnsiColour::Green);
            grid.set_cell(3, 1, &palette);
            let mut underline = cell_with(b"u", 1);
            underline.attributes = CellAttributes::CURLY_UNDERSCORE;
            underline.underline_colour = Colour::Palette(9);
            grid.set_cell(4, 1, &underline);
            let mut linked = cell_with(b"l", 1);
            linked.link = LinkId::try_from(3).ok();
            grid.set_cell(5, 1, &linked);
            let mut tab = plain;
            tab.set_tab(2);
            grid.set_cell(6, 1, &tab);
            grid.set_padding(7, 1, Colour::Default);
            let mut basic = plain;
            basic.foreground = Colour::Basic(AnsiColour::Red);
            basic.attributes = CellAttributes::BRIGHT | CellAttributes::CHARSET;
            write_text(&mut grid, 0, 2, &basic, b"abc\\q");
            let mut cleared = cell_with(b" ", 1);
            cleared.flags = CellFlags::CLEARED;
            grid.set_cell(5, 2, &cleared);
            let mut extended_text = plain;
            extended_text.foreground = Colour::Rgb(9, 8, 7);
            write_text(&mut grid, 1, 3, &extended_text, b"xyz");
            record(out, "filled", &mut grid);

            // Step 2: area clears in default, palette and RGB backgrounds.
            grid.clear(2, 1, 3, 1, Colour::Palette(5));
            grid.clear(1, 2, 2, 1, Colour::Rgb(4, 5, 6));
            grid.clear(6, 0, 4, 1, Colour::Default);
            grid.clear(0, 3, 8, 1, Colour::Basic(AnsiColour::Blue));
            record(out, "cleared", &mut grid);

            // Step 3: cell moves both ways.
            grid.move_cells(3, 0, 0, 4, Colour::Basic(AnsiColour::Blue));
            grid.move_cells(0, 2, 1, 5, Colour::Default);
            record(out, "cells moved", &mut grid);

            // Step 4: overlapping line moves down and up.
            grid.move_lines(1, 0, 2, Colour::Palette(9));
            grid.move_lines(0, 2, 2, Colour::Default);
            record(out, "lines moved", &mut grid);

            // Step 5: history scrolling past the limit, collecting as tmux does.
            for row in 0..10u8 {
                let y = grid.history_size + grid.height - 1;
                let mut row_cell = plain;
                if row % 3 == 0 {
                    row_cell.foreground = Colour::Rgb(row, 0, 0);
                }
                write_text(&mut grid, 0, y, &row_cell, &[b'r', b'0' + row, b' ', b'x']);
                if row % 2 != 0 {
                    grid.line_mut(y)
                        .insert_flags(LineFlags::WRAPPED);
                }
                let bg = if row % 2 == 0 {
                    Colour::Default
                } else {
                    Colour::Palette(2)
                };
                if grid.history_size >= grid.history_limit {
                    grid.collect_history(false);
                }
                grid.scroll_history(
                    core.ui_borrow()
                        .history_clock(),
                    bg,
                );
            }
            assert_eq!((grid.history_size, grid.scroll_added, grid.scroll_collected), (6, 10, 4));
            record(out, "scrolled", &mut grid);

            // Step 6: a scroll region moving its top line into history.
            let history_size = grid.history_size;
            write_text(&mut grid, 0, history_size + 1, &basic, b"region");
            grid.scroll_history_region(
                core.ui_borrow()
                    .history_clock(),
                history_size + 1,
                history_size + 3,
                Colour::Rgb(7, 7, 7),
            );
            record(out, "scroll region", &mut grid);

            // Step 7: collect everything above the limit.
            grid.collect_history(true);
            record(out, "collected", &mut grid);

            // Step 8: duplicate the visible lines into another grid.
            let mut copy = Grid::new(Rc::clone(grid.widths()), Rc::clone(grid.character_table()), 8, 4, 0);
            copy.duplicate_lines(0, &grid, grid.history_size, 4);
            record(out, "duplicate", &mut copy);
            let mut again = Grid::new(Rc::clone(copy.widths()), Rc::clone(copy.character_table()), 8, 4, 0);
            again.duplicate_lines(0, &copy, 0, 4);
            assert!(copy.has_same_cells(&again));
            writeln!(out, "compare: {}", i32::from(!copy.has_same_cells(&again))).unwrap();
            drop(again);

            // Step 9: wrap positions before reflowing.
            for (x, y) in [(0, 0), (2, 3), (7, grid.history_size + 1)] {
                let (wx, wy) = grid.wrap_position(x, y);
                let (ux, uy) = grid.unwrap_position(wx, wy);
                writeln!(out, "wrap {x},{y} -> {},{wy} -> {ux},{uy}", wx.unwrap_or(u32::MAX)).unwrap();
            }

            // Steps 10-12: reflow narrower, wider, and back.
            for sx in [5, 11, 8] {
                grid.width = sx;
                grid.reflow(sx);
                record(out, &format!("reflow {sx}"), &mut grid);
            }

            // Steps 13-14: shrink then grow the height.
            resize_height(&mut grid, 2);
            record(out, "height 2", &mut grid);
            resize_height(&mut grid, 6);
            record(out, "height 6", &mut grid);

            // Step 15: remove history from the bottom, as resize-pane -T does.
            grid.remove_history(1);
            record(out, "history removed", &mut grid);

            // Step 16: clear whole lines to a colour.
            let history_size = grid.history_size;
            grid.clear_lines(history_size, 2, Colour::Palette(4));
            record(out, "lines cleared", &mut grid);

            // Step 17: an extended line compacted on the way into history.
            let y = grid.history_size;
            grid.set_cell(0, y, &overline);
            grid.set_cell(0, y, &plain);
            grid.set_cell(1, y, &rgb);
            grid.scroll_history(
                core.ui_borrow()
                    .history_clock(),
                Colour::Default,
            );
            record(out, "compacted", &mut grid);

            // Step 18: clear the history.
            grid.clear_history();
            record(out, "history cleared", &mut grid);

            // Step 19: a zero-height grid grows lines through reflow.
            let mut empty = standalone_grid(3, 0, 0);
            empty.reflow(2);
            record(out, "empty reflow", &mut empty);
            drop(empty);

            drop(copy);
            drop(grid);
        }

        fn sha256_hex(data: &[u8]) -> String {
            // Wraps like C: SHA-256 addition is modulo 2^32.
            const ROUND: [u32; 64] = [
                0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
                0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
                0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
                0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
                0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
                0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
                0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
                0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
            ];
            let mut state: [u32; 8] =
                [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
            let mut message = data.to_vec();
            message.push(0x80);
            while message.len() % 64 != 56 {
                message.push(0);
            }
            message.extend_from_slice(&(data.len() as u64 * 8).to_be_bytes());
            for block in message
                .as_chunks::<64>()
                .0
            {
                let mut words = [0u32; 64];
                for (word, bytes) in words
                    .iter_mut()
                    .zip(
                        block
                            .as_chunks::<4>()
                            .0,
                    )
                {
                    *word = u32::from_be_bytes(*bytes);
                }
                for i in 16..64 {
                    let s0 =
                        words[i - 15].rotate_right(7) ^ words[i - 15].rotate_right(18) ^ (words[i - 15] >> 3);
                    let s1 =
                        words[i - 2].rotate_right(17) ^ words[i - 2].rotate_right(19) ^ (words[i - 2] >> 10);
                    words[i] = words[i - 16]
                        .wrapping_add(s0)
                        .wrapping_add(words[i - 7])
                        .wrapping_add(s1);
                }
                let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
                for i in 0..64 {
                    let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                    let choice = (e & f) ^ (!e & g);
                    let t1 = h
                        .wrapping_add(s1)
                        .wrapping_add(choice)
                        .wrapping_add(ROUND[i])
                        .wrapping_add(words[i]);
                    let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                    let majority = (a & b) ^ (a & c) ^ (b & c);
                    h = g;
                    g = f;
                    f = e;
                    e = d.wrapping_add(t1);
                    d = c;
                    c = b;
                    b = a;
                    a = t1.wrapping_add(s0.wrapping_add(majority));
                }
                for (word, add) in state
                    .iter_mut()
                    .zip([a, b, c, d, e, f, g, h])
                {
                    *word = word.wrapping_add(add);
                }
            }
            state
                .iter()
                .map(|word| format!("{word:08x}"))
                .collect()
        }

        /// SHA-256 of the reflow corpus taken before reflow moved from line
        /// pointers to line indices.
        const REFLOW_SHA256: &str = "24082cd18c410e00c5d8b45956cdd005670e4d013abdb419ab4431aaa31e8147";

        /// Lines that exercise every reflow path: plain, wrapped chains (with an
        /// empty wrapped line inside), wide characters and tabs (extended lines),
        /// and history with a scrolled-back position.
        fn reflow_scenario(core: &CoreState, out: &mut String) {
            let mut grid = standalone_grid(10, 6, 40);
            let plain = GRID_DEFAULT_CELL;
            let wide = cell_with("世".as_bytes(), 2);
            let rows: [&[u8]; 6] = [
                b"short",
                b"exactly-10",
                b"wrapped-start",
                b"",
                b"tail",
                b"a much longer line that wraps several times",
            ];
            // Each row is written to the top visible line and scrolled into history.
            for (row, text) in rows
                .iter()
                .enumerate()
            {
                let y = grid.history_size;
                write_text(&mut grid, 0, y, &plain, text);
                if (2..=4).contains(&row) {
                    grid.line_mut(y)
                        .insert_flags(LineFlags::WRAPPED);
                }
                grid.scroll_history(
                    core.ui_borrow()
                        .history_clock(),
                    Colour::Default,
                );
            }
            for y in 0..3 {
                let y = grid.history_size + y;
                write_text(&mut grid, 0, y, &plain, b"ab");
                for x in 0..3 {
                    grid.set_cell(2 + x * 2, y, &wide);
                    grid.set_padding(3 + x * 2, y, Colour::Default);
                }
                if y == grid.history_size {
                    let mut tab = plain;
                    tab.set_tab(2);
                    grid.set_cell(8, y, &tab);
                    grid.set_padding(9, y, Colour::Default);
                }
                if y != grid.history_size + 2 {
                    grid.line_mut(y)
                        .insert_flags(LineFlags::WRAPPED);
                }
            }
            let visible_y = grid.history_size + 3;
            write_text(&mut grid, 0, visible_y, &plain, b"visible");
            grid.history_scrolled = 4;
            record(out, "start", &mut grid);
            for sx in (1..=14).chain([7, 10]) {
                grid.width = sx;
                grid.reflow(sx);
                record(out, &format!("reflow {sx}"), &mut grid);
            }
            drop(grid);
        }

        /// SHA-256 of the string corpus taken while the strings were still
        /// assembled with `strlcat` into fixed C buffers.
        const STRINGS_SHA256: &str = "952509fd473bc3030d52091d82c3acd083ddd86c954f9c99b36a79ff7c930a84";

        fn line_flags_text(flags: i32) -> Vec<u8> {
            LineFlags::from_bits_retain(flags as u16)
                .names()
                .into_bytes()
        }

        fn cell_flags_text(flags: CellFlags) -> Vec<u8> {
            flags
                .names()
                .into_bytes()
        }

        fn attributes_text(attributes: CellAttributes) -> Vec<u8> {
            attributes
                .names()
                .into_bytes()
        }

        fn sgr_code(last: &Cell, cell: &Cell, flags: GridStringFlags) -> Vec<u8> {
            let escape = flags.contains(GridStringFlags::ESCAPE_SEQUENCES);
            let mut has_link = false;
            escape_sequences_between(last, cell, escape, None, &mut has_link)
        }

        /// Every flag and attribute name list, and the SGR code between pairs
        /// of sampled cells, plain and escaped.
        fn strings_corpus() -> String {
            let mut out = String::new();
            for flags in 0..0x200 {
                let text = line_flags_text(flags);
                writeln!(out, "line {flags:#x}: {}", String::from_utf8_lossy(&text)).unwrap();
            }
            for bits in 0..=u8::MAX {
                let text = cell_flags_text(CellFlags::from_bits_retain(bits));
                writeln!(out, "cell {bits:#x}: {}", String::from_utf8_lossy(&text)).unwrap();
            }
            for bits in 0..0x8000 {
                let text = attributes_text(CellAttributes::from_bits_retain(bits));
                writeln!(out, "attr {bits:#x}: {}", String::from_utf8_lossy(&text)).unwrap();
            }
            let attribute_samples = [
                CellAttributes::empty(),
                CellAttributes::BRIGHT | CellAttributes::ITALICS,
                CellAttributes::CHARSET,
                CellAttributes::all(),
                CellAttributes::CURLY_UNDERSCORE | CellAttributes::OVERLINE,
            ];
            let colour_samples = [
                Colour::Default,
                Colour::Terminal,
                Colour::Unset,
                Colour::Basic(AnsiColour::Red),
                Colour::Bright(AnsiColour::Cyan),
                Colour::Palette(200),
                Colour::Rgb(1, 2, 3),
                Colour::Theme(ThemeColour::ALL[0]),
            ];
            let mut cells = Vec::new();
            for attributes in attribute_samples {
                for (i, colour) in colour_samples
                    .into_iter()
                    .enumerate()
                {
                    let mut cell = GRID_DEFAULT_CELL;
                    cell.attributes = attributes;
                    cell.foreground = colour;
                    cell.background = colour_samples[(i + 3) % colour_samples.len()];
                    cell.underline_colour = colour_samples[(i + 5) % colour_samples.len()];
                    cells.push(cell);
                }
            }
            for (a, last) in cells
                .iter()
                .enumerate()
            {
                for (b, cell) in cells
                    .iter()
                    .enumerate()
                {
                    for flags in [GridStringFlags::empty(), GridStringFlags::ESCAPE_SEQUENCES] {
                        let code = sgr_code(last, cell, flags);
                        writeln!(out, "code {a}->{b} {}: {:?}", flags.bits(), bstr::BStr::new(&code)).unwrap();
                    }
                }
            }
            out
        }

        #[test]
        fn strings_corpus_matches_the_recorded_digest() {
            let out = strings_corpus();
            assert_eq!(sha256_hex(out.as_bytes()), STRINGS_SHA256);
        }

        #[test]
        fn reflow_corpus_matches_the_recorded_digest() {
            let _core = crate::app::core::test_support::test_core();
            let mut out = String::new();
            reflow_scenario(&_core, &mut out);
            assert_eq!(sha256_hex(out.as_bytes()), REFLOW_SHA256);
        }

        #[test]
        fn sha256_matches_the_standard_vector() {
            assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        }

        #[test]
        fn storage_corpus_matches_the_c_layout_digest() {
            let _core = crate::app::core::test_support::test_core();
            let mut out = String::new();
            scenario(&_core, &mut out);
            // A few results spelled out, so a digest change points somewhere.
            assert!(
                out.contains("line 0: flags=0x2 time=0 used=7 size=8 extended=1 length=7 limit=5\n"),
                "{out}"
            );
            assert!(
                out.contains("line 1: flags=0x102 time=0 used=8 size=8 extended=6 length=8 limit=6\n"),
                "{out}"
            );
            assert!(out.contains("  plain: hello世\n"), "{out}");
            assert!(
                out.contains(
                    "== collected: sx=8 sy=4 hsize=6 hscrolled=6 hlimit=6 flags=1 added=11 collected=5"
                ),
                "{out}"
            );
            assert!(out.contains("== reflow 5: sx=5 sy=4 hsize=7 hscrolled=7"), "{out}");
            assert_eq!(
                out.lines()
                    .count(),
                1370
            );
            assert_eq!(sha256_hex(out.as_bytes()), CORPUS_SHA256);
        }
    }
}
