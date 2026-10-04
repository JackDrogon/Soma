use crate::terminal::grid::Cell;
use crate::terminal::screen::{Hyperlinks, Screen, Selection};
use crate::terminal::tty::TtyScreenMode;
use smallvec::SmallVec;
use std::rc::Rc;

use crate::terminal::grid::{Line, LineFlags};
use crate::terminal::utf8::Utf8State;

/// A copy of one screen line's packed storage; cells are decoded only when
/// drawn, as C read them from the live grid.
struct DrawingLine {
    row: u32,
    line: Line,
}

#[derive(Default)]
pub(crate) struct TtyDrawingScreen {
    utf8: Option<Rc<Utf8State>>,
    width: u32,
    cursor_x: u32,
    cursor_y: u32,
    mode: Option<TtyScreenMode>,
    selection: Option<Selection>,
    lines: SmallVec<[DrawingLine; 2]>,
}

impl TtyDrawingScreen {
    pub(crate) fn capture(source: &Screen, first_row: u32, last_row: u32) -> Self {
        let grid = source.grid();
        let cursor = source.cursor();
        let last_row = last_row.min(grid.height() - 1);
        let mut lines = SmallVec::new();
        let first_row = first_row
            .min(last_row)
            .max(1)
            - 1;
        for row in first_row..=last_row {
            lines.push(DrawingLine {
                row,
                line: grid
                    .line(grid.history_size() + row)
                    .clone(),
            });
        }
        Self {
            utf8: Some(Rc::clone(grid.utf8())),
            width: grid.width(),
            cursor_x: cursor.x,
            cursor_y: cursor.y,
            mode: Some(TtyScreenMode::from(source)),
            selection: source
                .selection()
                .copied(),
            lines,
        }
    }

    pub(crate) fn cursor(&self) -> (u32, u32) {
        (self.cursor_x, self.cursor_y)
    }

    fn line(&self, row: u32) -> &Line {
        let captured = self
            .lines
            .iter()
            .find(|captured| captured.row == row)
            .expect("tty drawing row was not captured");
        &captured.line
    }
}

pub(crate) trait DrawingSource {
    fn width(&self) -> u32;
    fn cell(&self, column: u32, row: u32) -> Cell;
    fn stored_cell_count(&self, row: u32) -> u32;
    fn line_flags(&self, row: u32) -> LineFlags;
    fn selected_cell(&self, source: &Cell) -> Option<Cell>;
    fn hyperlinks(&self) -> Option<&Hyperlinks>;
    fn mode(&self) -> Option<TtyScreenMode>;
}

impl DrawingSource for Screen {
    fn width(&self) -> u32 {
        self.grid()
            .width()
    }

    fn cell(&self, column: u32, row: u32) -> Cell {
        self.grid()
            .view_cell(column, row)
    }

    fn stored_cell_count(&self, row: u32) -> u32 {
        let grid = self.grid();
        grid.line(grid.history_size() + row)
            .stored_cell_count()
    }

    fn line_flags(&self, row: u32) -> LineFlags {
        let grid = self.grid();
        grid.line(grid.history_size() + row)
            .flags()
    }

    fn selected_cell(&self, source: &Cell) -> Option<Cell> {
        self.selection()
            .and_then(|selection| selection.selected_cell(source))
    }

    fn hyperlinks(&self) -> Option<&Hyperlinks> {
        self.hyperlinks()
    }

    fn mode(&self) -> Option<TtyScreenMode> {
        Some(TtyScreenMode::from(self))
    }
}

impl DrawingSource for TtyDrawingScreen {
    fn width(&self) -> u32 {
        self.width
    }

    fn cell(&self, column: u32, row: u32) -> Cell {
        let utf8 = self
            .utf8
            .as_ref()
            .expect("tty drawing row was not captured");
        self.line(row)
            .cell_at(utf8, column)
    }

    fn stored_cell_count(&self, row: u32) -> u32 {
        self.line(row)
            .stored_cell_count()
    }

    fn line_flags(&self, row: u32) -> LineFlags {
        self.line(row)
            .flags()
    }

    fn selected_cell(&self, source: &Cell) -> Option<Cell> {
        self.selection
            .as_ref()
            .and_then(|selection| selection.selected_cell(source))
    }

    fn hyperlinks(&self) -> Option<&Hyperlinks> {
        None
    }

    fn mode(&self) -> Option<TtyScreenMode> {
        self.mode
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::server_client::dispatch_client_tty_output;
    use crate::geometry::{Point, Size};
    use crate::terminal::colour::AnsiColour;
    use crate::terminal::colour::Colour;
    use crate::terminal::grid::{CellAttributes, GRID_DEFAULT_CELL};
    use crate::terminal::tty::tests::Fixture;
    use crate::terminal::tty::{Tty, TtyCellStyle, TtyOutputCommand};
    use crate::terminal::tty_term::TermCaps;
    use crate::terminal::utf8::Utf8Char;

    mod capture_state {
        use super::*;
        use crate::terminal::screen::{CursorStyle, ModeKeys, ScreenMode};

        /// Given history and a selection, when captured then changed, then drawing retains its visible state.
        #[test]
        fn snapshot_keeps_cursor_mode_selection_and_visible_rows() {
            // Given
            let fixture = Fixture::new();
            let core = fixture.core();
            let definition = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
            core.global_options()
                .borrow_mut()
                .set_default(core, definition);
            let mut screen = Screen::default();
            screen.init(core, 4, 2, 10);
            screen
                .grid_mut()
                .view_set_cells(0, 0, &GRID_DEFAULT_CELL, b"old");
            screen
                .grid_mut()
                .view_set_cells(0, 1, &GRID_DEFAULT_CELL, b"new");
            screen
                .grid_mut()
                .view_scroll_region_up(core, 0, 1, Colour::Default);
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
            screen.set_selection(Some(Selection {
                hidden: false,
                rectangle: false,
                mode_keys: ModeKeys::Emacs,
                start_x: 0,
                start_y: 0,
                end_x: 2,
                end_y: 0,
                clip_x: 0,
                cell: Cell {
                    attributes: CellAttributes::REVERSE,
                    ..GRID_DEFAULT_CELL
                },
            }));
            let expected_mode = TtyScreenMode::from(&screen);

            // When
            let drawing = TtyDrawingScreen::capture(&screen, 0, 1);
            screen.set_cursor(Point::default());
            screen.set_cursor_style(CursorStyle::Default);
            screen.set_selection(None);
            screen
                .grid_mut()
                .view_set_cells(0, 0, &GRID_DEFAULT_CELL, b"xxx");

            // Then
            assert_eq!(drawing.cursor(), (2, 1), "captured cursor followed the live screen");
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
        core.global_options()
            .borrow_mut()
            .set_default(core, extended_keys);
        let mut screen = Screen::default();
        screen.init(core, 20, 1, 0);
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
        let drawing = TtyDrawingScreen::capture(&screen, 0, 0);
        let hyperlinks = screen
            .hyperlinks()
            .cloned();
        let style = TtyCellStyle::default().with_hyperlinks(hyperlinks.as_ref());
        let key = fixture.client_key();
        let mut outputs = Vec::new();

        // When
        for (source, style) in [(&screen as &dyn DrawingSource, None), (&drawing, Some(style))] {
            fixture.with_registered_tty(|tty| {
                *tty = Tty::new();
                tty.set_client_identity(core.handle(), key);
                let mut term = Box::new(TermCaps::new(None, b"test", None));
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
            dispatch_client_tty_output(
                core,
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
            outputs.push(crate::terminal::tty::test_support::tty_bytes(core, key));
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
        let options = fixture
            .core()
            .global_options();
        options
            .borrow_mut()
            .set_default(fixture.core(), extended_keys);
        let mut screen = Screen::default();
        screen.init(fixture.core(), 20, 3, 0);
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
        let drawing = TtyDrawingScreen::capture(&screen, 1, 1);
        let mut outputs = Vec::new();

        // When
        for source in [&screen as &dyn DrawingSource, &drawing] {
            let key = fixture.client_key();
            fixture
                .core()
                .with_registry_mut(|registry| {
                    registry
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
                let mut term = Box::new(TermCaps::new(None, b"test", None));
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
            dispatch_client_tty_output(
                fixture.core(),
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
            outputs.push(crate::terminal::tty::test_support::tty_bytes(fixture.core(), key));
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
