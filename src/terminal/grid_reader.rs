//! Copy-mode cursor motions over a grid: by character, line, word, jump
//! target and indentation, following wrapped lines where tmux does.

use std::ffi::CStr;
use std::ptr;

use crate::platform::libc_bindings::u_int;
use crate::terminal::grid::{
    Cell, CellFlags, Grid, LineFlags, grid_get_cell, grid_in_set, grid_line_length, grid_line_limit,
};
use crate::terminal::utf8::Utf8Char;

/// A cursor moving over a grid for copy mode (tmux `struct grid_reader`).
///
/// Coordinates are absolute: row 0 is the oldest history line.
pub struct GridReader<'a> {
    grid: &'a Grid,
    cursor_x: u_int,
    cursor_y: u_int,
}

impl<'a> GridReader<'a> {
    /// What the word motions skip between words.
    pub const WHITESPACE: &'static CStr = c"\t ";

    #[inline]
    #[must_use]
    pub fn new(grid: &'a Grid, cursor_x: u_int, cursor_y: u_int) -> Self {
        Self {
            grid,
            cursor_x,
            cursor_y,
        }
    }

    /// The cursor as `(x, y)`.
    #[inline]
    #[must_use]
    pub fn cursor(&self) -> (u_int, u_int) {
        (self.cursor_x, self.cursor_y)
    }

    /// Moves right one character, skipping padding. The line ends at its last
    /// character, or one column later with `one_more`, or at the grid width
    /// with `all`; with `wrap`, moving past the end goes to the next line.
    pub fn cursor_right(&mut self, wrap: bool, all: bool, one_more: bool) {
        let line_end = if all {
            self.grid
                .width
        } else if one_more {
            self.line_length()
        } else {
            self.line_limit()
        };

        if wrap && self.cursor_x >= line_end && self.cursor_y < self.last_line() {
            self.cursor_start_of_line(false);
            self.cursor_down();
        } else if self.cursor_x < line_end {
            self.cursor_x += 1;
            while self.cursor_x < line_end && self.is_padding(self.cursor_x, self.cursor_y) {
                self.cursor_x += 1;
            }
        }
    }

    /// Moves left one character. At the start of a line it goes to the end of
    /// the previous one if that line wrapped, or always with `wrap`.
    pub fn cursor_left(&mut self, wrap: bool) {
        self.back_off_padding();

        if self.cursor_x == 0 && self.cursor_y > 0 && (wrap || self.is_wrapped(self.cursor_y - 1)) {
            self.cursor_up();
            self.cursor_end_of_line(false, false);
        } else if self.cursor_x > 0 {
            self.cursor_x -= 1;
        }
    }

    pub fn cursor_down(&mut self) {
        if self.cursor_y < self.last_line() {
            self.cursor_y += 1;
        }
        self.back_off_padding();
    }

    pub fn cursor_up(&mut self) {
        if self.cursor_y > 0 {
            self.cursor_y -= 1;
        }
        self.back_off_padding();
    }

    /// Moves to column 0; with `wrap`, of the first line of a wrapped run.
    pub fn cursor_start_of_line(&mut self, wrap: bool) {
        if wrap {
            while self.cursor_y > 0 && self.is_wrapped(self.cursor_y - 1) {
                self.cursor_y -= 1;
            }
        }
        self.cursor_x = 0;
    }

    /// Moves past the last character, or to the grid width with `all`; with
    /// `wrap`, on the last line of a wrapped run.
    pub fn cursor_end_of_line(&mut self, wrap: bool, all: bool) {
        if wrap {
            let last_line = self.last_line();
            while self.cursor_y < last_line && self.is_wrapped(self.cursor_y) {
                self.cursor_y += 1;
            }
        }
        self.cursor_x = if all {
            self.grid
                .width
        } else {
            self.line_length()
        };
    }

    /// Columns the character under the cursor covers if it is in `set`,
    /// otherwise 0; see [`grid_in_set`].
    #[must_use]
    pub fn in_set(&self, set: &CStr) -> u_int {
        self.in_set_at(self.cursor_x, self.cursor_y, set)
    }

    /// Moves to the start of the next word: past the rest of the current word
    /// (a run of separators or of other characters), then past whitespace.
    pub fn cursor_next_word(&mut self, separators: &CStr) {
        let mut line_end = self.word_line_end();
        if !self.wrap_to_next_line(&mut line_end) {
            return;
        }

        if self.in_set(Self::WHITESPACE) == 0 {
            if self.in_set(separators) != 0 {
                self.skip_run(&mut line_end, |reader| reader.at_separator(separators));
            } else {
                self.skip_run(&mut line_end, |reader| reader.at_letter(separators));
            }
        }

        // Whitespace is skipped a whole character at a time; a tab covers
        // several columns.
        while self.wrap_to_next_line(&mut line_end) {
            let width = self.in_set(Self::WHITESPACE);
            if width == 0 {
                break;
            }
            self.cursor_x += width;
        }
    }

    /// Moves just past the end of the next word, skipping whitespace first.
    pub fn cursor_next_word_end(&mut self, separators: &CStr) {
        let mut line_end = self.word_line_end();
        while self.wrap_to_next_line(&mut line_end) {
            if self.in_set(Self::WHITESPACE) != 0 {
                self.cursor_x += 1;
            } else if self.in_set(separators) != 0 {
                self.skip_run(&mut line_end, |reader| reader.at_separator(separators));
                return;
            } else {
                self.skip_run(&mut line_end, |reader| reader.at_letter(separators));
                return;
            }
        }
    }

    /// Moves to the start of the previous word, or of the current one when the
    /// cursor is inside it and not `already` at its start. With `stop_at_eol`
    /// (emacs keys), a line ending in whitespace stops the search at its end.
    pub fn cursor_previous_word(&mut self, separators: &CStr, already: bool, stop_at_eol: bool) {
        // Step 1: find the word to move to and whether it is made of separators.
        let word_is_letters = if already || self.in_set(Self::WHITESPACE) != 0 {
            loop {
                if self.cursor_x > 0 {
                    self.cursor_x -= 1;
                    if self.in_set(Self::WHITESPACE) == 0 {
                        break self.in_set(separators) == 0;
                    }
                    continue;
                }
                if self.cursor_y == 0 {
                    return;
                }
                self.cursor_up();
                self.cursor_end_of_line(false, false);
                if stop_at_eol && self.cursor_x > 0 && self.line_ends_in_whitespace() {
                    break false;
                }
            }
        } else {
            self.in_set(separators) == 0
        };

        // Step 2: walk back while still in that word, across wrapped lines, and
        // stop on its first character.
        loop {
            let (word_x, word_y) = self.cursor();
            if self.cursor_x == 0 {
                if self.cursor_y == 0 || !self.is_wrapped(self.cursor_y - 1) {
                    return;
                }
                self.cursor_up();
                self.cursor_end_of_line(false, true);
            }
            if self.cursor_x > 0 {
                self.cursor_x -= 1;
            }
            let still_in_word =
                self.in_set(Self::WHITESPACE) == 0 && (self.in_set(separators) == 0) == word_is_letters;
            if !still_in_word {
                self.cursor_x = word_x;
                self.cursor_y = word_y;
                return;
            }
        }
    }

    /// Moves forward to the next cell holding `target`, from the cursor on and
    /// through wrapped lines only. Returns whether one was found; the cursor
    /// does not move otherwise.
    pub fn cursor_jump(&mut self, target: &Utf8Char) -> bool {
        let last_line = self.last_line();
        let mut start_x = self.cursor_x;
        for y in self.cursor_y..=last_line {
            for x in start_x..self.line_length_at(y) {
                if cell_matches(&self.cell(x, y), target) {
                    self.cursor_x = x;
                    self.cursor_y = y;
                    return true;
                }
            }
            if y == last_line || !self.is_wrapped(y) {
                return false;
            }
            start_x = 0;
        }
        false
    }

    /// Like [`Self::cursor_jump`] but backwards, from the cursor itself.
    pub fn cursor_jump_back(&mut self, target: &Utf8Char) -> bool {
        let mut y = self.cursor_y;
        let mut end_x = self.cursor_x + 1;
        loop {
            for x in (0..end_x).rev() {
                if cell_matches(&self.cell(x, y), target) {
                    self.cursor_x = x;
                    self.cursor_y = y;
                    return true;
                }
            }
            if y == 0 || !self.is_wrapped(y - 1) {
                return false;
            }
            y -= 1;
            end_x = self.line_length_at(y);
        }
    }

    /// Moves to the first character of the wrapped run that is not
    /// indentation; stays put if there is none.
    pub fn cursor_back_to_indentation(&mut self) {
        let last_line = self.last_line();
        let (old_x, old_y) = self.cursor();
        self.cursor_start_of_line(true);

        for y in self.cursor_y..=last_line {
            for x in 0..self.line_length_at(y) {
                if !is_indentation(&self.cell(x, y)) {
                    self.cursor_x = x;
                    self.cursor_y = y;
                    return;
                }
            }
            if !self.is_wrapped(y) {
                break;
            }
        }
        self.cursor_x = old_x;
        self.cursor_y = old_y;
    }

    /// The grid for the C-shaped `grid_*` readers: they take `*mut Grid` but
    /// only read through it, so a pointer from `&grid` is enough.
    #[inline]
    fn grid_pointer(&self) -> *mut Grid {
        ptr::from_ref(self.grid).cast_mut()
    }

    fn cell(&self, x: u_int, y: u_int) -> Cell {
        let mut cell = Cell::default();
        // SAFETY: see `grid_pointer`; `cell` is a live local.
        unsafe { grid_get_cell(self.grid_pointer(), x, y, &mut cell) };
        cell
    }

    #[inline]
    fn is_padding(&self, x: u_int, y: u_int) -> bool {
        self.cell(x, y)
            .flags
            .contains(CellFlags::PADDING)
    }

    #[inline]
    fn is_wrapped(&self, y: u_int) -> bool {
        self.grid
            .line(y)
            .flags
            .contains(LineFlags::WRAPPED)
    }

    /// The last visible line.
    #[inline]
    fn last_line(&self) -> u_int {
        // Wraps like C: an empty grid's last line is the unsigned maximum.
        self.grid
            .history_size
            .wrapping_add(
                self.grid
                    .height,
            )
            .wrapping_sub(1)
    }

    fn line_length(&self) -> u_int {
        self.line_length_at(self.cursor_y)
    }

    fn line_length_at(&self, y: u_int) -> u_int {
        // SAFETY: see `grid_pointer`.
        unsafe { grid_line_length(self.grid_pointer(), y) }
    }

    /// Column of the last character on the cursor's line.
    fn line_limit(&self) -> u_int {
        // SAFETY: see `grid_pointer`.
        unsafe { grid_line_limit(self.grid_pointer(), self.cursor_y) }
    }

    /// Moves left off padding onto the wide character it belongs to.
    fn back_off_padding(&mut self) {
        while self.cursor_x > 0 && self.is_padding(self.cursor_x, self.cursor_y) {
            self.cursor_x -= 1;
        }
    }

    fn in_set_at(&self, x: u_int, y: u_int, set: &CStr) -> u_int {
        // SAFETY: see `grid_pointer`; `set` is NUL-terminated.
        unsafe { grid_in_set(self.grid_pointer(), x, y, set.as_ptr()) as u_int }
    }

    /// Whether the character before the cursor, the last on its line, is whitespace.
    fn line_ends_in_whitespace(&self) -> bool {
        self.in_set_at(self.cursor_x - 1, self.cursor_y, Self::WHITESPACE) != 0
    }

    /// The last column a forward word motion looks at on the cursor's line:
    /// a wrapped line continues to its edge, any other ends after its text.
    fn word_line_end(&self) -> u_int {
        if self.is_wrapped(self.cursor_y) {
            // Wraps like C: a zero-width grid's last column is the unsigned maximum.
            self.grid
                .width
                .wrapping_sub(1)
        } else {
            self.line_length()
        }
    }

    /// Carries a cursor past `line_end` over to the start of the next line,
    /// updating `line_end` for it. Returns false at the end of the grid.
    fn wrap_to_next_line(&mut self, line_end: &mut u_int) -> bool {
        let last_line = self.last_line();
        while self.cursor_x > *line_end {
            if self.cursor_y == last_line {
                return false;
            }
            self.cursor_start_of_line(false);
            self.cursor_down();
            *line_end = self.word_line_end();
        }
        true
    }

    /// Steps forward at least once, then for as long as `in_run` holds.
    fn skip_run(&mut self, line_end: &mut u_int, in_run: impl Fn(&Self) -> bool) {
        loop {
            self.cursor_x += 1;
            if !(self.wrap_to_next_line(line_end) && in_run(self)) {
                return;
            }
        }
    }

    fn at_separator(&self, separators: &CStr) -> bool {
        self.in_set(separators) != 0 && self.in_set(Self::WHITESPACE) == 0
    }

    fn at_letter(&self, separators: &CStr) -> bool {
        self.in_set(separators) == 0 && self.in_set(Self::WHITESPACE) == 0
    }
}

/// Whether a jump lands on `cell`: never on padding, and a tab cell matches a tab.
fn cell_matches(cell: &Cell, target: &Utf8Char) -> bool {
    if cell
        .flags
        .contains(CellFlags::PADDING)
    {
        return false;
    }
    if cell
        .flags
        .contains(CellFlags::TAB)
        && target.as_bytes() == b"\t"
    {
        return true;
    }
    cell.character
        .as_bytes()
        == target.as_bytes()
}

/// Spaces, tabs and the padding after them.
fn is_indentation(cell: &Cell) -> bool {
    cell.character
        .as_bytes()
        == b" "
        || cell
            .flags
            .contains(CellFlags::TAB)
        || cell
            .flags
            .contains(CellFlags::PADDING)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::colour::Colour;
    use crate::terminal::grid::{
        grid_create, grid_default_cell, grid_destroy, grid_set_cell, grid_set_padding, grid_set_tab,
    };

    const SEPARATORS: &CStr = c",";

    /// Three unwrapped rows, 12 columns:
    /// `foo,,bar baz`, then two spaces, a two-column tab and `x`, then a wide
    /// character followed by `b`.
    struct Fixture(*mut Grid);

    impl Fixture {
        fn new() -> Self {
            let fixture = Self(unsafe { grid_create(12, 3, 0) });
            fixture.text(0, 0, b"foo,,bar baz");
            fixture.text(0, 1, b"  ");
            unsafe {
                let mut tab = grid_default_cell;
                grid_set_tab(&mut tab, 2);
                grid_set_cell(fixture.0, 2, 1, &tab);
                grid_set_padding(fixture.0, 3, 1, Colour::Default);
            }
            fixture.text(4, 1, b"x");
            fixture.put(0, 2, "\u{3042}".as_bytes(), 2);
            unsafe { grid_set_padding(fixture.0, 1, 2, Colour::Default) };
            fixture.text(2, 2, b"b");
            fixture
        }

        fn put(&self, x: u_int, y: u_int, bytes: &[u8], width: u8) {
            unsafe {
                let mut cell = grid_default_cell;
                cell.character = Utf8Char::from_parts(bytes, width);
                grid_set_cell(self.0, x, y, &cell);
            }
        }

        fn text(&self, x: u_int, y: u_int, text: &[u8]) {
            for (offset, byte) in (x..).zip(text) {
                self.put(offset, y, &[*byte], 1);
            }
        }

        fn reader(&self, x: u_int, y: u_int) -> GridReader<'_> {
            GridReader::new(unsafe { &*self.0 }, x, y)
        }

        /// Where `motion` leaves a reader started at `start`.
        fn after(&self, start: (u_int, u_int), motion: impl FnOnce(&mut GridReader)) -> (u_int, u_int) {
            let mut reader = self.reader(start.0, start.1);
            motion(&mut reader);
            reader.cursor()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            unsafe { grid_destroy(self.0) };
        }
    }

    #[test]
    fn next_word_skips_the_word_then_whitespace_across_lines() {
        let fixture = Fixture::new();
        let next_word = |reader: &mut GridReader| reader.cursor_next_word(SEPARATORS);
        assert_eq!(fixture.after((0, 0), next_word), (3, 0));
        assert_eq!(fixture.after((3, 0), next_word), (5, 0));
        assert_eq!(fixture.after((5, 0), next_word), (9, 0));
        // Past the end of the line, then over the spaces and the whole tab.
        assert_eq!(fixture.after((9, 0), next_word), (4, 1));
    }

    #[test]
    fn next_word_end_stops_after_the_word() {
        let fixture = Fixture::new();
        let next_word_end = |reader: &mut GridReader| reader.cursor_next_word_end(SEPARATORS);
        assert_eq!(fixture.after((0, 0), next_word_end), (3, 0));
        assert_eq!(fixture.after((3, 0), next_word_end), (5, 0));
        assert_eq!(fixture.after((8, 0), next_word_end), (12, 0));
    }

    #[test]
    fn previous_word_goes_to_the_start_of_the_word() {
        let fixture = Fixture::new();
        let previous =
            |already| move |reader: &mut GridReader| reader.cursor_previous_word(SEPARATORS, already, false);
        assert_eq!(fixture.after((10, 0), previous(false)), (9, 0));
        assert_eq!(fixture.after((9, 0), previous(false)), (9, 0));
        assert_eq!(fixture.after((9, 0), previous(true)), (5, 0));
        // Back over indentation and the line end to the last word above.
        assert_eq!(fixture.after((4, 1), previous(true)), (9, 0));
    }

    #[test]
    fn jumps_find_the_target_on_the_line_only() {
        let fixture = Fixture::new();
        let comma = Utf8Char::from_byte(b',');
        let mut reader = fixture.reader(0, 0);
        assert!(reader.cursor_jump(&comma));
        assert_eq!(reader.cursor(), (3, 0));

        let mut reader = fixture.reader(11, 0);
        assert!(reader.cursor_jump_back(&comma));
        assert_eq!(reader.cursor(), (4, 0));

        // Row 0 does not wrap, so `x` on row 1 is out of reach.
        let mut reader = fixture.reader(0, 0);
        assert!(!reader.cursor_jump(&Utf8Char::from_byte(b'x')));
        assert_eq!(reader.cursor(), (0, 0));

        let mut reader = fixture.reader(0, 1);
        assert!(reader.cursor_jump(&Utf8Char::from_byte(b'\t')));
        assert_eq!(reader.cursor(), (2, 1));
    }

    #[test]
    fn back_to_indentation_skips_spaces_tabs_and_padding() {
        let fixture = Fixture::new();
        let back_to_indentation = |reader: &mut GridReader| reader.cursor_back_to_indentation();
        assert_eq!(fixture.after((0, 1), back_to_indentation), (4, 1));
        assert_eq!(fixture.after((5, 0), back_to_indentation), (0, 0));
    }

    #[test]
    fn character_motions_step_over_wide_characters() {
        let fixture = Fixture::new();
        assert_eq!(fixture.after((0, 2), |reader| reader.cursor_right(false, false, false)), (2, 2));
        assert_eq!(fixture.after((1, 1), |reader| reader.cursor_down()), (0, 2));
    }
}
