use std::ops;

use soma_emulator::grid::grid::Grid;
use soma_platform::posix_regex::PosixRegex;

use super::grid_text::GridText;

/// Select smart-case matching when raw search bytes contain no ASCII uppercase letter.
/// Non-ASCII bytes do not disable it. Port of `window_copy_is_lowercase()`.
fn window_copy_is_lowercase(text: &[u8]) -> bool {
    !text
        .iter()
        .any(u8::is_ascii_uppercase)
}

/// One search invocation's borrowed literal grid, smart-case policy and optional owned POSIX regex.
/// The search screen outlives this pattern; dropping it releases compiled regex resources.
pub struct CopySearchPattern<'a> {
    grid: &'a Grid,
    case_insensitive: bool,
    regex: Option<PosixRegex>,
}

impl<'a> CopySearchPattern<'a> {
    /// Select literal matching or compile serialized search-grid bytes with smart-case behavior.
    /// The grid is the one-row representation of `text`; invalid regex compilation returns `None`.
    pub fn new(grid: &'a Grid, text: &[u8], use_regex: bool) -> Option<Self> {
        let case_insensitive = window_copy_is_lowercase(text);
        if !use_regex {
            return Some(Self {
                grid,
                case_insensitive,
                regex: None,
            });
        }
        let pattern = GridText::new(grid).stringify(0, 0..grid.width());
        let regex = PosixRegex::new(&pattern, case_insensitive)?;
        Some(Self {
            grid,
            case_insensitive,
            regex: Some(regex),
        })
    }

    /// Borrows the compiled regex, if this invocation uses regex matching.
    pub(crate) fn regex(&self) -> Option<&PosixRegex> {
        self.regex
            .as_ref()
    }

    /// Find one literal/regex match starting in the row's exclusive column range in the requested direction.
    /// Return `(column, cell_span)`, possibly spanning wrapped rows, or `None` for no permitted match.
    pub(super) fn find(
        &mut self,
        grid: &Grid,
        row: u32,
        columns: ops::Range<u32>,
        reverse: bool,
    ) -> Option<(u32, u32)> {
        let Some(regex) = &mut self.regex else {
            return GridText::new(grid)
                .find_copy_text(self.grid, row, columns, self.case_insensitive, reverse)
                .map(|column| {
                    (
                        column,
                        self.grid
                            .width(),
                    )
                });
        };
        GridText::new(grid).find_regex(regex, row, columns, reverse)
    }

    /// Scan an inclusive backing-row interval in the requested direction, optionally wrapping once on exhaustion.
    /// Reverse regex search recovers overlapping wrapped starts; return absolute match coordinates or `None`.
    /// Port of `window_copy_search_jump()`; the grid must have positive width.
    pub fn jump(
        &mut self,
        grid: &Grid,
        (mut column, first_row): (u32, u32),
        last_row: u32,
        forward: bool,
        wrap: bool,
    ) -> Option<(u32, u32)> {
        if forward {
            for row in first_row..=last_row {
                if let Some((column, _)) = self.find(grid, row, column..grid.width(), false) {
                    return Some((column, row));
                }
                column = 0;
            }
        } else {
            let mut next_row = first_row + 1;
            while last_row < next_row {
                if let Some((mut column, width)) = self.find(grid, next_row - 1, 0..column + 1, true) {
                    if let Some(regex) = &mut self.regex {
                        (column, next_row) =
                            GridText::new(grid).backward_regex_overlap(regex, column, width, next_row, last_row);
                    }
                    return Some((column, next_row - 1));
                }
                column = grid.width() - 1;
                next_row -= 1;
            }
        }
        if !wrap {
            return None;
        }
        let start = if forward {
            (0, 0)
        } else {
            // An empty trimmed backing grid has no final row.
            (grid.width() - 1, (grid.history_size() + grid.height()).wrapping_sub(1))
        };
        self.jump(grid, start, first_row, forward, false)
    }
}

#[cfg(test)]
mod tests {
    use soma_emulator::grid::line::LineFlags;

    use super::super::test_fixtures::text_grid;
    use super::CopySearchPattern;

    #[test]
    fn search_pattern_wraps_in_both_directions_and_releases_compiled_regex() {
        let grid = text_grid(6, b"abxaba");
        let search = text_grid(2, b"ab");
        let mut pattern = CopySearchPattern::new(&search, b"ab", false).unwrap();
        assert_eq!(pattern.jump(&grid, (4, 0), 0, true, false), None);
        assert_eq!(pattern.jump(&grid, (4, 0), 0, true, true), Some((0, 0)));
        assert_eq!(pattern.jump(&grid, (0, 0), 0, false, true), Some((0, 0)));
        let regex_grid = text_grid(2, b"a+");
        let mut regex = CopySearchPattern::new(&regex_grid, b"a+", true).unwrap();
        assert_eq!(regex.find(&text_grid(6, b"aaa bb"), 0, 0..6, false), Some((0, 3)));
        assert!(CopySearchPattern::new(&text_grid(1, b"["), b"[", true).is_none());
    }

    mod regex_boundaries {
        use super::{CopySearchPattern, LineFlags, text_grid};

        /// Given a suffix starting inside a row, when searching, then NOTBOL suppresses only anchored branches.
        #[test]
        fn suffix_search_keeps_unanchored_first_byte_and_end_anchor() {
            // Given
            let grid = text_grid(4, b"xaab");
            for (bytes, expected, reverse_expected) in [
                (b"^a".as_slice(), None, None),
                (b"^a|a", Some((1, 1)), Some((1, 1))),
                (b"b$", Some((3, 1)), None),
            ] {
                let search = text_grid(bytes.len() as u32, bytes);
                let mut pattern = CopySearchPattern::new(&search, bytes, true).unwrap();
                // When / Then
                assert_eq!(pattern.find(&grid, 0, 1..4, false), expected, "{bytes:?}");
                assert_eq!(pattern.find(&grid, 0, 1..2, true), reverse_expected, "{bytes:?}");
            }
        }

        /// Given repeated matches, when searching backwards, then the last permitted match wins.
        #[test]
        fn reverse_search_preserves_column_limits_and_empty_match_rejection() {
            // Given
            let grid = text_grid(8, b"ab ab ab");
            let search = text_grid(3, b"ab+");
            let mut pattern = CopySearchPattern::new(&search, b"ab+", true).unwrap();

            // When / Then
            assert_eq!(pattern.find(&grid, 0, 0..8, true), Some((6, 2)));
            assert_eq!(pattern.find(&grid, 0, 0..6, true), Some((3, 2)));
            assert_eq!(pattern.find(&grid, 0, 1..8, false), Some((3, 2)));
            let empty_search = text_grid(2, b"z*");
            let mut empty = CopySearchPattern::new(&empty_search, b"z*", true).unwrap();
            assert_eq!(empty.find(&grid, 0, 0..8, false), None);
        }

        /// Given a wrapped word, when a regex spans two rows, then its start belongs to the first row.
        #[test]
        fn wrapped_regex_reports_cell_width_in_both_directions() {
            // Given
            let mut grid = text_grid(3, b"xxabxx");
            grid.line_mut(0)
                .insert_flags(LineFlags::WRAPPED);
            let search = text_grid(3, b"ab+");
            let mut pattern = CopySearchPattern::new(&search, b"ab+", true).unwrap();

            // When / Then
            assert_eq!(pattern.find(&grid, 0, 0..3, false), Some((2, 2)));
            assert_eq!(pattern.find(&grid, 0, 0..3, true), Some((2, 2)));
            assert_eq!(pattern.jump(&grid, (2, 1), 0, false, false), Some((2, 0)));
        }
    }
}
