use soma_emulator::drawing_context::DrawingFacts;
use soma_emulator::screen_output::{DrawingFlags, ScreenOutputCommand};
use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};
use soma_kernel::colour::colour::Colour;
use soma_kernel::geometry::{Point, Rect, Size};

use super::tty::TtyFlags;
use super::tty_output_context::{TtyEffects, TtyOutputContext};
use crate::client_tty::tty::Tty;
use crate::term::{TermFlags, TtyCode};

/// Applies emulator drawing intent using the terminal's capabilities and prepared context.
pub(super) struct TtyCommandExecutor;

impl TtyCommandExecutor {
    /// Applies a prepared drawing command to one borrowed terminal and accumulates deferred effects.
    /// The context supplies pre-update geometry and post-update drawing rows. Handlers queue bytes
    /// or request redraws rather than re-entering the client registry from this output borrow.
    pub(super) fn execute(
        command: ScreenOutputCommand<'_>,
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &DrawingFacts,
    ) -> TtyEffects {
        match command {
            ScreenOutputCommand::RedrawLine(count) => Self::redraw_line(tty, out, context, count),
            ScreenOutputCommand::InsertCharacters(count) => {
                Self::edit_characters(tty, out, context, count, TtyCode::TTYC_ICH, TtyCode::TTYC_ICH1)
            }
            ScreenOutputCommand::DeleteCharacters(count) => {
                Self::edit_characters(tty, out, context, count, TtyCode::TTYC_DCH, TtyCode::TTYC_DCH1)
            }
            ScreenOutputCommand::ClearCharacters(count) => {
                let cursor = context.cursor();
                tty.default_attributes(out, context.background(), context.cell_style());
                tty.clear_pane_line(out, context, cursor.y, cursor.x, count, context.background());
                out.effects()
            }
            ScreenOutputCommand::InsertLines(count) => {
                Self::edit_lines(tty, out, context, count, TtyCode::TTYC_IL, TtyCode::TTYC_IL1)
            }
            ScreenOutputCommand::DeleteLines(count) => {
                Self::edit_lines(tty, out, context, count, TtyCode::TTYC_DL, TtyCode::TTYC_DL1)
            }
            ScreenOutputCommand::ReverseIndex => Self::reverse_index(tty, out, context),
            ScreenOutputCommand::ScrollUp(count) => Self::scroll_up(tty, out, context, count),
            ScreenOutputCommand::ScrollDown(count) => Self::scroll_down(tty, out, context, count),
            ScreenOutputCommand::ClearEndOfScreen => Self::clear_end_of_screen(tty, out, context),
            ScreenOutputCommand::ClearStartOfScreen => Self::clear_start_of_screen(tty, out, context),
            ScreenOutputCommand::ClearScreen => Self::clear_screen(tty, out, context),
            ScreenOutputCommand::AlignmentTest => Self::alignment_test(tty, out, context),
            ScreenOutputCommand::Cell(cell) => Self::write_cell(tty, out, context, cell),
            ScreenOutputCommand::Cells {
                cell,
                bytes,
            } => Self::write_cells(tty, out, context, cell, bytes),
            ScreenOutputCommand::SetSelection {
                clip,
                data,
            } => tty.set_selection(out, clip, data),
            ScreenOutputCommand::RawString(bytes) => Self::raw_string(tty, out, bytes),
            ScreenOutputCommand::SyncStart => Self::start_command_sync(tty, out, context),
        }
    }
    /// Draws the requested row span from the captured post-update screen, clipping to visible ranges.
    /// Derived from `tty_cmd_redrawline()`; viewport clipping preserves the source offset.
    fn redraw_line(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &DrawingFacts,
        count: u32,
    ) -> TtyEffects {
        let cursor = context.cursor();
        let (cursor_x, cursor_y) = (cursor.x, cursor.y);
        let Some((columns, row)) = context.clamp_line(cursor_x, cursor_y, count) else {
            return out.effects();
        };
        tty.draw_line(
            out,
            context.drawing_screen(),
            Point {
                x: cursor_x + columns.skip,
                y: cursor_y,
            },
            columns.length,
            Point {
                x: columns.start,
                y: row,
            },
            Some(context.cell_style()),
        );
        out.effects()
    }

    /// Inserts or deletes characters using the supplied repeat capabilities when the full row is safe.
    /// Ports `tty_cmd_insertcharacter()`/`tty_cmd_deletecharacter()`; clipping, overlays, missing
    /// capabilities or emulated background erase redraw the row instead of shifting adjacent content.
    fn edit_characters(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &DrawingFacts,
        count: u32,
        code: TtyCode,
        code1: TtyCode,
    ) -> TtyEffects {
        let cursor = context.cursor();
        let (has_code, has_code1) = {
            let term = tty.term();
            (term.has(code), term.has(code1))
        };
        if context
            .flags()
            .contains(DrawingFlags::WINDOW_BIGGER)
            || !tty.full_width(context)
            || tty.fake_bce(context.defaults(), context.background())
            || !has_code && !has_code1
        {
            tty.draw_pane(out, context, cursor.y);
            return out.effects();
        }
        tty.default_attributes(out, context.background(), context.cell_style());
        tty.cursor_pane_output(out, context, context.cursor());
        tty.emulate_repeat(out, code, code1, count);
        out.effects()
    }

    /// Inserts or deletes lines inside the captured scroll region, invalidating the cached cursor.
    /// Ports `tty_cmd_insertline()`/`tty_cmd_deleteline()`; unsuitable geometry, overlays or terminal
    /// capabilities fall back to region redraw without emitting line-edit sequences.
    fn edit_lines(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &DrawingFacts,
        count: u32,
        code: TtyCode,
        code1: TtyCode,
    ) -> TtyEffects {
        let size = context.size();
        let (has_region, has_code1) = {
            let term = tty.term();
            (term.has(TtyCode::TTYC_CSR), term.has(code1))
        };
        if context
            .flags()
            .contains(DrawingFlags::WINDOW_BIGGER)
            || !tty.full_width(context)
            || tty.fake_bce(context.defaults(), context.background())
            || !has_region
            || !has_code1
            || size.width == 1
            || size.height == 1
        {
            tty.redraw_region(out, context);
            return out.effects();
        }
        tty.default_attributes(out, context.background(), context.cell_style());
        tty.region_pane_output(out, context, context.scroll_upper(), context.scroll_lower());
        tty.margin_off_output(out);
        tty.cursor_pane_output(out, context, context.cursor());
        tty.emulate_repeat(out, code, code1, count);
        tty.set_cursor_x(None);
        tty.cursor_mut()
            .set_row(None);
        out.effects()
    }
    /// Tests whether geometry, overlays or missing scroll/BCE support require a redraw instead.
    /// Horizontal margins permit narrow-pane scrolling; one-cell dimensions are never scrolled in place.
    fn cannot_scroll(tty: &Tty, context: &DrawingFacts) -> bool {
        let size = context.size();
        let term = tty.term();
        let has_margins = term
            .flags()
            .contains(TermFlags::DECSLRM);
        let has_region = term.has(TtyCode::TTYC_CSR);
        context
            .flags()
            .contains(DrawingFlags::WINDOW_BIGGER)
            || !tty.full_width(context) && !has_margins
            || tty.fake_bce(context.defaults(), Colour::Default)
            || !has_region
            || size.width == 1
            || size.height == 1
    }

    fn has_reverse_index(tty: &Tty) -> bool {
        let term = tty.term();
        term.has(TtyCode::TTYC_RI) || term.has(TtyCode::TTYC_RIN)
    }
    /// Sets clearing attributes, vertical region and pane margins in that order before scrolling.
    fn prepare_scroll(tty: &mut Tty, out: &mut TtyOutputContext<'_>, context: &DrawingFacts) -> TtyEffects {
        tty.default_attributes(out, context.background(), context.cell_style());
        tty.region_pane_output(out, context, context.scroll_upper(), context.scroll_lower());
        tty.margin_pane_output(out, context);
        out.effects()
    }

    /// Scrolls down one row only when the captured cursor is at the upper region edge.
    /// Port of `tty_cmd_reverseindex()`; uses RI before RIN, or redraws when scrolling is unsafe.
    fn reverse_index(tty: &mut Tty, out: &mut TtyOutputContext<'_>, context: &DrawingFacts) -> TtyEffects {
        let cursor = context.cursor();
        if cursor.y != context.scroll_upper() {
            return out.effects();
        }
        if Self::cannot_scroll(tty, context) || !Self::has_reverse_index(tty) {
            tty.redraw_region(out, context);
            return out.effects();
        }
        Self::prepare_scroll(tty, out, context);
        tty.cursor_pane_output(
            out,
            context,
            Point {
                x: cursor.x,
                y: context.scroll_upper(),
            },
        );
        let term = tty.term();
        if term.has(TtyCode::TTYC_RI) {
            tty.put_code(out, TtyCode::TTYC_RI);
        } else {
            tty.put_code_i(out, TtyCode::TTYC_RIN, 1);
        }
        out.effects()
    }

    /// Scrolls the prepared pane region up with newlines for one row or missing INDN, otherwise INDN.
    /// Port of `tty_cmd_scrollup()`; unsafe scroll geometry requests a region redraw instead.
    fn scroll_up(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &DrawingFacts,
        count: u32,
    ) -> TtyEffects {
        if Self::cannot_scroll(tty, context) {
            tty.redraw_region(out, context);
            return out.effects();
        }
        Self::prepare_scroll(tty, out, context);
        let term = tty.term();
        let region = tty
            .cursor()
            .region();
        if count == 1 || !term.has(TtyCode::TTYC_INDN) {
            if term
                .flags()
                .contains(TermFlags::DECSLRM)
            {
                tty.cursor_output(out, region.right, region.lower);
            } else {
                tty.cursor_output(out, 0, region.lower);
            }
            for _ in 0..count {
                tty.put_byte(out, b'\n');
            }
        } else {
            let y = tty
                .cursor()
                .row()
                .unwrap_or(0);
            tty.cursor_output(out, 0, y);
            tty.put_code_i(out, TtyCode::TTYC_INDN, count as i32);
        }
        out.effects()
    }

    /// Scrolls the pane region down, preferring counted RIN to repeated RI after region setup.
    /// Port of `tty_cmd_scrolldown()`; missing reverse-index support or unsafe geometry redraws instead.
    fn scroll_down(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &DrawingFacts,
        count: u32,
    ) -> TtyEffects {
        let cursor = context.cursor();
        if Self::cannot_scroll(tty, context) || !Self::has_reverse_index(tty) {
            tty.redraw_region(out, context);
            return out.effects();
        }
        Self::prepare_scroll(tty, out, context);
        tty.cursor_pane_output(
            out,
            context,
            Point {
                x: cursor.x,
                y: context.scroll_upper(),
            },
        );
        let term = tty.term();
        if term.has(TtyCode::TTYC_RIN) {
            tty.put_code_i(out, TtyCode::TTYC_RIN, count as i32);
        } else {
            for _ in 0..count {
                tty.put_code(out, TtyCode::TTYC_RI);
            }
        }
        out.effects()
    }

    /// Selects clearing attributes, the full target-height region and no horizontal margins in order.
    /// The target must have nonzero height; actual erasure remains clipped by the clearing helpers.
    fn prepare_screen_clear(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &DrawingFacts,
    ) -> TtyEffects {
        let size = context.size();
        tty.default_attributes(out, context.background(), context.cell_style());
        tty.region_pane_output(out, context, 0, size.height - 1);
        tty.margin_off_output(out);
        out.effects()
    }

    /// Clears rows below the captured cursor, then its row from the cursor onward.
    /// Port of `tty_cmd_clearendofscreen()`; pane clear helpers apply viewport and overlay clipping.
    fn clear_end_of_screen(tty: &mut Tty, out: &mut TtyOutputContext<'_>, context: &DrawingFacts) -> TtyEffects {
        let cursor = context.cursor();
        let size = context.size();
        let (cursor_x, cursor_y) = (cursor.x, cursor.y);
        let (width, height, background) = (size.width, size.height, context.background());
        Self::prepare_screen_clear(tty, out, context);
        let below = height - cursor_y - 1;
        let area = Rect {
            origin: Point {
                x: 0,
                y: cursor_y + 1,
            },
            size: Size {
                width,
                height: below,
            },
        };
        tty.clear_pane_area(out, context, area, background);
        let rest = width.wrapping_sub(cursor_x);
        tty.clear_pane_line(out, context, cursor_y, cursor_x, rest, background);
        out.effects()
    }

    /// Clears rows above the captured cursor, then its row through the cursor inclusive.
    /// Port of `tty_cmd_clearstartofscreen()`; pane clear helpers preserve surrounding terminal content.
    fn clear_start_of_screen(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &DrawingFacts,
    ) -> TtyEffects {
        let cursor = context.cursor();
        let size = context.size();
        let (cursor_x, cursor_y) = (cursor.x, cursor.y);
        let (width, background) = (size.width, context.background());
        Self::prepare_screen_clear(tty, out, context);
        let area = Rect {
            origin: Point::default(),
            size: Size {
                width,
                height: cursor_y,
            },
        };
        tty.clear_pane_area(out, context, area, background);
        tty.clear_pane_line(out, context, cursor_y, 0, cursor_x + 1, background);
        out.effects()
    }

    /// Clears the full target rectangle after establishing erase attributes and region state.
    /// Port of `tty_cmd_clearscreen()`; viewport and overlay clipping are handled by pane-area erasure.
    fn clear_screen(tty: &mut Tty, out: &mut TtyOutputContext<'_>, context: &DrawingFacts) -> TtyEffects {
        let size = context.size();
        Self::prepare_screen_clear(tty, out, context);
        let area = Rect {
            origin: Point::default(),
            size,
        };
        tty.clear_pane_area(out, context, area, context.background());
        out.effects()
    }

    /// Fills the target with default-style `E` cells, or defers a whole-target redraw if clipped/overlaid.
    /// Port of `tty_cmd_alignmenttest()`; emits rows in order after resetting region and margins.
    fn alignment_test(tty: &mut Tty, out: &mut TtyOutputContext<'_>, context: &DrawingFacts) -> TtyEffects {
        let size = context.size();
        if context
            .flags()
            .contains(DrawingFlags::WINDOW_BIGGER)
        {
            out.redraw_target(0, size.height);
            return out.effects();
        }
        tty.attributes_output(out, &GRID_DEFAULT_CELL, context.cell_style());
        tty.region_pane_output(out, context, 0, size.height - 1);
        tty.margin_off_output(out);
        for y in 0..size.height {
            tty.cursor_pane_output(
                out,
                context,
                Point {
                    x: 0,
                    y,
                },
            );
            for _ in 0..size.width {
                tty.put_byte(out, b'E');
            }
        }
        out.effects()
    }

    /// Emits one visible cell at the captured pre-update cursor, preserving terminal wrap state.
    /// Port of `tty_cmd_cell()`; partially overlaid wide cells redraw from the snapshot. The
    /// `CELL_INVALIDATE` flag clears cached output state both before and after emission.
    fn write_cell(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &DrawingFacts,
        cell: &Cell,
    ) -> TtyEffects {
        let cursor = context.cursor();
        let (cursor_x, cursor_y) = (cursor.x, cursor.y);
        if !context.is_visible(cursor_x, cursor_y, 1, 1) {
            return out.effects();
        }
        let Some(px) = context.terminal_x(cursor_x) else {
            return out.effects();
        };
        if tty
            .last_column()
            .is_some_and(|last| px > last)
            && cursor_y == context.scroll_lower()
            && tty.full_width(context)
        {
            tty.region_pane_output(out, context, context.scroll_upper(), context.scroll_lower());
        }
        tty.margin_off_output(out);
        let invalidate = context
            .flags()
            .contains(DrawingFlags::CELL_INVALIDATE);
        if invalidate {
            tty.invalidate_output(out);
        }
        tty.cursor_pane_unless_wrap_output(
            out,
            context,
            Point {
                x: cursor_x,
                y: cursor_y,
            },
        );
        tty.cell_output(out, cell, context.cell_style());
        if invalidate {
            tty.invalidate_output(out);
        }
        out.effects()
    }

    /// Emits a collected one-column byte run with one style, restricted to current visible ranges.
    /// Port of `tty_cmd_cells()`; a run crossing the viewport falls back to row/target redraw,
    /// and range traversal reloads overlay spans rather than retaining them across drawing.
    fn write_cells(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &DrawingFacts,
        cell: &Cell,
        bytes: &[u8],
    ) -> TtyEffects {
        let cursor = context.cursor();
        let (cursor_x, cursor_y) = (cursor.x, cursor.y);
        let count = bytes.len() as u32;
        if !context.is_visible(cursor_x, cursor_y, count, 1) {
            return out.effects();
        }
        let x = context
            .terminal_offset()
            .x
            + cursor_x as i32;
        let visible = context.visible_rect();
        if context
            .flags()
            .contains(DrawingFlags::WINDOW_BIGGER)
            && (x < visible
                .origin
                .x as i32
                || i64::from(x + count as i32)
                    > i64::from(
                        visible
                            .origin
                            .x,
                    ) + i64::from(
                        visible
                            .size
                            .width,
                    ))
        {
            if tty.will_wrap(
                context,
                Point {
                    x: cursor_x,
                    y: cursor_y,
                },
            ) {
                out.redraw_target(cursor_y, 1);
            } else {
                tty.draw_pane(out, context, cursor_y);
            }
            return out.effects();
        }
        tty.margin_off_output(out);
        tty.cursor_pane_unless_wrap_output(
            out,
            context,
            Point {
                x: cursor_x,
                y: cursor_y,
            },
        );
        tty.attributes_output(out, cell, context.cell_style());
        tty.put_text(out, bytes, count);
        out.effects()
    }
    /// Queues raw bytes without blocking suppression and invalidates terminal state they may change.
    /// Port of `tty_cmd_rawstring()`; the caller owns the complete payload for this synchronous call.
    fn raw_string(tty: &mut Tty, out: &mut TtyOutputContext<'_>, bytes: &[u8]) -> TtyEffects {
        tty.insert_flags(TtyFlags::NO_BLOCK);
        tty.add(out, bytes);
        tty.invalidate_output(out);
        out.effects()
    }

    /// Starts terminal synchronization only when requested by the command.
    /// Port of `tty_cmd_syncstart()`; an unrequested start leaves accumulated output effects unchanged.
    fn start_command_sync(tty: &mut Tty, out: &mut TtyOutputContext<'_>, context: &DrawingFacts) -> TtyEffects {
        if context
            .flags()
            .contains(DrawingFlags::SYNC)
        {
            return tty.sync_start(out);
        }
        out.effects()
    }
}
