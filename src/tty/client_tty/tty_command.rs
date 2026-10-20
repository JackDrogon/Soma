use super::{TtyEffects, TtyFlags, TtyOutputContext};
use crate::emulator::drawing_context::DrawingFacts;
use crate::emulator::screen_output::{DrawingFlags, ScreenOutputCommand};
use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
use crate::kernel::colour::Colour;
use crate::kernel::geometry::{Point, Rect, Size};
use crate::tty::term::TermFlags;
use crate::tty::{Tty, TtyCode};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulator::drawing_context::DrawingContext;
    use crate::emulator::screen::{Screen, ScreenMode};
    use crate::emulator::screen_output::{CellStyle, ScreenOutput};
    use crate::kernel::attributes::CellAttributes;
    use crate::kernel::cell::CellFlags;
    use crate::kernel::client_flags::ClientFlags;
    use crate::text::utf8::Utf8Char;
    use crate::tty::term::TermCaps;
    use crate::tty::test_support;
    use crate::tty::{TtyOutputCommand, TtyOutputOptions};
    use crate::ui::screen_dispatch::ScreenDispatch;

    fn send_drawing(
        core: &crate::app::core::CoreState,
        client: crate::kernel::model_key::ClientKey,
        command: ScreenOutputCommand<'_>,
        context: &DrawingContext,
    ) {
        let (_, target_redraw) = core
            .client_borrow()
            .output()
            .send_drawing(client, command, context);
        if let Some((row, count)) = target_redraw {
            ScreenDispatch::new(core.ui_borrow()).redraw(context, row, count);
        }
    }

    mod output_families {
        use super::*;
        use crate::tty::test_support::Fixture;

        fn fixture(capabilities: &[&[u8]]) -> Fixture {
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
            let mut term = Box::new(TermCaps::new(b"test", None));
            for capability in capabilities {
                term.apply(capability, false);
            }
            fixture.with_registered_tty(|tty| tty.install_term(term));
            fixture
        }

        fn send(fixture: &Fixture, command: TtyOutputCommand<'_>) {
            let clients = fixture
                .core()
                .client_borrow();
            clients
                .output()
                .send(fixture.client_key(), command);
        }

        fn bytes(fixture: &Fixture) -> Vec<u8> {
            test_support::tty_bytes(fixture.core(), fixture.client_key())
        }

        /// Given output at the redraw budget, when checked, then blocking discards once and rejects later bytes.
        #[test]
        fn reaching_the_output_budget_blocks_and_discards_pending_bytes() {
            // Given
            let runtime = crate::runtime::build_current_thread().expect("TTY block runtime");
            let _entered = runtime.enter();
            let fixture = fixture(&[]);
            let clients = fixture
                .core()
                .client_borrow();
            fixture.with_registered_tty(|tty| {
                tty.set_size(
                    Size {
                        width: 1,
                        height: 1,
                    },
                    Size::default(),
                );
            });
            send(&fixture, TtyOutputCommand::Bytes(b"12345678"));
            // When / Then
            assert_eq!(
                clients
                    .output()
                    .send(fixture.client_key(), TtyOutputCommand::Block),
                0
            );
            fixture.with_registered_tty(|tty| {
                assert!(
                    !tty.flags()
                        .contains(TtyFlags::BLOCK)
                );
            });
            send(&fixture, TtyOutputCommand::Bytes(b"9"));
            assert_eq!(
                clients
                    .output()
                    .send(fixture.client_key(), TtyOutputCommand::Block),
                1
            );
            fixture.with_registered_tty(|tty| {
                assert!(
                    tty.flags()
                        .contains(TtyFlags::BLOCK)
                );
                assert_eq!(tty.output_len(), 0, "blocking retained pending output");
            });
            send(&fixture, TtyOutputCommand::Bytes(b"later"));
            assert_eq!(bytes(&fixture), b"", "blocked output was sent");
            clients.with_clients(|clients| {
                assert_eq!(
                    clients
                        .client(fixture.client_key())
                        .unwrap()
                        .discarded(),
                    9
                );
            });
            send(&fixture, TtyOutputCommand::BlockExpired);
            clients.with_clients(|clients| {
                assert_eq!(
                    clients
                        .client(fixture.client_key())
                        .unwrap()
                        .discarded(),
                    14
                );
            });
        }

        /// Given NO_BLOCK with queued output, when drained and checked, then normal blocking becomes eligible again.
        #[test]
        fn no_block_lasts_only_until_output_drains() {
            // Given
            let fixture = fixture(&[]);
            let clients = fixture
                .core()
                .client_borrow();
            fixture.with_registered_tty(|tty| {
                tty.set_size(
                    Size {
                        width: 1,
                        height: 1,
                    },
                    Size::default(),
                );
                tty.insert_flags(TtyFlags::NO_BLOCK);
            });
            send(&fixture, TtyOutputCommand::Bytes(b"123456789"));
            // When / Then
            assert_eq!(
                clients
                    .output()
                    .send(fixture.client_key(), TtyOutputCommand::Block),
                0
            );
            assert_eq!(bytes(&fixture), b"123456789", "NO_BLOCK discarded output");
            assert_eq!(
                clients
                    .output()
                    .send(fixture.client_key(), TtyOutputCommand::Block),
                0
            );
            fixture.with_registered_tty(|tty| {
                assert!(
                    !tty.flags()
                        .contains(TtyFlags::NO_BLOCK)
                );
            });
        }

        /// Given repeated attributes and a padding cell, only the first attributes and real cells are emitted.
        #[test]
        fn repeated_cells_reuse_attributes_and_padding_emits_nothing() {
            let fixture = fixture(&[b"bold=B", b"sgr0=R"]);
            let cell = Cell {
                character: Utf8Char::from_byte(b'x'),
                attributes: CellAttributes::BRIGHT,
                ..GRID_DEFAULT_CELL
            };
            let padding = Cell {
                flags: CellFlags::PADDING,
                ..cell
            };

            for cell in [&cell, &padding, &cell] {
                send(&fixture, TtyOutputCommand::Cell(cell, CellStyle::default()));
            }

            assert_eq!(bytes(&fixture), b"RBxx");
        }

        /// Given a full-width pane, line and area erasure retain the cheapest terminal capabilities.
        #[test]
        fn pane_line_and_area_erasure_keep_their_transcript() {
            let fixture = fixture(&[b"cup=C%p1%d,%p2%d;", b"el=end", b"el1=start", b"ed=area"]);
            fixture.with_registered_tty(|tty| {
                tty.set_size(
                    Size {
                        width: 80,
                        height: 3,
                    },
                    Size::default(),
                );
            });
            let mut screen = Screen::default();
            screen.init(
                fixture
                    .core()
                    .ui_borrow()
                    .screen_resources(),
                80,
                3,
                0,
            );
            let mut context = DrawingContext::default();
            context.capture_drawing_state(&screen);
            *context.defaults_mut() = GRID_DEFAULT_CELL;
            context.clear_with(Colour::Default);
            context
                .visible_rect_mut()
                .size = Size {
                width: 80,
                height: 3,
            };
            send(&fixture, TtyOutputCommand::Cursor(2, 1));

            send(&fixture, TtyOutputCommand::Command(ScreenOutputCommand::ClearCharacters(3), &context));
            send(&fixture, TtyOutputCommand::Command(ScreenOutputCommand::ClearScreen, &context));

            assert_eq!(bytes(&fixture), b"C1,2;C0,2;start\rarea");
        }

        /// Given mouse-mode changes, repeated requests emit no duplicate mode transitions.
        #[test]
        fn mouse_mode_transitions_are_cached() {
            let fixture = fixture(&[b"kmous=mouse"]);
            let mode = ScreenMode::CURSOR | ScreenMode::MOUSE_BUTTON;

            send(&fixture, TtyOutputCommand::Mode(mode, None));
            send(&fixture, TtyOutputCommand::Mode(mode, None));
            send(&fixture, TtyOutputCommand::Mode(ScreenMode::CURSOR, None));

            assert_eq!(
                bytes(&fixture),
                b"\x1b[?1006l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006h\x1b[?1000h\x1b[?1002h\x1b[?1006l\x1b[?1000l\x1b[?1002l\x1b[?1003l"
            );
        }
    }

    mod command_output {
        use super::*;
        use crate::tty::term::TermCaps;
        use crate::tty::test_support::Fixture;

        /// A live terminal with deterministic capability strings and a three-row drawing target.
        fn fixture() -> (Fixture, DrawingContext) {
            let fixture = Fixture::new();
            let extended_keys = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
            let globals = fixture
                .core()
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(extended_keys, None);
            let mut term = Box::new(TermCaps::new(b"test", None));
            for capability in [b"el=end".as_slice(), b"el1=start", b"Sync=S%p1%d;", b"Ms=%p1%s::%p2%s;"] {
                term.apply(capability, false);
            }
            fixture.with_registered_tty(|tty| {
                tty.install_term(term);
                tty.set_cursor_x(Some(0));
                tty.cursor_mut()
                    .set_row(Some(0));
            });
            let mut screen = Screen::default();
            screen.init(
                fixture
                    .core()
                    .ui_borrow()
                    .screen_resources(),
                80,
                3,
                0,
            );
            let mut context = DrawingContext::default();
            context.capture_drawing_state(&screen);
            *context.defaults_mut() = GRID_DEFAULT_CELL;
            context.clear_with(Colour::Default);
            context
                .visible_rect_mut()
                .size = Size {
                width: 80,
                height: 3,
            };
            (fixture, context)
        }

        fn execute(fixture: &Fixture, context: &DrawingContext, command: ScreenOutputCommand<'_>) {
            send_drawing(fixture.core(), fixture.client_key(), command, context);
        }

        fn bytes(fixture: &Fixture) -> Vec<u8> {
            test_support::tty_bytes(fixture.core(), fixture.client_key())
        }

        /// Given synchronized output, when start and end repeat, then only one pair reaches the terminal.
        #[test]
        fn synchronized_updates_emit_one_start_and_end() {
            // Given
            let (fixture, _) = fixture();
            let clients = fixture
                .core()
                .client_borrow();
            // When
            for command in [
                TtyOutputCommand::SyncStart,
                TtyOutputCommand::SyncStart,
                TtyOutputCommand::SyncEnd,
                TtyOutputCommand::SyncEnd,
            ] {
                clients
                    .output()
                    .send(fixture.client_key(), command);
            }
            // Then
            assert_eq!(bytes(&fixture), b"S1;S2;", "repeated synchronized updates changed output");
            fixture.with_registered_tty(|tty| {
                assert!(
                    !tty.flags()
                        .contains(TtyFlags::SYNCING)
                )
            });
        }

        /// Given a clipboard capability, when unopened and started terminals receive data, then only started output is encoded.
        #[test]
        fn selection_requires_start_and_preserves_base64_bytes() {
            // Given
            let (fixture, context) = fixture();
            let command = ScreenOutputCommand::SetSelection {
                clip: b"c\0",
                data: b"x\xff",
            };
            // When
            execute(&fixture, &context, command);
            assert!(bytes(&fixture).is_empty(), "unstarted terminal sent selection");
            fixture.with_registered_tty(|tty| tty.insert_flags(TtyFlags::STARTED));
            execute(&fixture, &context, command);
            // Then
            assert_eq!(bytes(&fixture), b"c:eP8=;", "clipboard encoding changed");
            assert!(
                fixture.with_registered_tty(|tty| tty
                    .flags()
                    .contains(TtyFlags::NO_BLOCK)),
                "selection lost no-block flag"
            );
        }

        /// Given synchronized output, when starts repeat or output is blocked, then each transition is emitted once.
        #[test]
        fn sync_transitions_ignore_duplicates_and_blocked_output() {
            // Given
            let (fixture, _) = fixture();
            let clients = fixture
                .core()
                .client_borrow();
            // When
            clients
                .output()
                .send(fixture.client_key(), TtyOutputCommand::SyncStart);
            clients
                .output()
                .send(fixture.client_key(), TtyOutputCommand::SyncStart);
            fixture.with_registered_tty(|tty| tty.insert_flags(TtyFlags::BLOCK));
            clients
                .output()
                .send(fixture.client_key(), TtyOutputCommand::SyncEnd);
            assert!(
                fixture.with_registered_tty(|tty| tty
                    .flags()
                    .contains(TtyFlags::SYNCING)),
                "blocked end closed sync"
            );
            fixture.with_registered_tty(|tty| tty.remove_flags(TtyFlags::BLOCK));
            clients
                .output()
                .send(fixture.client_key(), TtyOutputCommand::SyncEnd);
            clients
                .output()
                .send(fixture.client_key(), TtyOutputCommand::SyncEnd);
            // Then
            assert_eq!(bytes(&fixture), b"S1;S2;", "sync sequence changed");
            assert!(
                fixture.with_registered_tty(|tty| !tty
                    .flags()
                    .contains(TtyFlags::SYNCING)),
                "sync stayed open"
            );
        }

        /// Given a target requiring full redraw, alignment produces one full-range fallback and no bytes.
        #[test]
        fn full_redraw_is_requested_once_without_terminal_output() {
            // Given
            use crate::emulator::drawing_context::{DrawingTarget, RedrawRoute};
            use crate::emulator::test_support::input::PaneFixture;
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let clients = core.client_borrow();
            let client = clients.with_clients(|clients| clients.client_keys()[0]);
            let mut context = DrawingContext::default();
            core.mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    context.capture_drawing_state(
                        screens
                            .get(fixture.pane())
                            .unwrap()
                            .base(),
                    )
                });
            context
                .flags_mut()
                .insert(DrawingFlags::WINDOW_BIGGER);
            context.set_redraw_route(Some(RedrawRoute::SyncPane));
            context.set_target(DrawingTarget::Pane {
                pane: fixture.pane(),
            });
            let effects = clients.with_clients_mut(|registry| {
                let client = registry
                    .client_mut(client)
                    .unwrap();
                let mut written = 0;
                let mut discarded = 0;
                let colours = [Colour::Default; crate::kernel::colour::ThemeColour::COUNT];
                let mut output = TtyOutputContext::new(
                    clients.tty(),
                    b"redraw",
                    ClientFlags::empty(),
                    crate::kernel::theme::ClientTheme::THEME_UNKNOWN,
                    &colours,
                    (&mut written, &mut discarded),
                    TtyOutputOptions::resolve(false),
                );
                client
                    .tty_mut()
                    .execute_output(
                        &mut output,
                        TtyOutputCommand::Command(ScreenOutputCommand::AlignmentTest, &context),
                    );
                output.effects()
            });
            assert_eq!(effects.target_redraw, Some((0, 5)), "redraw request count or range changed");
            // When
            send_drawing(core, client, ScreenOutputCommand::AlignmentTest, &context);
            // Then
            core.mux_borrow()
                .with_registry_and_screens_mut(|_, screens| {
                    let pane = screens
                        .get_mut(fixture.pane())
                        .unwrap();
                    assert_eq!(pane.sync_dirty_rows_mut(), &[true; 5], "redraw fallback lost target rows");
                });
            assert!(
                fixture
                    .tty_bytes(0)
                    .is_empty(),
                "redraw fallback sent bytes"
            );
        }

        /// Given a blank full-width line, when drawn, then erase bytes are used and cursor suppression is restored.
        #[test]
        fn blank_line_uses_erase_and_restores_cursor_flag() {
            // Given
            let (fixture, _) = fixture();
            let clients = fixture
                .core()
                .client_borrow();
            fixture.with_registered_tty(|tty| {
                let mut size = tty.size();
                size.width = 12;
                tty.set_size(size, tty.cell_pixels());
            });
            let mut screen = Screen::default();
            screen.init(
                fixture
                    .core()
                    .ui_borrow()
                    .screen_resources(),
                12,
                1,
                0,
            );
            // When
            clients
                .output()
                .send(
                    fixture.client_key(),
                    TtyOutputCommand::DrawLine {
                        screen: &screen,
                        source: Point::default(),
                        count: 12,
                        destination: Point::default(),
                        style: None,
                    },
                );
            // Then
            assert_eq!(bytes(&fixture), b"end", "blank line output changed");
            assert!(
                fixture.with_registered_tty(|tty| !tty
                    .flags()
                    .contains(TtyFlags::NO_CURSOR)),
                "drawing leaked cursor suppression"
            );
        }
    }

    #[test]
    fn commands_capture_only_the_rows_their_handlers_can_read() {
        let _core = test_support::drawing_core();
        let mut screen = Screen::default();
        screen.init(
            _core
                .ui_borrow()
                .screen_resources(),
            12,
            6,
            0,
        );
        screen.set_cursor(Point {
            x: 3,
            y: 4,
        });
        screen.set_scroll_region(1, 5);
        let mut context = DrawingContext::default();
        context.capture_drawing_state(&screen);
        let cell = GRID_DEFAULT_CELL;
        let mut wide = cell;
        wide.character
            .set_width(2);

        for command in [
            ScreenOutputCommand::RedrawLine(2),
            ScreenOutputCommand::InsertCharacters(2),
            ScreenOutputCommand::DeleteCharacters(2),
            ScreenOutputCommand::Cells {
                cell: &cell,
                bytes: b"ab",
            },
            ScreenOutputCommand::Cell(&wide),
        ] {
            assert_eq!(
                command.capture_rows(
                    context
                        .cursor()
                        .y,
                    (context.scroll_upper(), context.scroll_lower())
                ),
                Some((4, 4)),
                "{command:?}"
            );
        }
        for command in [
            ScreenOutputCommand::InsertLines(2),
            ScreenOutputCommand::DeleteLines(2),
            ScreenOutputCommand::ReverseIndex,
            ScreenOutputCommand::ScrollUp(2),
            ScreenOutputCommand::ScrollDown(2),
        ] {
            assert_eq!(
                command.capture_rows(
                    context
                        .cursor()
                        .y,
                    (context.scroll_upper(), context.scroll_lower())
                ),
                Some((1, 5)),
                "{command:?}"
            );
        }
        for command in [
            ScreenOutputCommand::Cell(&cell),
            ScreenOutputCommand::ClearCharacters(2),
            ScreenOutputCommand::ClearEndOfScreen,
            ScreenOutputCommand::ClearStartOfScreen,
            ScreenOutputCommand::ClearScreen,
            ScreenOutputCommand::AlignmentTest,
            ScreenOutputCommand::SetSelection {
                clip: b"c\0",
                data: b"data",
            },
            ScreenOutputCommand::RawString(b"raw"),
            ScreenOutputCommand::SyncStart,
        ] {
            assert_eq!(
                command.capture_rows(
                    context
                        .cursor()
                        .y,
                    (context.scroll_upper(), context.scroll_lower())
                ),
                None,
                "{command:?}"
            );
        }
    }
}
