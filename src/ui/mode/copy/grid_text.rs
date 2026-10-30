use super::copy_search::window_copy_characters_match;
use crate::emulator::grid::{Grid, Line, LineFlags};
use crate::kernel::attributes::CellAttributes;
use crate::kernel::cell::CellFlags;
use crate::kernel::error::bytes::ByteWriter;
use crate::kernel::geometry::Point;
use crate::platform::bytes::built_bytes;
use crate::platform::posix_regex::PosixRegex;
use crate::text::c_string_bytes;
use crate::text::utf8::Utf8Char;
use crate::tty::acs::tty_acs_get;
use bstr::BString;

/// Cell budget for joining wrapped rows into one regex input, checked between complete rows.
const WINDOW_COPY_SEARCH_MAX_LINE: u32 = 2000;

/// Copy-mode text and regex operations over a borrowed terminal grid.
/// The grid outlives this read-only view; coordinates include history and widths count cells, not bytes.
#[derive(Clone, Copy)]
pub struct GridText<'a> {
    grid: &'a Grid,
}

impl<'a> GridText<'a> {
    /// Borrow backing content without cloning cells or owning its character table.
    pub fn new(grid: &'a Grid) -> Self {
        Self {
            grid,
        }
    }

    /// Preserve trailing spaces only on rows wrapped at the visible screen edge.
    pub fn copy_line_length(&self, row: u32) -> (u32, bool) {
        let line = self
            .grid
            .line(row);
        let wrapped = line
            .flags()
            .contains(LineFlags::WRAPPED)
            && line.stored_cell_count()
                <= self
                    .grid
                    .width();
        let length = if wrapped {
            line.stored_cell_count()
        } else {
            self.grid
                .line_length(row)
        };
        (length, wrapped)
    }

    /// Extract an absolute range with an exclusive final column, removing one final newline.
    pub fn range_bytes(&self, start: Point, end: Point) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        for row in start.y..=end.y {
            self.append_selected_line(
                &mut bytes,
                row,
                if row == start.y { start.x } else { 0 },
                if row == end.y {
                    end.x
                } else {
                    self.grid
                        .width()
                },
            );
        }
        if bytes.last() == Some(&b'\n') {
            bytes.pop();
        }
        if bytes.is_empty() { None } else { Some(bytes) }
    }

    /// Appends selected cell bytes, omitting a newline only at the end of a wrapped row.
    /// Clamp the exclusive end to used cells, skip padding, preserve tabs and translate ACS characters.
    /// A reversed range appends nothing. Port of `window_copy_copy_line()`.
    pub(crate) fn append_selected_line(&self, bytes: &mut Vec<u8>, row: u32, start: u32, end: u32) {
        if start > end {
            return;
        }
        let grid = self.grid;
        let (length, wrapped) = self.copy_line_length(row);
        let end = end.min(length);
        for column in start.min(length)..end {
            let cell = grid.cell(column, row);
            if cell
                .flags
                .contains(CellFlags::PADDING)
            {
                continue;
            }
            let mut character = if cell
                .flags
                .contains(CellFlags::TAB)
            {
                Utf8Char::from_byte(b'\t')
            } else {
                cell.character
            };
            if character.len() == 1
                && cell
                    .attributes
                    .contains(CellAttributes::CHARSET)
                && let Some(drawn) = tty_acs_get(character.first_byte())
                && drawn
                    .as_ref()
                    .len()
                    <= Utf8Char::CAPACITY
            {
                character.set_bytes(drawn.as_ref());
            }
            bytes.extend_from_slice(character.as_bytes());
        }
        if !wrapped || end != length {
            bytes.push(b'\n');
        }
    }

    /// Test a one-row literal search grid at an absolute backing position, continuing only through wrapped rows.
    /// Tabs advance past their padding; character byte length and display width must match.
    /// Return `false` on a boundary or character mismatch. Port of `window_copy_search_compare()` with literal traversal.
    pub(super) fn copy_text_matches(
        &self,
        search: &Grid,
        column: u32,
        row: u32,
        case_insensitive: bool,
    ) -> bool {
        let grid = self.grid;
        // Copy-mode -s can trim every visible blank line, leaving no final row.
        let last_row = (grid.history_size() + grid.height()).wrapping_sub(1);
        let mut padding = 0;
        for search_column in 0..search.width() {
            let mut match_column = column + search_column + padding;
            let mut match_row = row;
            while match_column >= grid.width() && match_row < last_row {
                if !grid
                    .line(match_row)
                    .flags()
                    .contains(LineFlags::WRAPPED)
                {
                    break;
                }
                match_column -= grid.width();
                match_row += 1;
            }
            if match_column < padding || match_column - padding >= grid.width() {
                return false;
            }
            let cell = grid.cell(match_column, match_row);
            let search_cell = search.cell(search_column, 0);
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
            if search_cell
                .character
                .as_bytes()
                == b"\t"
                && cell
                    .flags
                    .contains(CellFlags::TAB)
            {
                continue;
            }
            if !window_copy_characters_match(&cell.character, &search_cell.character, case_insensitive) {
                return false;
            }
        }
        true
    }

    /// Find the first literal match in the requested scan direction within an exclusive column range.
    /// Matches may extend onto wrapped rows; return their starting column, or `None` if none qualifies.
    /// Port of `window_copy_search_lr()` and `window_copy_search_rl()`.
    pub(super) fn find_copy_text(
        &self,
        search: &Grid,
        row: u32,
        mut columns: std::ops::Range<u32>,
        case_insensitive: bool,
        reverse: bool,
    ) -> Option<u32> {
        if reverse {
            columns
                .rev()
                .find(|&column| self.copy_text_matches(search, column, row, case_insensitive))
        } else {
            columns.find(|&column| self.copy_text_matches(search, column, row, case_insensitive))
        }
    }
    /// Find a compiled regex match starting in the given row/column range, returning start column and cell span.
    /// Join bounded wrapped rows and suppress beginning anchors for nonzero starts; spans may cross rows.
    /// Return `None` when no permitted match exists. Port of `window_copy_search_lr_regex()` and `window_copy_search_rl_regex()`.
    pub(super) fn find_regex(
        &self,
        regex: &PosixRegex,
        row: u32,
        columns: std::ops::Range<u32>,
        reverse: bool,
    ) -> Option<(u32, u32)> {
        if !reverse && columns.is_empty() {
            return None;
        }
        let not_bol = columns.start != 0;
        let (buffer, cells) = self.regex_text(row, columns.start);
        let region = CopyRegexRegion {
            row,
            first: columns.start,
            last: columns.end,
            cells,
        };
        if reverse {
            return self.last_regex_match(region, &buffer, regex, not_bol);
        }
        let byte_offset = usize::from(not_bol);
        let bytes = buffer.as_slice();
        let matched = regex.find(bytes, byte_offset, not_bol)?;
        let start = Point {
            x: columns.start,
            y: row,
        };
        let found = self.text_cell_position(cells, start, &bytes[byte_offset + matched.start..]);
        if found.y != row || found.x >= columns.end {
            return None;
        }
        let remaining = cells - (found.x - columns.start);
        let end = self.text_cell_position(remaining, found, &bytes[byte_offset + matched.end..]);
        let width = end.x
            + (end.y - row)
                * self
                    .grid
                    .width()
            - found.x;
        Some((found.x, width))
    }

    /// Form owned search bytes for one row's cells, truncating at the first embedded NUL.
    /// A missing row yields empty text; padding contributes no bytes. Port of `window_copy_stringify()`.
    pub(super) fn stringify(&self, row: u32, columns: std::ops::Range<u32>) -> BString {
        built_bytes(|writer| self.append_text(writer, row, columns))
    }

    /// Build regex input from a row suffix and wrapped continuations, returning the represented cell count.
    /// Requires `first <= grid.width()`; nonzero starts add a prefix byte for NOTBOL handling.
    /// The cell budget is checked between complete rows, and input truncates at embedded NUL.
    fn regex_text(&self, row: u32, first: u32) -> (BString, u32) {
        let grid = self.grid;
        let mut cells = grid.width() - first;
        // Copy-mode -s can trim every visible blank line, leaving no final row.
        let last_row = (grid.history_size() + grid.height()).wrapping_sub(1);
        let buffer = built_bytes(|writer| {
            // A leading byte lets find_at suppress ^ without hiding the first searchable byte.
            if first != 0 {
                writer.bytes(b" ");
            }
            self.append_text(writer, row, first..grid.width());
            let mut wrapped_row = row;
            while wrapped_row < last_row && cells < WINDOW_COPY_SEARCH_MAX_LINE {
                if !grid
                    .line(wrapped_row)
                    .flags()
                    .contains(LineFlags::WRAPPED)
                {
                    break;
                }
                wrapped_row += 1;
                self.append_text(writer, wrapped_row, 0..grid.width());
                cells += grid.width();
            }
        });
        (buffer, cells)
    }

    /// Append raw search text for the specified cells, expanding unused columns to spaces and omitting padding.
    /// Missing rows append nothing. Text conversion portion of `window_copy_stringify()`.
    fn append_text(&self, writer: &mut ByteWriter, row: u32, columns: std::ops::Range<u32>) {
        let Some(line) = self
            .grid
            .peek_line(row)
        else {
            return;
        };
        for column in columns {
            let text = self.cell_text(line, column);
            writer.bytes(text.as_bytes());
        }
    }

    /// Decode one cell for search text: unused columns are spaces, padding is empty and tabs are one tab byte.
    /// Extended characters are unpacked using this grid's character table; the line must belong to the grid.
    /// Port of `window_copy_cellstring()`.
    fn cell_text(&self, line: &Line, column: u32) -> Utf8Char {
        if column >= line.stored_cell_count() {
            return Utf8Char::from_byte(b' ');
        }
        let cell = line.packed_cell(column);
        let flags = cell.flags();
        if flags.contains(CellFlags::PADDING) {
            return Utf8Char::EMPTY;
        }
        if !flags.contains(CellFlags::EXTENDED) {
            return Utf8Char::from_byte(*cell.character());
        }
        if flags.contains(CellFlags::TAB) {
            return Utf8Char::from_byte(b'\t');
        }
        self.grid
            .character_table()
            .unpack(line.extended_character(cell))
    }

    /// Scan nonoverlapping regex results and retain the last nonempty match starting in the allowed row/range.
    /// A qualifying match extending beyond the range is returned immediately with its complete cell span.
    /// Return `None` if no result qualifies; input and region must describe the same cells.
    /// Port of `window_copy_last_regex()`.
    fn last_regex_match(
        &self,
        region: CopyRegexRegion,
        bytes: &[u8],
        regex: &PosixRegex,
        not_bol: bool,
    ) -> Option<(u32, u32)> {
        let grid = self.grid;
        let CopyRegexRegion {
            row,
            first,
            last,
            mut cells,
        } = region;
        let mut found = Point {
            x: first,
            y: row,
        };
        let mut old_column = first;
        let mut byte_offset = usize::from(not_bol);
        let mut saved = None;
        while let Some(matched) = regex.find(bytes, byte_offset, not_bol) {
            found = self.text_cell_position(cells, found, &bytes[byte_offset + matched.start..]);
            if found.y > row || found.x >= last {
                break;
            }
            cells -= found.x - old_column;
            let start_column = found.x;
            found = self.text_cell_position(cells, found, &bytes[byte_offset + matched.end..]);
            if found.y > row || found.x >= last {
                let width = found.x + (found.y - row) * grid.width() - start_column;
                return Some((start_column, width));
            }
            let width = found.x - start_column;
            saved = (width > 0).then_some((start_column, width));
            cells -= width;
            old_column = found.x;
            byte_offset += matched.end;
        }
        saved
    }

    /// Locate a C-string suffix among successive cell strings, preserving zero-byte padding and tab boundaries.
    /// Scan at most `cell_count` cells from `start`; absent starting rows return `start`, unmatched suffixes use the scanned end.
    /// Grid width must be positive. Port of `window_copy_cstrtocellpos()`.
    fn text_cell_position(&self, cell_count: u32, start: Point, text: &[u8]) -> Point {
        let grid = self.grid;
        let mut cells = Vec::with_capacity(cell_count as usize);
        let mut column = start.x;
        let mut row = start.y;
        let Some(mut line) = grid.peek_line(row) else {
            return start;
        };
        for _ in 0..cell_count {
            cells.push(self.cell_text(line, column));
            column += 1;
            if column != grid.width() {
                continue;
            }
            column = 0;
            row += 1;
            let Some(next_line) = grid.peek_line(row) else {
                break;
            };
            line = next_line;
        }
        // C locates the suffix among cell strings, not by dividing its byte offset: wide characters,
        // padding and tabs each have their own byte length, including zero-length padding cells.
        let text = c_string_bytes(text);
        let matched = cells
            .iter()
            .enumerate()
            .position(|(index, _)| {
                let mut position = 0;
                for cell in &cells[index..] {
                    if position == text.len() {
                        return false;
                    }
                    let bytes = cell.as_bytes();
                    let length = bytes
                        .len()
                        .min(text.len() - position);
                    if text[position..position + length] != bytes[..length] {
                        return false;
                    }
                    position += length;
                }
                true
            })
            .unwrap_or(cells.len());
        let column = start.x + matched as u32;
        Point {
            x: column % grid.width(),
            y: start.y + column / grid.width(),
        }
    }

    /// Walk earlier wrapped rows when a reverse match starts at column zero and shares their match end.
    /// `next_row` is one past the current row; return the earliest matching column and one-past row within the bound.
    /// A missing/differently ending prior match stops traversal. Port of `window_copy_search_back_overlap()`.
    pub(super) fn backward_regex_overlap(
        &self,
        regex: &PosixRegex,
        mut column: u32,
        width: u32,
        mut next_row: u32,
        end_line: u32,
    ) -> (u32, u32) {
        let grid = self.grid;
        let mut old_end = Point {
            x: column + width,
            y: next_row - 1,
        };
        while old_end.x >= grid.width() {
            old_end.x -= grid.width();
            old_end.y += 1;
        }
        let mut result = (column, next_row);
        while column == 0
            && next_row >= 2
            && next_row - 1 > end_line
            && grid
                .line(next_row - 2)
                .flags()
                .contains(LineFlags::WRAPPED)
        {
            next_row -= 1;
            let Some((found_column, width)) = self.find_regex(regex, next_row - 1, 0..grid.width(), true) else {
                break;
            };
            column = found_column;
            let end_column = column + width;
            let end = Point {
                x: end_column % grid.width(),
                y: next_row - 1 + end_column / grid.width(),
            };
            if end != old_end {
                break;
            }
            result = (column, next_row);
        }
        result
    }
}

/// Cell-coordinate bounds paired with the serialized regex input for one starting row.
/// `last` is exclusive; `cells` also includes any joined wrapped continuations.
#[derive(Clone, Copy)]
struct CopyRegexRegion {
    row: u32,
    first: u32,
    last: u32,
    cells: u32,
}

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    use super::GridText;

    /// Appends selected cell bytes from one row with copy mode's newline rules.
    pub fn append_selected_line(text: &GridText<'_>, bytes: &mut Vec<u8>, row: u32, start: u32, end: u32) {
        text.append_selected_line(bytes, row, start, end);
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::text_grid;
    use super::*;
    use crate::emulator::test_support::grid::{set_cell, set_padding, standalone_grid};
    use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
    use crate::kernel::colour::Colour;

    mod text_boundaries {
        use super::*;

        /// Given repeated raw bytes, when scanning in each direction, then the first matching column wins.
        #[test]
        fn direction_selects_the_first_raw_byte_match() {
            // Given
            let grid = text_grid(4, b"\xffa\xffa");
            let search = text_grid(1, b"\xff");
            let text = GridText::new(&grid);

            // When / Then
            assert_eq!(text.find_copy_text(&search, 0, 0..4, false, false), Some(0));
            assert_eq!(text.find_copy_text(&search, 0, 0..4, false, true), Some(2));
            assert_eq!(text.find_copy_text(&search, 0, 1..2, false, false), None);
            assert_eq!(text.find_copy_text(&search, 0, 2..2, false, true), None);
        }

        /// Given a wrapped row, when the match ends on its continuation, then the starting row owns it.
        #[test]
        fn wrapped_matches_keep_their_starting_column() {
            // Given
            let mut grid = text_grid(3, b"xxabxx");
            let search = text_grid(2, b"ab");
            grid.line_mut(0)
                .insert_flags(LineFlags::WRAPPED);
            let text = GridText::new(&grid);

            // When / Then
            assert_eq!(text.find_copy_text(&search, 0, 0..3, false, false), Some(2));
            assert_eq!(text.find_copy_text(&search, 0, 0..3, false, true), Some(2));
        }

        /// Given case variants, tabs and wrapping, when scanning, then copy-mode cell semantics are retained.
        #[test]
        fn text_scanning_preserves_direction_case_tabs_and_wrapped_rows() {
            // Given
            let grid = text_grid(6, b"abxaba");
            let search = text_grid(2, b"ab");

            // When / Then
            assert_eq!(GridText::new(&grid).find_copy_text(&search, 0, 0..6, false, false), Some(0));
            assert_eq!(GridText::new(&grid).find_copy_text(&search, 0, 0..6, false, true), Some(3));
            let uppercase = text_grid(2, b"AB");
            assert!(GridText::new(&uppercase).copy_text_matches(&search, 0, 0, true));
            assert!(!GridText::new(&uppercase).copy_text_matches(&search, 0, 0, false));
            let mut wrapped = text_grid(3, b"xxabxx");
            assert!(!GridText::new(&wrapped).copy_text_matches(&search, 2, 0, false));
            wrapped
                .line_mut(0)
                .insert_flags(LineFlags::WRAPPED);
            assert!(GridText::new(&wrapped).copy_text_matches(&search, 2, 0, false));
            let mut tabbed = text_grid(4, b"   x");
            set_cell(
                &mut tabbed,
                0,
                0,
                &Cell {
                    character: Utf8Char::from_parts(b"\t", 3),
                    flags: CellFlags::TAB,
                    ..Cell::default()
                },
            );
            assert!(GridText::new(&tabbed).copy_text_matches(&text_grid(2, b"\tx"), 0, 0, false));
        }
    }

    mod regex_text {
        use super::*;

        /// Given a suffix inside a line, when scanning either way, then only the true beginning satisfies an anchor.
        #[test]
        fn suffix_search_suppresses_only_beginning_anchors() {
            // Given
            let grid = text_grid(4, b"xaab");
            let text = GridText::new(&grid);
            for (pattern, expected) in [(b"^a".as_slice(), None), (b"^a|a", Some((1, 1)))] {
                let regex = PosixRegex::new(pattern, false).unwrap();
                // When / Then
                assert_eq!(text.find_regex(&regex, 0, 1..2, false), expected);
                assert_eq!(text.find_regex(&regex, 0, 1..2, true), expected);
            }
        }

        /// Given more than 2000 wrapped cells, when preparing a regex row, then only complete rows up to the limit join.
        #[test]
        fn wrapped_regex_text_stops_at_the_cell_limit() {
            // Given
            let mut grid = text_grid(1000, &vec![b'a'; 3000]);
            for row in 0..2 {
                grid.line_mut(row)
                    .insert_flags(LineFlags::WRAPPED);
            }
            // When
            let (bytes, cells) = GridText::new(&grid).regex_text(0, 0);
            // Then
            assert_eq!(cells, 2000);
            assert_eq!(bytes, &[b'a'; 2000]);
        }

        /// Given wide text, padding and a tab, when converting to regex bytes, then padding contributes
        /// no bytes and the suffix mapper retains tmux's preceding-padding match boundary.
        #[test]
        fn byte_text_preserves_wide_padding_and_tab_columns() {
            // Given
            let _fixture = crate::ui::test_support::UiFixture::new();
            let mut grid = standalone_grid(6, 1, 0);
            for (column, byte) in [(0, b'a'), (5, b'b')] {
                set_cell(
                    &mut grid,
                    column,
                    0,
                    &Cell {
                        character: Utf8Char::from_byte(byte),
                        ..GRID_DEFAULT_CELL
                    },
                );
            }
            set_cell(
                &mut grid,
                1,
                0,
                &Cell {
                    character: Utf8Char::from_parts("界".as_bytes(), 2),
                    ..GRID_DEFAULT_CELL
                },
            );
            set_padding(&mut grid, 2, 0, Colour::Default);
            set_cell(
                &mut grid,
                3,
                0,
                &Cell {
                    character: Utf8Char::from_parts(b"\t", 2),
                    flags: CellFlags::TAB,
                    ..GRID_DEFAULT_CELL
                },
            );
            set_padding(&mut grid, 4, 0, Colour::Default);
            let text = GridText::new(&grid);
            let regex = PosixRegex::new(b"b+", false).unwrap();

            // When / Then
            assert_eq!(text.stringify(0, 0..6), "a界\tb".as_bytes());
            // tmux's suffix scan accepts the zero-byte padding before b as the match's starting cell.
            assert_eq!(text.find_regex(&regex, 0, 0..6, false), Some((4, 2)));
            assert_eq!(text.find_regex(&regex, 0, 0..6, true), Some((4, 2)));
        }

        /// Given raw non-UTF-8 and an embedded NUL, when forming POSIX input, then bytes are retained
        /// until the first NUL and text after that terminator cannot match.
        #[test]
        fn regex_input_keeps_raw_bytes_and_stops_at_nul() {
            // Given
            let grid = text_grid(4, b"\xff\0bb");
            let text = GridText::new(&grid);
            let regex = PosixRegex::new(b"b+", false).unwrap();

            // When / Then
            assert_eq!(text.stringify(0, 0..4), b"\xff");
            assert_eq!(text.find_regex(&regex, 0, 0..4, false), None);
            assert_eq!(text.stringify(4, 0..4), b"");
        }
    }
}
