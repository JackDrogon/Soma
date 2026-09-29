use crate::terminal::colour::Colour;
use crate::terminal::grid::Cell;
use crate::terminal::screen::{Hyperlinks, Screen, Selection};
use crate::terminal::tty::{
    Tty, TtyCode, TtyFlags, TtyScreenMode, TtyStyleContext, tty_attributes, tty_check_codeset, tty_cursor,
    tty_default_attributes, tty_fake_bce, tty_margin_off, tty_putc, tty_putcode, tty_putcode_i, tty_putn,
    tty_region_off, tty_repeat_space, tty_update_mode_with_screen,
};
use smallvec::SmallVec;
use std::ptr;

use crate::terminal::grid::{CellAttributes, CellFlags, Line, LineFlags, grid_default_cell};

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
        self.line(row)
            .cell_at(column)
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
///
/// # Safety
/// `tty` must be an open tty and `s` a live screen; `style_ctx` is null or
/// valid for the call.
pub unsafe fn tty_draw_line(
    tty: *mut Tty,
    s: *mut Screen,
    px: u32,
    py: u32,
    count: u32,
    atx: u32,
    aty: u32,
    style_ctx: *const TtyStyleContext,
) {
    tty_draw_line_from(&mut *tty, &*s, px, py, count, atx, aty, style_ctx.as_ref());
}

pub(crate) unsafe fn tty_draw_line_from(
    tty: &mut Tty,
    screen: &impl DrawingSource,
    mut px: u32,
    py: u32,
    mut count: u32,
    mut atx: u32,
    aty: u32,
    style: Option<&TtyStyleContext>,
) {
    let default_style = TtyStyleContext {
        defaults: &raw const grid_default_cell,
        palette: ptr::null_mut(),
        dim: 0,
        hyperlinks: screen
            .hyperlinks()
            .map_or(ptr::null(), ptr::from_ref),
    };
    let style = style.unwrap_or(&default_style);
    let style_context = ptr::from_ref(style);
    let defaults = &*style.defaults;
    let draw_clear = |tty: &mut Tty, x: u32, y: u32, count: u32, background: Colour, wrapped: bool| {
        if count == 0 {
            return;
        }
        let (has_clear_to_end, has_clear_to_start, has_clear_characters) = {
            let term = tty.term();
            (term.has(TtyCode::TTYC_EL), term.has(TtyCode::TTYC_EL1), term.has(TtyCode::TTYC_ECH))
        };
        if !tty.overlay_checks_content()
            && !wrapped
            && count >= 10
            && tty_fake_bce(tty, defaults, background) == 0
        {
            if (x >= tty.width || count >= tty.width - x) && has_clear_to_end {
                tty_cursor(tty, x, y);
                tty_putcode(tty, TtyCode::TTYC_EL);
                return;
            }
            if x == 0 && has_clear_to_start {
                tty_cursor(tty, x + count - 1, y);
                tty_putcode(tty, TtyCode::TTYC_EL1);
                return;
            }
            if has_clear_characters {
                tty_cursor(tty, x, y);
                tty_putcode_i(tty, TtyCode::TTYC_ECH, count as i32);
                return;
            }
        }
        if x != 0 || !wrapped {
            tty_cursor(tty, x, y);
        }
        match count {
            1 => tty_putc(tty, b' '),
            2 => tty_putn(
                tty,
                b"  "
                    .as_ptr()
                    .cast(),
                2,
                2,
            ),
            _ => tty_repeat_space(tty, count),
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
    tty_update_mode_with_screen(tty, mode, screen.mode());
    tty_region_off(tty);
    tty_margin_off(tty);
    let mut last = grid_default_cell;
    last.background = defaults.background;
    tty_default_attributes(tty, Colour::Default, style_context);

    'draw: {
        // Step 2: padding cells at the start belong to a wide character left
        // of `px`; clear them in that character's background.
        let mut cell = Cell::default();
        let mut padding = 0;
        for x in px..px + count {
            cell = screen.cell(x, py);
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
                cell = screen.cell(x, py);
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
            tty_attributes(tty, &last, style_context);
            crate::log_debug!("tty_draw_line: clearing {padding} padding cells");
            draw_clear(tty, atx, aty, padding, background, false);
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
                    cell = screen.cell(px + i, py);
                    empty = empty_cells(&cell, &last, count - i);
                    if empty != 0 {
                        drawn = cell;
                    } else {
                        let shown = tty_check_codeset(tty, &cell);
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
                    tty_attributes(tty, &last, style_context);
                    draw_clear(tty, atx + run_start, aty, i - run_start, last.background, wrapped);
                    wrapped = false;
                } else if next_state != DrawState::Same && !pending.is_empty() {
                    tty_attributes(tty, &last, style_context);
                    let run_x = atx + i - pending_width;
                    if run_x != 0 || !wrapped {
                        tty_cursor(tty, run_x, aty);
                    }
                    if !last
                        .attributes
                        .contains(CellAttributes::CHARSET)
                    {
                        tty_putn(
                            tty,
                            pending
                                .as_ptr()
                                .cast(),
                            pending.len(),
                            pending_width,
                        );
                    } else {
                        for &byte in &pending {
                            tty_putc(tty, byte);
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
    tty_update_mode_with_screen(tty, mode, screen.mode());
}
