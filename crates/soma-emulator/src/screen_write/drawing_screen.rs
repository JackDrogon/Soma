use std::fmt;
use std::rc::Rc;

use smallvec::SmallVec;
use soma_kernel::cell::Cell;
use soma_platform::text_diagnostics::LoggedCharacterTable;

use crate::drawing_source::DrawingSource;
use crate::grid::line::{Line, LineFlags};
use crate::hyperlinks::Hyperlinks;
use crate::screen::screen::Screen;
use crate::screen::selection::Selection;
use crate::screen_output::ScreenAppearance;

/// A copy of one screen line's packed storage; cells are decoded only when
/// drawn, as C read them from the live grid.
struct DrawingLine {
    row: u32,
    line: Line,
}

/// Owned post-update rows and screen appearance used after releasing a live screen for TTY dispatch.
/// Shares the source character table to preserve packed-cell identities; hyperlink handles are
/// supplied separately by the drawing style. An empty default has no drawable captured rows.
#[derive(Default)]
pub struct DrawingScreen {
    characters: Option<Rc<LoggedCharacterTable>>,
    width: u32,
    mode: Option<ScreenAppearance>,
    selection: Option<Selection>,
    lines: SmallVec<[DrawingLine; 2]>,
    captured_lines: usize,
}

impl fmt::Debug for DrawingScreen {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TtyDrawingScreen")
            .field("width", &self.width)
            .field("captured_lines", &self.captured_lines)
            .finish_non_exhaustive()
    }
}

impl DrawingScreen {
    /// Copies an inclusive visible-row interval and its preceding row for wrap-aware drawing.
    /// Requires an initialized nonempty screen; bounds are clamped to its height. Selection/cursor
    /// facts are copied, while packed cells keep the original shared character-table identity.
    pub fn capture(source: &Screen, first_row: u32, last_row: u32) -> Self {
        let mut drawing = Self::default();
        drawing.capture_into(source, first_row, last_row);
        drawing
    }

    /// Refreshes owned rows while retaining their packed and extended storage for later commands.
    pub(crate) fn capture_into(&mut self, source: &Screen, first_row: u32, last_row: u32) {
        let grid = source.grid();
        let last_row = last_row.min(grid.height() - 1);
        let first_row = first_row
            .min(last_row)
            .max(1)
            - 1;
        self.captured_lines = (last_row - first_row + 1) as usize;
        self.lines
            .resize_with(
                self.lines
                    .len()
                    .max(self.captured_lines),
                || DrawingLine {
                    row: 0,
                    line: Line::default(),
                },
            );
        for (captured, row) in self.lines[..self.captured_lines]
            .iter_mut()
            .zip(first_row..=last_row)
        {
            captured.row = row;
            captured
                .line
                .clone_from(grid.line(grid.history_size() + row));
        }
        self.characters = Some(Rc::clone(grid.character_table()));
        self.width = grid.width();
        self.mode = Some(ScreenAppearance::from(source));
        self.selection = source
            .selection()
            .copied();
    }

    /// Borrows a visible row captured for this command; requesting any other row is a caller error.
    fn line(&self, row: u32) -> &Line {
        let captured = self.lines[..self.captured_lines]
            .iter()
            .find(|captured| captured.row == row)
            .expect("tty drawing row was not captured");
        &captured.line
    }
}

impl DrawingSource for DrawingScreen {
    fn width(&self) -> u32 {
        self.width
    }

    /// Decodes a captured row with the original character table; uncaptured rows are invalid queries.
    fn cell(&self, column: u32, row: u32) -> Cell {
        let characters = self
            .characters
            .as_ref()
            .expect("tty drawing row was not captured");
        self.line(row)
            .cell_at(characters, column)
    }

    fn stored_cell_count(&self, row: u32) -> u32 {
        self.line(row)
            .stored_cell_count()
    }

    fn line_flags(&self, row: u32) -> LineFlags {
        self.line(row)
            .flags()
    }

    /// Applies the copied selection rather than observing later changes to the source screen.
    fn selected_cell(&self, source: &Cell) -> Option<Cell> {
        self.selection
            .as_ref()
            .and_then(|selection| selection.selected_cell(source))
    }

    fn hyperlinks(&self) -> Option<&Hyperlinks> {
        None
    }

    fn mode(&self) -> Option<ScreenAppearance> {
        self.mode
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::attributes::CellAttributes;
    use soma_kernel::cell::GRID_DEFAULT_CELL;
    use soma_kernel::colour::colour::{AnsiColour, Colour};
    use soma_kernel::geometry::Point;
    use soma_text::utf8::utf8_char::Utf8Char;

    use super::*;
    use crate::test_fixtures::fixture::EmulatorFixture;

    #[test]
    fn recapture_reuses_rows_and_refreshes_extended_cells_after_shrinking() {
        use soma_test_harness::allocator;
        let fixture = EmulatorFixture::new();
        let mut screen = Screen::default();
        screen.init(fixture.screen_resources(), 20, 4, 0);
        for row in 0..4 {
            screen
                .grid_mut()
                .view_set_cell(
                    0,
                    row,
                    &Cell {
                        character: Utf8Char::from_parts("世".as_bytes(), 2),
                        ..GRID_DEFAULT_CELL
                    },
                );
        }
        let mut drawing = DrawingScreen::capture(&screen, 0, 3);
        let pointer = drawing
            .lines
            .as_ptr();
        screen
            .grid_mut()
            .view_set_cell(
                0,
                2,
                &Cell {
                    character: Utf8Char::from_parts("界".as_bytes(), 2),
                    foreground: Colour::Basic(AnsiColour::Red),
                    ..GRID_DEFAULT_CELL
                },
            );
        let before = allocator::allocation_count();
        drawing.capture_into(&screen, 2, 2);
        assert_eq!(
            drawing.cell(0, 2),
            screen
                .grid()
                .view_cell(0, 2)
        );
        drawing.capture_into(&screen, 0, 3);
        assert_eq!(
            drawing.cell(0, 2),
            screen
                .grid()
                .view_cell(0, 2)
        );
        assert_eq!(allocator::allocation_count() - before, 0);
        assert_eq!(
            drawing
                .lines
                .as_ptr(),
            pointer
        );
    }

    mod capture_state {
        use soma_kernel::option_choices::ModeKeys;

        use super::*;
        use crate::screen::default_cursor::CursorStyle;
        use crate::screen::screen::ScreenMode;

        /// Given history and a selection, when captured then changed, then drawing retains its visible state.
        #[test]
        fn snapshot_keeps_cursor_mode_selection_and_visible_rows() {
            // Given
            let fixture = EmulatorFixture::new();
            let mut screen = Screen::default();
            screen.init(fixture.screen_resources(), 4, 2, 10);
            screen
                .grid_mut()
                .view_set_cells(0, 0, &GRID_DEFAULT_CELL, b"old");
            screen
                .grid_mut()
                .view_set_cells(0, 1, &GRID_DEFAULT_CELL, b"new");
            screen
                .grid_mut()
                .view_scroll_region_up(fixture.history_clock(), 0, 1, Colour::Default);
            screen.set_cursor(Point {
                x: 2,
                y: 1,
            });
            screen.set_cursor_style(CursorStyle::Bar);
            screen.set_cursor_defaults(
                CursorStyle::Underline,
                ScreenMode::CURSOR_BLINKING,
                Colour::Rgb(1, 2, 3),
            );
            screen.set_selection(Some(Selection::new(
                false,
                ModeKeys::Emacs,
                (0, 0),
                (2, 0),
                0,
                Cell {
                    attributes: CellAttributes::REVERSE,
                    ..GRID_DEFAULT_CELL
                },
            )));
            let expected_mode = ScreenAppearance::from(&screen);

            // When
            let drawing = DrawingScreen::capture(&screen, 0, 1);
            screen.set_cursor(Point::default());
            screen.set_cursor_style(CursorStyle::Default);
            screen.set_selection(None);
            screen
                .grid_mut()
                .view_set_cells(0, 0, &GRID_DEFAULT_CELL, b"xxx");

            // Then
            assert_eq!(drawing.mode(), Some(expected_mode), "captured cursor mode changed");
            assert_eq!(drawing.width(), 4, "captured width changed");
            let cell = drawing.cell(0, 0);
            assert_eq!(
                cell.character
                    .as_bytes(),
                b"n",
                "capture read history instead of the visible row"
            );
            assert!(
                drawing
                    .selected_cell(&cell)
                    .unwrap()
                    .attributes
                    .contains(CellAttributes::REVERSE),
                "captured selection lost its reverse attribute"
            );
            assert_eq!(
                drawing
                    .cell(0, 1)
                    .character
                    .as_bytes(),
                b" ",
                "bottom row was not blank"
            );
        }
    }
}
