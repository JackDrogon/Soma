use crate::emulator::screen::{Hyperlinks, Screen, Selection};
use crate::emulator::screen_output::ScreenAppearance;
use crate::kernel::cell::Cell;
use smallvec::SmallVec;
use std::fmt;
use std::rc::Rc;

use crate::emulator::drawing_source::DrawingSource;
use crate::emulator::grid::{Line, LineFlags};
use crate::platform::text_diagnostics::LoggedCharacterTable;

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
    use super::*;
    use crate::emulator::screen_output::CellStyle;
    use crate::kernel::attributes::CellAttributes;
    use crate::kernel::cell::GRID_DEFAULT_CELL;
    use crate::kernel::colour::AnsiColour;
    use crate::kernel::colour::Colour;
    use crate::kernel::geometry::{Point, Size};
    use crate::text::utf8::Utf8Char;
    use crate::tty::term::TermCaps;
    use crate::tty::test_support::Fixture;
    use crate::tty::{Tty, TtyOutputCommand, test_support};

    #[test]
    fn recapture_reuses_rows_and_refreshes_extended_cells_after_shrinking() {
        let core = test_support::drawing_core();
        let mut screen = Screen::default();
        screen.init(
            core.ui_borrow()
                .screen_resources(),
            20,
            4,
            0,
        );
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
        let before = crate::process::test_support::allocation_stats::count();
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
        assert_eq!(crate::process::test_support::allocation_stats::count() - before, 0);
        assert_eq!(
            drawing
                .lines
                .as_ptr(),
            pointer
        );
    }

    mod capture_state {
        use super::*;
        use crate::emulator::screen::{CursorStyle, ScreenMode};
        use crate::kernel::option_choices::ModeKeys;

        /// Given history and a selection, when captured then changed, then drawing retains its visible state.
        #[test]
        fn snapshot_keeps_cursor_mode_selection_and_visible_rows() {
            // Given
            let fixture = Fixture::new();
            let core = fixture.core();
            let definition = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(definition, None);
            let mut screen = Screen::default();
            screen.init(
                core.ui_borrow()
                    .screen_resources(),
                4,
                2,
                10,
            );
            screen
                .grid_mut()
                .view_set_cells(0, 0, &GRID_DEFAULT_CELL, b"old");
            screen
                .grid_mut()
                .view_set_cells(0, 1, &GRID_DEFAULT_CELL, b"new");
            screen
                .grid_mut()
                .view_scroll_region_up(
                    core.ui_borrow()
                        .history_clock(),
                    0,
                    1,
                    Colour::Default,
                );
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

    /// Given a linked status cell, when drawn from a capture, then its OSC 8 bytes match the live screen.
    #[test]
    fn status_capture_draws_like_the_live_screen() {
        // Given
        let fixture = Fixture::new();
        let core = fixture.core();
        let extended_keys = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
        let globals = core
            .mux_borrow()
            .globals();
        globals
            .global_options()
            .borrow_mut()
            .set_default(extended_keys, None);
        let mut screen = Screen::default();
        screen.init(
            core.ui_borrow()
                .screen_resources(),
            20,
            1,
            0,
        );
        let links = screen
            .hyperlinks()
            .unwrap();
        let link = links
            .put(b"https://example.test/status", Some(b"status"))
            .unwrap();
        screen
            .grid_mut()
            .view_set_cell(
                0,
                0,
                &Cell {
                    character: Utf8Char::from_byte(b'S'),
                    link: Some(link),
                    ..GRID_DEFAULT_CELL
                },
            );
        let drawing = DrawingScreen::capture(&screen, 0, 0);
        let hyperlinks = screen
            .hyperlinks()
            .cloned();
        let style = CellStyle::default().with_hyperlinks(hyperlinks.as_ref());
        let key = fixture.client_key();
        let mut outputs = Vec::new();

        // When
        for (source, style) in [(&screen as &dyn DrawingSource, None), (&drawing, Some(style))] {
            fixture.with_registered_tty(|tty| {
                *tty = Tty::new();
                tty.set_client_identity(core.handle(), key);
                let mut term = Box::new(TermCaps::new(b"test", None));
                for capability in [
                    b"cup=\x1b[%i%p1%d;%p2%dH".as_slice(),
                    b"sgr0=\x1b[0m",
                    b"el=\x1b[K",
                    b"Hls=\x1b]8;id=%p1%s;%p2%s\x1b\\\\",
                ] {
                    term.apply(capability, false);
                }
                tty.install_term(term);
                tty.set_size(
                    Size {
                        width: 20,
                        height: 3,
                    },
                    tty.cell_pixels(),
                );
            });
            core.client_borrow()
                .output()
                .send(
                    key,
                    TtyOutputCommand::DrawLine {
                        screen: source,
                        source: Point {
                            x: 0,
                            y: 0,
                        },
                        count: 20,
                        destination: Point {
                            x: 0,
                            y: 2,
                        },
                        style,
                    },
                );
            outputs.push(test_support::tty_bytes(core, key));
        }

        // Then
        assert_eq!(outputs[0], outputs[1], "status capture changed the terminal bytes");
        let open_link = b"\x1b]8;id=tmux1;https://example.test/status\x1b\\";
        assert!(
            outputs[0]
                .windows(open_link.len())
                .any(|bytes| bytes == open_link),
            "live status drawing did not emit its hyperlink: {:?}",
            outputs[0]
        );
    }

    /// Given a line with ASCII, a wide character and colour, when captured, then drawing emits the live bytes.
    #[test]
    fn capture_draws_like_the_live_screen() {
        // Given
        let fixture = Fixture::new();
        let extended_keys = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
        let globals = fixture
            .core()
            .mux_borrow()
            .globals();
        let options = globals.global_options();
        options
            .borrow_mut()
            .set_default(extended_keys, None);
        let mut screen = Screen::default();
        screen.init(
            fixture
                .core()
                .ui_borrow()
                .screen_resources(),
            20,
            3,
            0,
        );
        let grid = screen.grid_mut();
        grid.view_set_cells(0, 1, &GRID_DEFAULT_CELL, b"a");
        grid.view_set_cell(
            1,
            1,
            &Cell {
                character: Utf8Char::from_parts("世".as_bytes(), 2),
                ..GRID_DEFAULT_CELL
            },
        );
        grid.view_set_padding(2, 1, Colour::Default);
        grid.view_set_cell(
            3,
            1,
            &Cell {
                character: Utf8Char::from_byte(b'R'),
                foreground: Colour::Basic(AnsiColour::Red),
                ..GRID_DEFAULT_CELL
            },
        );
        let drawing = DrawingScreen::capture(&screen, 1, 1);
        let mut outputs = Vec::new();

        // When
        for source in [&screen as &dyn DrawingSource, &drawing] {
            let key = fixture.client_key();
            fixture
                .core()
                .client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(key)
                        .unwrap()
                        .mark_utf8();
                });
            fixture.with_registered_tty(|tty| {
                *tty = Tty::new();
                tty.set_client_identity(
                    fixture
                        .core()
                        .handle(),
                    key,
                );
                let mut term = Box::new(TermCaps::new(b"test", None));
                for capability in [
                    b"cup=\x1b[%i%p1%d;%p2%dH".as_slice(),
                    b"setaf=\x1b[3%p1%dm",
                    b"sgr0=\x1b[0m",
                    b"el=\x1b[K",
                    b"colors=8",
                ] {
                    term.apply(capability, false);
                }
                tty.install_term(term);
                tty.set_size(
                    Size {
                        width: 20,
                        height: 3,
                    },
                    tty.cell_pixels(),
                );
            });
            let output = fixture
                .core()
                .client_borrow()
                .output();
            output.send(
                key,
                TtyOutputCommand::DrawLine {
                    screen: source,
                    source: Point {
                        x: 0,
                        y: 1,
                    },
                    count: 20,
                    destination: Point {
                        x: 0,
                        y: 1,
                    },
                    style: None,
                },
            );
            outputs.push(test_support::tty_bytes(fixture.core(), key));
        }

        // Then
        assert_eq!(outputs[0], outputs[1], "captured drawing changed the terminal bytes");
        assert!(
            outputs[0]
                .windows("a世".len())
                .any(|bytes| bytes == "a世".as_bytes()),
            "live drawing did not emit the wide character: {:?}",
            outputs[0]
        );
        assert!(
            outputs[0]
                .windows(5)
                .any(|bytes| bytes == b"\x1b[31m"),
            "live drawing did not emit red: {:?}",
            outputs[0]
        );
    }
}
