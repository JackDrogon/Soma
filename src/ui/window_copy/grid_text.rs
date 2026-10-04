use super::*;
use crate::platform::posix_regex::PosixRegex;

/// Copy-mode text and regex operations over a borrowed terminal grid.
#[derive(Clone, Copy)]
pub(super) struct GridText<'a> {
    grid: &'a Grid,
}

impl<'a> GridText<'a> {
    pub(super) fn new(grid: &'a Grid) -> Self {
        Self {
            grid,
        }
    }

    /// Appends selected cell bytes, omitting a newline only at the end of a wrapped row.
    pub(super) fn append_selected_line(&self, bytes: &mut Vec<u8>, row: u32, start: u32, end: u32) {
        if start > end {
            return;
        }
        let grid = self.grid;
        let line = grid.line(row);
        let wrapped = line
            .flags()
            .contains(LineFlags::WRAPPED)
            && line.stored_cell_count() <= grid.width();
        let length = if wrapped {
            line.stored_cell_count()
        } else {
            grid.line_length(row)
        };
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
}

impl GridText<'_> {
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
        let bytes = buffer.to_bytes();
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

    pub(super) fn stringify(&self, row: u32, columns: std::ops::Range<u32>) -> CString {
        build_c_string(|writer| self.append_text(writer, row, columns))
    }

    fn regex_text(&self, row: u32, first: u32) -> (CString, u32) {
        let grid = self.grid;
        let mut cells = grid.width() - first;
        // Copy-mode -s can trim every visible blank line, leaving no final row.
        let last_row = (grid.history_size() + grid.height()).wrapping_sub(1);
        let buffer = build_c_string(|writer| {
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
        let utf8 = self
            .grid
            .utf8();
        utf8.unpack(line.extended_character(cell))
    }

    fn last_regex_match(
        &self,
        region: CopyRegexRegion,
        buffer: &CStr,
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
        let bytes = buffer.to_bytes();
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

#[derive(Clone, Copy)]
struct CopyRegexRegion {
    row: u32,
    first: u32,
    last: u32,
    cells: u32,
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use crate::terminal::grid::test_support::standalone_grid;

    /// A grid of byte cells, including bytes that are not valid UTF-8.
    pub(crate) fn text_grid(width: u32, bytes: &[u8]) -> Grid {
        let rows = bytes.len() as u32 / width;
        let mut grid = standalone_grid(width, rows, 0);
        for (index, &byte) in bytes
            .iter()
            .enumerate()
        {
            grid.set_cell(
                index as u32 % width,
                index as u32 / width,
                &Cell {
                    character: Utf8Char::from_byte(byte),
                    ..Cell::default()
                },
            );
        }
        grid
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::text_grid;
    use super::*;
    use crate::terminal::grid::test_support::standalone_grid;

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
            tabbed.set_cell(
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
            assert_eq!(bytes.to_bytes(), &[b'a'; 2000]);
        }

        /// Given wide text, padding and a tab, when converting to regex bytes, then padding contributes
        /// no bytes and the suffix mapper retains tmux's preceding-padding match boundary.
        #[test]
        fn byte_text_preserves_wide_padding_and_tab_columns() {
            // Given
            let _core = crate::app::core::test_support::test_core();
            let mut grid = standalone_grid(6, 1, 0);
            for (column, byte) in [(0, b'a'), (5, b'b')] {
                grid.set_cell(
                    column,
                    0,
                    &Cell {
                        character: Utf8Char::from_byte(byte),
                        ..GRID_DEFAULT_CELL
                    },
                );
            }
            grid.set_cell(
                1,
                0,
                &Cell {
                    character: Utf8Char::from_parts("界".as_bytes(), 2),
                    ..GRID_DEFAULT_CELL
                },
            );
            grid.set_padding(2, 0, Colour::Default);
            grid.set_cell(
                3,
                0,
                &Cell {
                    character: Utf8Char::from_parts(b"\t", 2),
                    flags: CellFlags::TAB,
                    ..GRID_DEFAULT_CELL
                },
            );
            grid.set_padding(4, 0, Colour::Default);
            let text = GridText::new(&grid);
            let regex = PosixRegex::new(b"b+", false).unwrap();

            // When / Then
            assert_eq!(
                text.stringify(0, 0..6)
                    .to_bytes(),
                "a界\tb".as_bytes()
            );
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
            assert_eq!(
                text.stringify(0, 0..4)
                    .to_bytes(),
                b"\xff"
            );
            assert_eq!(text.find_regex(&regex, 0, 0..4, false), None);
            assert_eq!(
                text.stringify(4, 0..4)
                    .to_bytes(),
                b""
            );
        }
    }
}
