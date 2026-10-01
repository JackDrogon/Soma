use crate::geometry::Point;
use crate::terminal::colour::Colour;
use crate::terminal::grid::Cell;
use crate::terminal::screen::{Hyperlinks, Screen, Selection};
use crate::terminal::tty::{
    Tty, TtyCellStyle, TtyCode, TtyFlags, TtyOutputCommand, TtyOutputContext, TtyScreenMode,
};
use smallvec::SmallVec;
use std::rc::Rc;

use crate::terminal::grid::{CellAttributes, CellFlags, Line, LineFlags, grid_default_cell};
use crate::terminal::utf8::Utf8State;

/// Where [`tty_draw_line`] is in a run of cells it draws the same way.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DrawState {
    First,
    /// The run fills the line buffer and has to be written out.
    Flush,
    /// A cell that looks different from the one before.
    New1,
    /// A second different cell in a row.
    New2,
    /// Cells that are cleared rather than written.
    Empty,
    /// A cell that looks like the one before.
    Same,
    Done,
}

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
        let last_row = last_row.min(grid.height - 1);
        let mut lines = SmallVec::new();
        let first_row = first_row
            .min(last_row)
            .max(1)
            - 1;
        for row in first_row..=last_row {
            lines.push(DrawingLine {
                row,
                line: grid
                    .line(grid.history_size + row)
                    .clone(),
            });
        }
        Self {
            utf8: Some(Rc::clone(grid.utf8())),
            width: grid.width,
            cursor_x: source.cursor_x,
            cursor_y: source.cursor_y,
            mode: Some(TtyScreenMode::from(source)),
            selection: source.sel,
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
            .width
    }

    fn cell(&self, column: u32, row: u32) -> Cell {
        self.grid()
            .view_cell(column, row)
    }

    fn stored_cell_count(&self, row: u32) -> u32 {
        let grid = self.grid();
        grid.line(grid.history_size + row)
            .stored_cell_count()
    }

    fn line_flags(&self, row: u32) -> LineFlags {
        let grid = self.grid();
        grid.line(grid.history_size + row)
            .flags
    }

    fn selected_cell(&self, source: &Cell) -> Option<Cell> {
        self.sel
            .as_ref()
            .and_then(|selection| selection.selected_cell(source))
    }

    fn hyperlinks(&self) -> Option<&Hyperlinks> {
        self.hyperlinks
            .as_ref()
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
            .flags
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

impl DrawState {
    /// The name the debug log shows.
    #[inline]
    fn name(self) -> &'static str {
        match self {
            Self::First => "FIRST",
            Self::Flush => "FLUSH",
            Self::New1 => "NEW1",
            Self::New2 => "NEW2",
            Self::Empty => "EMPTY",
            Self::Same => "SAME",
            Self::Done => "DONE",
        }
    }
}

/// Bytes of a run of alike cells collected before they are written out.
const LINE_BUFFER_SIZE: usize = 1000;

/// How many cells from `cell` on can be cleared instead of written, at most
/// `available`; 0 when `cell` has to be written.
fn empty_cells(cell: &Cell, last: &Cell, available: u32) -> u32 {
    let width = u32::from(
        cell.character
            .width(),
    );
    if width > available {
        return available;
    }
    if cell
        .flags
        .contains(CellFlags::PADDING)
        || width == 0
    {
        return 1;
    }
    if cell
        .flags
        .contains(CellFlags::SELECTED)
    {
        return 0;
    }
    if cell.background != last.background
        || !cell
            .attributes
            .is_empty()
        || cell
            .link
            .is_some()
    {
        return 0;
    }
    if cell
        .flags
        .contains(CellFlags::CLEARED)
    {
        1
    } else if cell
        .flags
        .contains(CellFlags::TAB)
    {
        width
    } else if cell
        .character
        .as_bytes()
        == b" "
    {
        1
    } else {
        0
    }
}

/// Draws `count` cells of line `py` of screen `s`, from column `px`, at
/// terminal position `atx`,`aty`. Runs of alike cells are written together
/// and runs of blank cells cleared.
pub(crate) fn tty_draw_line(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    screen: &dyn DrawingSource,
    source: Point,
    mut count: u32,
    destination: Point,
    style: Option<TtyCellStyle<'_>>,
) {
    let Point {
        x: mut px,
        y: py,
    } = source;
    let Point {
        x: mut atx,
        y: aty,
    } = destination;
    let style = style.unwrap_or_else(|| TtyCellStyle::default().with_hyperlinks(screen.hyperlinks()));
    let defaults = style.defaults();
    let draw_clear = |tty: &mut Tty,
                      out: &mut TtyOutputContext<'_>,
                      x: u32,
                      y: u32,
                      count: u32,
                      background: Colour,
                      wrapped: bool| {
        if count == 0 {
            return;
        }
        let (has_clear_to_end, has_clear_to_start, has_clear_characters) = {
            let term = tty.term();
            (term.has(TtyCode::TTYC_EL), term.has(TtyCode::TTYC_EL1), term.has(TtyCode::TTYC_ECH))
        };
        if !out.overlay_checks_content() && !wrapped && count >= 10 && !tty.fake_bce(defaults, background) {
            if (x >= tty.width || count >= tty.width - x) && has_clear_to_end {
                tty.execute_output(out, TtyOutputCommand::Cursor(x, y));
                tty.put_code(out, TtyCode::TTYC_EL);
                return;
            }
            if x == 0 && has_clear_to_start {
                tty.execute_output(out, TtyOutputCommand::Cursor(x + count - 1, y));
                tty.put_code(out, TtyCode::TTYC_EL1);
                return;
            }
            if has_clear_characters {
                tty.execute_output(out, TtyOutputCommand::Cursor(x, y));
                tty.put_code_i(out, TtyCode::TTYC_ECH, count as i32);
                return;
            }
        }
        if x != 0 || !wrapped {
            tty.execute_output(out, TtyOutputCommand::Cursor(x, y));
        }
        match count {
            1 => tty.put_byte(out, b' '),
            2 => tty.put_text(out, b"  ", 2),
            _ => tty.repeat_space(out, count),
        }
    };
    crate::log_debug!("tty_draw_line: px={px} py={py} nx={count} atx={atx} aty={aty}");

    // Step 1: clip to the terminal and to the cells the line stores.
    if atx >= tty.width {
        return;
    }
    if count >= tty.width - atx {
        count = tty.width - atx;
    }
    if count == 0 {
        return;
    }
    let end = screen
        .width()
        .min(screen.stored_cell_count(py));
    crate::log_debug!(
        "tty_draw_line: drawing {px}-{},{py} (end {end}) at {atx},{aty}; defaults: fg={}, bg={}",
        px + count,
        i32::from(defaults.foreground),
        i32::from(defaults.background)
    );

    let saved_no_cursor = tty.flags & TtyFlags::NO_CURSOR;
    tty.flags |= TtyFlags::NO_CURSOR;
    let mode = tty.mode;
    tty.execute_output(out, TtyOutputCommand::Mode(mode, screen.mode()));
    tty.execute_output(out, TtyOutputCommand::RegionOff);
    tty.execute_output(out, TtyOutputCommand::MarginOff);
    let mut last = grid_default_cell;
    last.background = defaults.background;
    tty.default_attributes(out, Colour::Default, style);

    'draw: {
        // Step 2: padding cells at the start belong to a wide character left
        // of `px`; clear them in that character's background.
        let mut padding = 0;
        for x in px..px + count {
            let cell = screen.cell(x, py);
            if !cell
                .flags
                .contains(CellFlags::PADDING)
            {
                break;
            }
            padding += 1;
        }
        if padding != 0 {
            let mut owner = None;
            for x in (0..=px).rev() {
                let cell = screen.cell(x, py);
                if !cell
                    .flags
                    .contains(CellFlags::PADDING)
                {
                    owner = Some(cell);
                    break;
                }
            }
            let background = match owner {
                None => defaults.background,
                Some(owner) => {
                    if owner
                        .flags
                        .contains(CellFlags::SELECTED)
                        && let Some(selected) = screen.selected_cell(&owner)
                    {
                        selected.background
                    } else {
                        owner.background
                    }
                }
            };
            tty.execute_output(out, TtyOutputCommand::Attributes(&last, style));
            crate::log_debug!("tty_draw_line: clearing {padding} padding cells");
            draw_clear(tty, out, atx, aty, padding, background, false);
            if padding == end {
                break 'draw;
            }
            atx += padding;
            px += padding;
            count -= padding;
        }

        // Whether the terminal cursor is already here, having wrapped from
        // the end of the line above. C also takes an unknown cursor (UINT_MAX)
        // as past the end, so after a region reset it writes without moving,
        // wherever the terminal cursor really is; keep that.
        let mut wrapped = false;
        if py != 0
            && atx == 0
            && tty
                .cursor_x
                .is_none_or(|x| x >= tty.width)
            && count == tty.width
        {
            wrapped = screen
                .line_flags(py - 1)
                .contains(LineFlags::WRAPPED);
        }

        // Step 3: walk the cells, collecting runs of alike cells in `pending`
        // and writing or clearing each run when the next one starts.
        let mut i = 0;
        let mut run_start = 0;
        let mut pending: Vec<u8> = Vec::with_capacity(LINE_BUFFER_SIZE);
        let mut pending_width = 0;
        let mut current_state = DrawState::First;
        loop {
            let next_state;
            let empty;
            let drawn: Cell;
            if i == count {
                empty = 0;
                next_state = DrawState::Done;
                drawn = grid_default_cell;
            } else {
                if i > count {
                    crate::fatalx!("position {i} > width {count}");
                }
                if px >= end || i >= end - px {
                    empty = count - i;
                    drawn = grid_default_cell;
                } else {
                    let cell = screen.cell(px + i, py);
                    empty = empty_cells(&cell, &last, count - i);
                    if empty != 0 {
                        drawn = cell;
                    } else {
                        let shown = tty.check_codeset_for(&cell, out.flags());
                        drawn = if shown
                            .flags
                            .contains(CellFlags::SELECTED)
                            && let Some(selected) = screen.selected_cell(&shown)
                        {
                            selected
                        } else {
                            shown
                        };
                    }
                }
                next_state = if empty != 0 {
                    DrawState::Empty
                } else if current_state == DrawState::First {
                    DrawState::Same
                } else if drawn.looks_like(&last) {
                    if drawn
                        .character
                        .len()
                        > LINE_BUFFER_SIZE - pending.len()
                    {
                        DrawState::Flush
                    } else {
                        DrawState::Same
                    }
                } else if current_state == DrawState::New1 {
                    DrawState::New2
                } else {
                    DrawState::New1
                };
            }
            crate::log_debug!(
                "tty_draw_line: cell {} empty {empty}, bg {}; state: current {}, next {}",
                px + i,
                // C printed the colour with %u.
                i32::from(drawn.background) as u32,
                current_state.name(),
                next_state.name()
            );

            if next_state != current_state {
                if current_state == DrawState::Empty {
                    tty.execute_output(out, TtyOutputCommand::Attributes(&last, style));
                    draw_clear(tty, out, atx + run_start, aty, i - run_start, last.background, wrapped);
                    wrapped = false;
                } else if next_state != DrawState::Same && !pending.is_empty() {
                    tty.execute_output(out, TtyOutputCommand::Attributes(&last, style));
                    let run_x = atx + i - pending_width;
                    if run_x != 0 || !wrapped {
                        tty.execute_output(out, TtyOutputCommand::Cursor(run_x, aty));
                    }
                    if !last
                        .attributes
                        .contains(CellAttributes::CHARSET)
                    {
                        tty.put_text(out, &pending, pending_width);
                    } else {
                        for &byte in &pending {
                            tty.put_byte(out, byte);
                        }
                    }
                    pending.clear();
                    pending_width = 0;
                    wrapped = false;
                }
                run_start = i;
            }
            if next_state != DrawState::Empty {
                pending.extend_from_slice(
                    drawn
                        .character
                        .as_bytes(),
                );
                pending_width += u32::from(
                    drawn
                        .character
                        .width(),
                );
            }
            if next_state == DrawState::Done {
                break;
            }
            current_state = next_state;
            last = drawn;
            i += if empty != 0 {
                empty
            } else {
                u32::from(
                    drawn
                        .character
                        .width(),
                )
            };
        }
    }

    tty.flags = tty.flags & !TtyFlags::NO_CURSOR | saved_no_cursor;
    let mode = tty.mode;
    tty.execute_output(out, TtyOutputCommand::Mode(mode, screen.mode()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::server_client::{ClientFlags, dispatch_client_tty_output};
    use crate::terminal::colour::AnsiColour;
    use crate::terminal::tty::tests::Fixture;
    use crate::terminal::tty_term::{TermCaps, tty_term_apply};
    use crate::terminal::utf8::Utf8Char;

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
            .hyperlinks
            .as_ref()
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
                    ..grid_default_cell
                },
            );
        let drawing = TtyDrawingScreen::capture(&screen, 0, 0);
        let hyperlinks = screen
            .hyperlinks
            .clone();
        let style = TtyCellStyle::default().with_hyperlinks(hyperlinks.as_ref());
        let key = fixture
            .tty()
            .client_key();
        let mut outputs = Vec::new();

        // When
        for (source, style) in [(&screen as &dyn DrawingSource, None), (&drawing, Some(style))] {
            fixture.with_registered_tty(|tty| {
                *tty = Tty::new();
                tty.set_client_identity(core.handle(), key);
                let mut term = TermCaps::unregistered_for_test();
                for capability in [
                    b"cup=\x1b[%i%p1%d;%p2%dH".as_slice(),
                    b"sgr0=\x1b[0m",
                    b"el=\x1b[K",
                    b"Hls=\x1b]8;id=%p1%s;%p2%s\x1b\\\\",
                ] {
                    tty_term_apply(&mut term, capability, false);
                }
                tty.term = Some(term);
                tty.width = 20;
                tty.height = 3;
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
            outputs.push(fixture.with_registered_tty(|tty| tty.output_bytes()));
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
        grid.view_set_cells(0, 1, &grid_default_cell, b"a");
        grid.view_set_cell(
            1,
            1,
            &Cell {
                character: Utf8Char::from_parts("世".as_bytes(), 2),
                ..grid_default_cell
            },
        );
        grid.view_set_padding(2, 1, Colour::Default);
        grid.view_set_cell(
            3,
            1,
            &Cell {
                character: Utf8Char::from_byte(b'R'),
                foreground: Colour::Basic(AnsiColour::Red),
                ..grid_default_cell
            },
        );
        let drawing = TtyDrawingScreen::capture(&screen, 1, 1);
        let mut outputs = Vec::new();

        // When
        for source in [&screen as &dyn DrawingSource, &drawing] {
            let key = fixture
                .tty()
                .client_key();
            fixture
                .core()
                .with_registry_mut(|registry| {
                    registry
                        .client_mut(key)
                        .unwrap()
                        .flags
                        .insert(ClientFlags::UTF8);
                });
            fixture.with_registered_tty(|tty| {
                *tty = Tty::new();
                tty.set_client_identity(
                    fixture
                        .core()
                        .handle(),
                    key,
                );
                let mut term = TermCaps::unregistered_for_test();
                for capability in [
                    b"cup=\x1b[%i%p1%d;%p2%dH".as_slice(),
                    b"setaf=\x1b[3%p1%dm",
                    b"sgr0=\x1b[0m",
                    b"el=\x1b[K",
                    b"colors=8",
                ] {
                    tty_term_apply(&mut term, capability, false);
                }
                tty.term = Some(term);
                tty.width = 20;
                tty.height = 3;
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
            outputs.push(fixture.with_registered_tty(|tty| tty.output_bytes()));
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
