//! Copy-mode cursor motions over a grid: by character, line, word, jump
//! target and indentation, following wrapped lines where tmux does.

use crate::emulator::grid::{Grid, LineFlags};
use crate::kernel::cell::{Cell, CellFlags};
use crate::kernel::geometry::Point;
use crate::text::utf8::Utf8Char;

/// A cursor moving over a grid for copy mode (tmux `struct grid_reader`).
///
/// Coordinates are absolute: row 0 is the oldest history line.
pub struct GridReader<'a> {
    grid: &'a Grid,
    cursor_x: u32,
    cursor_y: u32,
}

impl<'a> GridReader<'a> {
    /// What the word motions skip between words.
    pub const WHITESPACE: &'static [u8] = b"\t ";

    /// Borrows a grid at the caller's absolute history-inclusive coordinates without clamping them.
    /// Port of `grid_reader_start()`; the grid must outlive the reader.
    #[inline]
    #[must_use]
    pub fn new(grid: &'a Grid, cursor_x: u32, cursor_y: u32) -> Self {
        Self {
            grid,
            cursor_x,
            cursor_y,
        }
    }

    /// The cursor as `(x, y)`.
    #[inline]
    #[must_use]
    pub fn cursor(&self) -> (u32, u32) {
        (self.cursor_x, self.cursor_y)
    }

    /// Find the current OSC 133 command output as absolute start and exclusive end coordinates.
    /// A prompt without output uses the previous completed command; running output ends at the last used row.
    /// Markers lost from history imply a start at the origin, but a new prompt before the end rejects the range.
    /// Port of `grid_reader_output_range()`; the grid must contain at least one visible or history row.
    ///
    /// # Panics
    /// Panics if the grid's declared rows are not allocated or the grid is empty.
    pub fn output_range(&self) -> Option<(Point, Point)> {
        let grid = self.grid;
        let total = grid.history_size() + grid.height();
        // Step 1: locate the owning prompt before pairing its output markers.
        let prompt = self.last_prompt();

        // Step 2: pair C/D marks until the next prompt, allowing old starts to have left history.
        let mut start = None;
        let mut reached_next_prompt = false;
        for y in prompt.map_or(0, |position| position.y)..total {
            let line = grid.line(y);
            let flags = line.flags();
            let marks = line.marks();
            let is_prompt_row = prompt.is_some_and(|position| position.y == y);
            let next_prompt = !is_prompt_row && flags.contains(LineFlags::START_PROMPT);
            let start_x = u32::from(marks.output_start_column);
            let end_x = u32::from(marks.output_end_column);
            let in_range = if is_prompt_row {
                start_x
                    >= prompt
                        .expect("prompt row has a prompt")
                        .x
            } else if next_prompt {
                marks.output_start_column < marks.prompt_column
            } else {
                true
            };
            if flags.contains(LineFlags::START_OUTPUT) && in_range {
                start = Some(Point {
                    x: start_x,
                    y,
                });
            }
            // The prompt and output start may both have left history while the output end remains.
            if start.is_none()
                && prompt.is_none()
                && flags.contains(LineFlags::END_OUTPUT)
                && (!next_prompt || marks.output_end_column <= marks.prompt_column)
            {
                start = Some(Point::default());
            }
            if let Some(start) = start
                && flags.contains(LineFlags::END_OUTPUT)
                && (!is_prompt_row
                    || end_x
                        >= prompt
                            .expect("prompt row has a prompt")
                            .x)
                && (y != start.y || end_x >= start.x)
            {
                return Some((
                    start,
                    Point {
                        x: end_x,
                        y,
                    },
                ));
            }
            if next_prompt {
                reached_next_prompt = true;
                break;
            }
        }
        // Step 3: fall back to completed output, or bound a running command by the last used row.
        let Some(start) = start else {
            return self.previous_output_range();
        };
        if reached_next_prompt {
            return None;
        }
        Some((start, self.output_end()))
    }

    /// Locates the most recent primary prompt at or before the reader's absolute cursor.
    /// Port of the first scan in `grid_reader_output_range()`; continuation prompts do not start a range.
    fn last_prompt(&self) -> Option<Point> {
        let grid = self.grid;
        let total = grid.history_size() + grid.height();
        let mut prompt = None;
        for y in 0..total {
            let line = grid.line(y);
            let x = u32::from(
                line.marks()
                    .prompt_column,
            );
            if !line
                .flags()
                .contains(LineFlags::START_PROMPT)
            {
                continue;
            }
            if (y, x) > (self.cursor_y, self.cursor_x) {
                break;
            }
            prompt = Some(Point {
                x,
                y,
            });
        }
        prompt
    }

    /// Finds an exclusive output end at the last used row, retaining row zero for an all-blank grid.
    /// Port of `grid_reader_output_end()`; requires a nonempty, fully allocated grid.
    ///
    /// # Panics
    /// Panics if the declared grid is empty or its rows are not allocated.
    fn output_end(&self) -> Point {
        let grid = self.grid;
        let mut y = grid.history_size() + grid.height() - 1;
        while y > 0
            && grid
                .line(y)
                .used_cell_count()
                == 0
        {
            y -= 1;
        }
        Point {
            x: grid
                .line(y)
                .used_cell_count(),
            y,
        }
    }

    /// Finds the last completed C/D pair at or before the cursor, ignoring unfinished later output.
    /// Port of `grid_reader_previous_output_range()`; scans forward so a shared-row end may precede its start.
    fn previous_output_range(&self) -> Option<(Point, Point)> {
        let grid = self.grid;
        let total = grid.history_size() + grid.height();
        let mut found = None;
        let mut pending = None;
        let mut have_prompt = false;
        // Forward order pairs C then D; the last completed pair before the cursor is wanted.
        for y in 0..total.min(self.cursor_y + 1) {
            let line = grid.line(y);
            let flags = line.flags();
            let marks = line.marks();
            let start_x = u32::from(marks.output_start_column);
            let end_x = u32::from(marks.output_end_column);
            let has_start =
                flags.contains(LineFlags::START_OUTPUT) && (y != self.cursor_y || start_x <= self.cursor_x);
            let has_end =
                flags.contains(LineFlags::END_OUTPUT) && (y != self.cursor_y || end_x <= self.cursor_x);
            let end_first = has_start && has_end && end_x < start_x;
            if has_start && !end_first {
                pending = Some(Point {
                    x: start_x,
                    y,
                });
            }
            if pending.is_none()
                && !have_prompt
                && flags.contains(LineFlags::END_OUTPUT)
                && (!flags.contains(LineFlags::START_PROMPT) || marks.output_end_column <= marks.prompt_column)
            {
                pending = Some(Point::default());
            }
            if has_end && let Some(start) = pending.take() {
                found = Some((
                    start,
                    Point {
                        x: end_x,
                        y,
                    },
                ));
            }
            if has_start && end_first {
                pending = Some(Point {
                    x: start_x,
                    y,
                });
            }
            if flags.contains(LineFlags::START_PROMPT) {
                if !has_start || marks.output_start_column < marks.prompt_column {
                    pending = None;
                }
                have_prompt = true;
            }
        }
        found
    }

    /// Moves right one character, skipping padding. The line ends at its last
    /// character, or one column later with `one_more`, or at the grid width
    /// with `all`; with `wrap`, moving past the end goes to the next line.
    pub fn cursor_right(&mut self, wrap: bool, all: bool, one_more: bool) {
        let line_end = if all {
            self.grid
                .width()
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

    /// Moves down unless already at the visible bottom, then backs off wide-character padding.
    /// Port of `grid_reader_cursor_down()`; the grid itself is unchanged.
    pub fn cursor_down(&mut self) {
        if self.cursor_y < self.last_line() {
            self.cursor_y += 1;
        }
        self.back_off_padding();
    }

    /// Moves up unless already at the oldest history row, then backs off wide-character padding.
    /// Port of `grid_reader_cursor_up()`; the grid itself is unchanged.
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
            while self.cursor_y < self.last_line() && self.is_wrapped(self.cursor_y) {
                self.cursor_y += 1;
            }
        }
        self.cursor_x = if all {
            self.grid
                .width()
        } else {
            self.line_length()
        };
    }

    /// Columns the character under the cursor covers if it is in `set`, otherwise 0; see [`Grid::in_set`].
    #[must_use]
    pub fn in_set(&self, set: &[u8]) -> u32 {
        self.in_set_at(self.cursor_x, self.cursor_y, set)
    }

    /// Moves to the start of the next word: past the rest of the current word
    /// (a run of separators or of other characters), then past whitespace.
    pub fn cursor_next_word(&mut self, separators: &[u8]) {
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
    pub fn cursor_next_word_end(&mut self, separators: &[u8]) {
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
    pub fn cursor_previous_word(&mut self, separators: &[u8], already: bool, stop_at_eol: bool) {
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
                if is_jump_target(&self.cell(x, y), target) {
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
                if is_jump_target(&self.cell(x, y), target) {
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

    fn cell(&self, x: u32, y: u32) -> Cell {
        self.grid
            .cell(x, y)
    }

    #[inline]
    fn is_padding(&self, x: u32, y: u32) -> bool {
        self.cell(x, y)
            .flags
            .contains(CellFlags::PADDING)
    }

    /// Tests whether this absolute row continues onto the next row for wrapped-line motions.
    #[inline]
    fn is_wrapped(&self, y: u32) -> bool {
        self.grid
            .line(y)
            .flags()
            .contains(LineFlags::WRAPPED)
    }

    /// The last visible line.
    #[inline]
    fn last_line(&self) -> u32 {
        let grid = self.grid;
        grid.history_size() + grid.height() - 1
    }

    fn line_length(&self) -> u32 {
        self.line_length_at(self.cursor_y)
    }

    fn line_length_at(&self, y: u32) -> u32 {
        self.grid
            .line_length(y)
    }

    /// Column of the last character on the cursor's line.
    fn line_limit(&self) -> u32 {
        self.grid
            .line_limit(self.cursor_y)
    }

    /// Moves left off padding onto the wide character it belongs to.
    fn back_off_padding(&mut self) {
        while self.cursor_x > 0 && self.is_padding(self.cursor_x, self.cursor_y) {
            self.cursor_x -= 1;
        }
    }

    fn in_set_at(&self, x: u32, y: u32, set: &[u8]) -> u32 {
        self.grid
            .in_set(x, y, set)
    }

    /// Whether the character before the cursor, the last on its line, is whitespace.
    fn line_ends_in_whitespace(&self) -> bool {
        self.in_set_at(self.cursor_x - 1, self.cursor_y, Self::WHITESPACE) != 0
    }

    /// The last column a forward word motion looks at on the cursor's line:
    /// a wrapped line continues to its edge, any other ends after its text.
    fn word_line_end(&self) -> u32 {
        if self.is_wrapped(self.cursor_y) {
            self.grid
                .width()
                - 1
        } else {
            self.line_length()
        }
    }

    /// Carries a cursor past `line_end` over to the start of the next line,
    /// updating `line_end` for it. Returns false at the end of the grid.
    fn wrap_to_next_line(&mut self, line_end: &mut u32) -> bool {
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
    fn skip_run(&mut self, line_end: &mut u32, in_run: impl Fn(&Self) -> bool) {
        loop {
            self.cursor_x += 1;
            if !(self.wrap_to_next_line(line_end) && in_run(self)) {
                return;
            }
        }
    }

    fn at_separator(&self, separators: &[u8]) -> bool {
        self.in_set(separators) != 0 && self.in_set(Self::WHITESPACE) == 0
    }

    fn at_letter(&self, separators: &[u8]) -> bool {
        self.in_set(separators) == 0 && self.in_set(Self::WHITESPACE) == 0
    }
}

/// Whether a jump lands on `cell`: never on padding, and a tab cell matches a tab.
fn is_jump_target(cell: &Cell, target: &Utf8Char) -> bool {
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
    use crate::emulator::test_support::grid::standalone_grid;
    use crate::kernel::cell::GRID_DEFAULT_CELL;
    use crate::kernel::colour::Colour;

    const SEPARATORS: &[u8] = b",";

    #[test]
    fn output_ranges_follow_prompts_and_previous_completed_commands() {
        let mut grid = standalone_grid(12, 5, 0);
        grid.line_mut(0)
            .start_prompt(0);
        grid.line_mut(0)
            .start_output(4);
        grid.line_mut(2)
            .end_output(3, 7);
        grid.line_mut(3)
            .start_prompt(2);
        let expected = Some((
            Point {
                x: 4,
                y: 0,
            },
            Point {
                x: 3,
                y: 2,
            },
        ));
        for (x, y) in [(0, 0), (5, 1), (3, 2), (2, 3), (0, 4)] {
            assert_eq!(GridReader::new(&grid, x, y).output_range(), expected, "cursor {x},{y}");
        }
        grid.line_mut(3)
            .start_output(6);
        grid.line_mut(4)
            .end_output(8, 0);
        assert_eq!(
            GridReader::new(&grid, 2, 3).output_range(),
            Some((
                Point {
                    x: 6,
                    y: 3
                },
                Point {
                    x: 8,
                    y: 4
                }
            ))
        );
    }

    #[test]
    fn output_range_handles_running_cleared_and_unfinished_output() {
        let mut grid = standalone_grid(12, 4, 0);
        grid.set_cells(0, 2, &GRID_DEFAULT_CELL, b"running");
        grid.line_mut(0)
            .start_output(0);
        assert_eq!(
            GridReader::new(&grid, 0, 1).output_range(),
            Some((
                Point::default(),
                Point {
                    x: 7,
                    y: 2
                }
            ))
        );
        grid.line_mut(3)
            .start_prompt(0);
        assert_eq!(GridReader::new(&grid, 0, 1).output_range(), None);
        grid.line_mut(0)
            .remove_flags(LineFlags::START_OUTPUT);
        grid.line_mut(2)
            .end_output(7, 0);
        assert_eq!(
            GridReader::new(&grid, 0, 3).output_range(),
            Some((
                Point::default(),
                Point {
                    x: 7,
                    y: 2
                }
            ))
        );
    }

    #[test]
    fn same_row_end_before_prompt_survives_the_new_prompt() {
        let mut grid = standalone_grid(12, 2, 0);
        grid.line_mut(0)
            .start_prompt(0);
        grid.line_mut(0)
            .start_output(2);
        grid.line_mut(1)
            .end_output(3, 9);
        grid.line_mut(1)
            .start_prompt(5);
        assert_eq!(
            grid.line(1)
                .marks()
                .exit_status,
            9
        );
        assert_eq!(
            GridReader::new(&grid, 5, 1).output_range(),
            Some((
                Point {
                    x: 2,
                    y: 0
                },
                Point {
                    x: 3,
                    y: 1
                }
            ))
        );
        // A new command's C after the old D must not pair with the old output end.
        grid.line_mut(1)
            .start_output(8);
        assert_eq!(
            GridReader::new(&grid, 8, 1).output_range(),
            Some((
                Point {
                    x: 8,
                    y: 1
                },
                Point::default()
            ))
        );
    }

    mod history_bounds {
        use super::*;

        /// Given one history row and two visible rows, when moving down, then the last visible row is the bound.
        #[test]
        fn vertical_motion_counts_history_and_visible_rows() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut grid = standalone_grid(4, 2, 10);
            grid.view_set_cells(0, 0, &GRID_DEFAULT_CELL, b"old");
            grid.view_scroll_region_up(
                core.ui_borrow()
                    .history_clock(),
                0,
                1,
                Colour::Default,
            );
            let mut reader = GridReader::new(&grid, 0, 0);

            // When
            for _ in 0..4 {
                reader.cursor_down();
            }
            reader.cursor_end_of_line(false, true);

            // Then
            assert_eq!(reader.cursor(), (4, 2), "reader crossed the visible bottom");
            reader.cursor_up();
            assert_eq!(reader.cursor(), (4, 1), "reader skipped a visible row");
        }
    }

    /// Three unwrapped rows, 12 columns:
    /// `foo,,bar baz`, then two spaces, a two-column tab and `x`, then a wide
    /// character followed by `b`.
    struct Fixture(Grid);

    impl Fixture {
        fn new() -> Self {
            let mut fixture = Self(standalone_grid(12, 3, 0));
            fixture.text(0, 0, b"foo,,bar baz");
            fixture.text(0, 1, b"  ");
            let mut tab = GRID_DEFAULT_CELL;
            tab.set_tab(2);
            fixture
                .0
                .set_cell(2, 1, &tab);
            fixture
                .0
                .view_set_padding(3, 1, Colour::Default);
            fixture.text(4, 1, b"x");
            fixture.put(0, 2, "\u{3042}".as_bytes(), 2);
            fixture
                .0
                .view_set_padding(1, 2, Colour::Default);
            fixture.text(2, 2, b"b");
            fixture
        }

        fn put(&mut self, x: u32, y: u32, bytes: &[u8], width: u8) {
            let mut cell = GRID_DEFAULT_CELL;
            cell.character = Utf8Char::from_parts(bytes, width);
            self.0
                .set_cell(x, y, &cell);
        }

        fn text(&mut self, x: u32, y: u32, text: &[u8]) {
            for (offset, byte) in (x..).zip(text) {
                self.put(offset, y, &[*byte], 1);
            }
        }

        fn reader(&self, x: u32, y: u32) -> GridReader<'_> {
            GridReader::new(&self.0, x, y)
        }

        /// Where `motion` leaves a reader started at `start`.
        fn after(&self, start: (u32, u32), motion: impl FnOnce(&mut GridReader)) -> (u32, u32) {
            let mut reader = self.reader(start.0, start.1);
            motion(&mut reader);
            reader.cursor()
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
