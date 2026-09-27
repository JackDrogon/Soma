use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, Grid};
use crate::terminal::screen::Screen;
use crate::terminal::tty::{
    TtyFlags, tty, tty_attributes, tty_check_codeset, tty_code_code, tty_cursor, tty_default_attributes,
    tty_fake_bce, tty_margin_off, tty_putc, tty_putcode, tty_putcode_i, tty_putn, tty_region_off,
    tty_repeat_space, tty_style_ctx, tty_update_mode,
};
use crate::terminal::tty_term::tty_term_has;
use std::ptr;

use crate::terminal::grid::{
    CellAttributes, CellFlags, LineFlags, grid_cells_look_equal, grid_default_cell, grid_get_line,
};
use crate::terminal::grid_view::grid_view_get_cell;
use crate::terminal::screen::screen_select_cell;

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

/// Clears `count` cells at `x`,`y` in `background`, with an erase sequence
/// when it is shorter and safe, else with spaces. `wrapped` means the
/// terminal cursor already sits at `x` after wrapping from the line above.
unsafe fn tty_draw_line_clear(
    tty: *mut tty,
    x: u32,
    y: u32,
    count: u32,
    defaults: *const Cell,
    background: Colour,
    wrapped: bool,
) {
    if count == 0 {
        return;
    }
    let terminal = &*tty;
    let client = &*terminal.client;
    if client
        .overlay_check
        .is_none()
        && !wrapped
        && count >= 10
        && tty_fake_bce(tty, defaults, background) == 0
    {
        if (x >= (*tty).width || count >= (*tty).width - x)
            && tty_term_has((*tty).term, tty_code_code::TTYC_EL) != 0
        {
            tty_cursor(tty, x, y);
            tty_putcode(tty, tty_code_code::TTYC_EL);
            return;
        }
        if x == 0 && tty_term_has((*tty).term, tty_code_code::TTYC_EL1) != 0 {
            tty_cursor(tty, x + count - 1, y);
            tty_putcode(tty, tty_code_code::TTYC_EL1);
            return;
        }
        if tty_term_has((*tty).term, tty_code_code::TTYC_ECH) != 0 {
            tty_cursor(tty, x, y);
            tty_putcode_i(tty, tty_code_code::TTYC_ECH, count as i32);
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
}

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
    tty: *mut tty,
    s: *mut Screen,
    mut px: u32,
    py: u32,
    mut count: u32,
    mut atx: u32,
    aty: u32,
    mut style_ctx: *const tty_style_ctx,
) {
    let grid: *mut Grid = (*s).grid;
    let mut default_style_ctx = tty_style_ctx {
        defaults: &raw const grid_default_cell,
        palette: ptr::null_mut(),
        dim: 0,
        hyperlinks: (*s).hyperlinks_ptr(),
    };
    if style_ctx.is_null() {
        style_ctx = &raw mut default_style_ctx;
    }
    let defaults = (*style_ctx).defaults;
    crate::log_debug!("tty_draw_line: px={px} py={py} nx={count} atx={atx} aty={aty}");

    // Step 1: clip to the terminal and to the cells the line stores.
    if atx >= (*tty).width {
        return;
    }
    if count >= (*tty).width - atx {
        count = (*tty).width - atx;
    }
    if count == 0 {
        return;
    }
    let stored = (*grid_get_line(grid, (*grid).history_size + py)).stored_cell_count();
    let grid_ref = &*grid;
    let end = grid_ref
        .width
        .min(stored);
    crate::log_debug!(
        "tty_draw_line: drawing {px}-{},{py} (end {end}) at {atx},{aty}; defaults: fg={}, bg={}",
        px + count,
        i32::from((*defaults).foreground),
        i32::from((*defaults).background)
    );

    let saved_no_cursor = (*tty).flags & TtyFlags::NO_CURSOR;
    (*tty).flags |= TtyFlags::NO_CURSOR;
    tty_update_mode(tty, (*tty).mode, s);
    tty_region_off(tty);
    tty_margin_off(tty);
    let mut last = grid_default_cell;
    last.background = (*defaults).background;
    tty_default_attributes(tty, Colour::Default, style_ctx);

    'draw: {
        // Step 2: padding cells at the start belong to a wide character left
        // of `px`; clear them in that character's background.
        let mut cell = Cell::default();
        let mut padding = 0;
        for x in px..px + count {
            grid_view_get_cell(grid, x, py, &mut cell);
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
                grid_view_get_cell(grid, x, py, &mut cell);
                if !cell
                    .flags
                    .contains(CellFlags::PADDING)
                {
                    owner = Some(cell);
                    break;
                }
            }
            let background = match owner {
                None => (*defaults).background,
                Some(owner) => {
                    let mut selected = owner;
                    if owner
                        .flags
                        .contains(CellFlags::SELECTED)
                        && screen_select_cell(s, &mut selected, &owner)
                    {
                        selected.background
                    } else {
                        owner.background
                    }
                }
            };
            tty_attributes(tty, &last, style_ctx);
            crate::log_debug!("tty_draw_line: clearing {padding} padding cells");
            tty_draw_line_clear(tty, atx, aty, padding, defaults, background, false);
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
            && (*tty)
                .cursor_x
                .is_none_or(|x| x >= (*tty).width)
            && count == (*tty).width
        {
            let above = grid_get_line(grid, (*grid).history_size + py - 1);
            wrapped = (*above)
                .flags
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
                    grid_view_get_cell(grid, px + i, py, &mut cell);
                    empty = empty_cells(&cell, &last, count - i);
                    if empty != 0 {
                        drawn = cell;
                    } else {
                        let shown = tty_check_codeset(tty, &cell);
                        let mut selected = shown;
                        drawn = if shown
                            .flags
                            .contains(CellFlags::SELECTED)
                            && screen_select_cell(s, &mut selected, &shown)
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
                } else if grid_cells_look_equal(&drawn, &last) != 0 {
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
                    tty_attributes(tty, &last, style_ctx);
                    tty_draw_line_clear(
                        tty,
                        atx + run_start,
                        aty,
                        i - run_start,
                        defaults,
                        last.background,
                        wrapped,
                    );
                    wrapped = false;
                } else if next_state != DrawState::Same && !pending.is_empty() {
                    tty_attributes(tty, &last, style_ctx);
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

    (*tty).flags = (*tty).flags & !TtyFlags::NO_CURSOR | saved_no_cursor;
    tty_update_mode(tty, (*tty).mode, s);
}
