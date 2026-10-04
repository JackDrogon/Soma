use super::clip::for_each_range;
use super::*;
use crate::geometry::{Point, Rect, Size};

/// A drawing operation sent synchronously to every client showing its target.
/// Payloads borrow caller-owned values, never the screen being re-entered by dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TtyCommand<'a> {
    RedrawLine(u32),
    InsertCharacters(u32),
    DeleteCharacters(u32),
    ClearCharacters(u32),
    InsertLines(u32),
    DeleteLines(u32),
    ReverseIndex,
    ScrollUp(u32),
    ScrollDown(u32),
    ClearEndOfScreen,
    ClearStartOfScreen,
    ClearScreen,
    AlignmentTest,
    Cell(&'a Cell),
    Cells {
        cell: &'a Cell,
        bytes: &'a [u8],
    },
    SetSelection {
        clip: &'a [u8],
        data: &'a [u8],
    },
    RawString(&'a [u8]),
    SyncStart,
}

/// Redraws the command's count of cells at its cursor, where they show.
impl TtyCommand<'_> {
    fn redraw_line(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
        count: u32,
    ) -> TtyEffects {
        let cursor = context.cursor();
        let (cursor_x, cursor_y) = (cursor.x, cursor.y);
        let Some((columns, row)) = context.clamp_line(cursor_x, cursor_y, count) else {
            return out.effects();
        };
        tty.check_overlay_range(out, columns.start, row, columns.length);
        for_each_range(tty, out, |tty, out, range| {
            let column = cursor_x + columns.skip + range.px - columns.start;
            tty.draw_line(
                out,
                context.drawing_screen(),
                Point {
                    x: column,
                    y: cursor_y,
                },
                range.nx,
                Point {
                    x: range.px,
                    y: row,
                },
                Some(context.cell_style()),
            );
        });
        out.effects()
    }
}

fn client_ready(
    context: &TtyCommandContext,
    client: &Client,
    registry: &crate::mux::model::ModelRegistry,
) -> bool {
    if client
        .session_key()
        .is_none_or(|session| {
            registry
                .session(session)
                .is_none()
        })
        || client
            .tty()
            .term
            .is_none()
    {
        return false;
    }
    if client
        .flags()
        .intersects(crate::app::server_client::ClientFlags::SUSPENDED)
    {
        return false;
    }
    if context
        .flags
        .contains(TtyContextFlags::INVISIBLE_PANES)
    {
        return true;
    }
    !client
        .flags()
        .intersects(crate::app::server_client::ClientFlags::REDRAW_WINDOW)
        && !client
            .tty()
            .flags
            .contains(TtyFlags::FREEZE)
}

impl TtyCommand<'_> {
    pub(super) fn capture_rows(self, context: &TtyCommandContext) -> Option<(u32, u32)> {
        let cursor = context.cursor();
        match self {
            Self::Cell(cell)
                if cell
                    .character
                    .width()
                    > 1 =>
            {
                Some((cursor.y, cursor.y))
            }
            Self::RedrawLine(_)
            | Self::InsertCharacters(_)
            | Self::DeleteCharacters(_)
            | Self::Cells {
                ..
            } => Some((cursor.y, cursor.y)),
            Self::InsertLines(_)
            | Self::DeleteLines(_)
            | Self::ReverseIndex
            | Self::ScrollUp(_)
            | Self::ScrollDown(_) => Some((context.scroll_upper, context.scroll_lower)),
            _ => None,
        }
    }
}

impl TtyCommand<'_> {
    pub(super) fn execute(
        self,
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
    ) -> TtyEffects {
        match self {
            TtyCommand::RedrawLine(count) => Self::redraw_line(tty, out, context, count),
            TtyCommand::InsertCharacters(count) => {
                Self::edit_characters(tty, out, context, count, TtyCode::TTYC_ICH, TtyCode::TTYC_ICH1)
            }
            TtyCommand::DeleteCharacters(count) => {
                Self::edit_characters(tty, out, context, count, TtyCode::TTYC_DCH, TtyCode::TTYC_DCH1)
            }
            TtyCommand::ClearCharacters(count) => {
                let cursor = context.cursor();
                tty.default_attributes(out, context.background(), context.cell_style());
                tty.clear_pane_line(out, context, cursor.y, cursor.x, count, context.background());
                out.effects()
            }
            TtyCommand::InsertLines(count) => {
                Self::edit_lines(tty, out, context, count, TtyCode::TTYC_IL, TtyCode::TTYC_IL1)
            }
            TtyCommand::DeleteLines(count) => {
                Self::edit_lines(tty, out, context, count, TtyCode::TTYC_DL, TtyCode::TTYC_DL1)
            }
            TtyCommand::ReverseIndex => Self::reverse_index(tty, out, context),
            TtyCommand::ScrollUp(count) => Self::scroll_up(tty, out, context, count),
            TtyCommand::ScrollDown(count) => Self::scroll_down(tty, out, context, count),
            TtyCommand::ClearEndOfScreen => Self::clear_end_of_screen(tty, out, context),
            TtyCommand::ClearStartOfScreen => Self::clear_start_of_screen(tty, out, context),
            TtyCommand::ClearScreen => Self::clear_screen(tty, out, context),
            TtyCommand::AlignmentTest => Self::alignment_test(tty, out, context),
            TtyCommand::Cell(cell) => Self::write_cell(tty, out, context, cell),
            TtyCommand::Cells {
                cell,
                bytes,
            } => Self::write_cells(tty, out, context, cell, bytes),
            TtyCommand::SetSelection {
                clip,
                data,
            } => tty.set_selection(out, clip, data),
            TtyCommand::RawString(bytes) => Self::raw_string(tty, out, bytes),
            TtyCommand::SyncStart => Self::start_command_sync(tty, out, context),
        }
    }
}

pub(crate) struct PreparedTtyDispatch<'context, 'command> {
    command: TtyCommand<'command>,
    context: &'context mut TtyCommandContext,
}

impl<'context, 'command> PreparedTtyDispatch<'context, 'command> {
    pub(super) fn new(command: TtyCommand<'command>, context: &'context mut TtyCommandContext) -> Self {
        Self {
            command,
            context,
        }
    }

    /// Sends the prepared command after its source-screen borrow has ended.
    pub(crate) fn send(self, core: &crate::app::core::CoreState) {
        let Self {
            command,
            context,
        } = self;
        let Some(set_client) = context.set_client else {
            return;
        };
        let clients = core.with_registry(|registry| registry.client_keys());
        for client in clients {
            let ready = core.with_registry(|registry| {
                registry
                    .client(client)
                    .is_some_and(|client| client_ready(context, client, registry))
            });
            if ready {
                match set_client(core, context, client) {
                    TtyClientSelection::Stop => break,
                    TtyClientSelection::Skip => {}
                    TtyClientSelection::Send => {
                        crate::app::server_client::dispatch_client_tty_output(
                            core,
                            client,
                            TtyOutputCommand::Command(command, context),
                        );
                    }
                }
            }
        }
    }
}

impl TtyCommand<'_> {
    fn edit_characters(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
        count: u32,
        code: TtyCode,
        code1: TtyCode,
    ) -> TtyEffects {
        let cursor = context.cursor();
        let overlay_checks_content = out.overlay_checks_content();
        let (has_code, has_code1) = {
            let term = tty.term();
            (term.has(code), term.has(code1))
        };
        if context
            .flags
            .contains(TtyContextFlags::WINDOW_BIGGER)
            || !tty.full_width(context)
            || tty.fake_bce(&context.defaults, context.background())
            || !has_code && !has_code1
            || overlay_checks_content
        {
            tty.draw_pane(out, context, cursor.y);
            return out.effects();
        }
        tty.default_attributes(out, context.background(), context.cell_style());
        tty.cursor_pane_output(out, context, context.cursor());
        tty.emulate_repeat(out, code, code1, count);
        out.effects()
    }

    fn edit_lines(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
        count: u32,
        code: TtyCode,
        code1: TtyCode,
    ) -> TtyEffects {
        let size = context.size();
        let overlay_checks_content = out.overlay_checks_content();
        let (has_region, has_code1) = {
            let term = tty.term();
            (term.has(TtyCode::TTYC_CSR), term.has(code1))
        };
        if context
            .flags
            .contains(TtyContextFlags::WINDOW_BIGGER)
            || !tty.full_width(context)
            || tty.fake_bce(&context.defaults, context.background())
            || !has_region
            || !has_code1
            || size.width == 1
            || size.height == 1
            || overlay_checks_content
        {
            tty.redraw_region(out, context);
            return out.effects();
        }
        tty.default_attributes(out, context.background(), context.cell_style());
        tty.region_pane_output(out, context, context.scroll_upper, context.scroll_lower);
        tty.margin_off_output(out);
        tty.cursor_pane_output(out, context, context.cursor());
        tty.emulate_repeat(out, code, code1, count);
        tty.cursor_x = None;
        tty.cursor
            .set_row(None);
        out.effects()
    }
}

impl TtyCommand<'_> {
    fn cannot_scroll(tty: &Tty, out: &TtyOutputContext<'_>, context: &TtyCommandContext) -> bool {
        let size = context.size();
        let overlay_checks_content = out.overlay_checks_content();
        let term = tty.term();
        let has_margins = term
            .flags()
            .contains(TermFlags::DECSLRM);
        let has_region = term.has(TtyCode::TTYC_CSR);
        context
            .flags
            .contains(TtyContextFlags::WINDOW_BIGGER)
            || !tty.full_width(context) && !has_margins
            || tty.fake_bce(&context.defaults, Colour::Default)
            || !has_region
            || size.width == 1
            || size.height == 1
            || overlay_checks_content
    }

    fn has_reverse_index(tty: &Tty) -> bool {
        let term = tty.term();
        term.has(TtyCode::TTYC_RI) || term.has(TtyCode::TTYC_RIN)
    }
}

impl TtyCommand<'_> {
    fn prepare_scroll(tty: &mut Tty, out: &mut TtyOutputContext<'_>, context: &TtyCommandContext) -> TtyEffects {
        tty.default_attributes(out, context.background(), context.cell_style());
        tty.region_pane_output(out, context, context.scroll_upper, context.scroll_lower);
        tty.margin_pane_output(out, context);
        out.effects()
    }

    fn reverse_index(tty: &mut Tty, out: &mut TtyOutputContext<'_>, context: &TtyCommandContext) -> TtyEffects {
        let cursor = context.cursor();
        if cursor.y != context.scroll_upper {
            return out.effects();
        }
        if Self::cannot_scroll(tty, out, context) || !Self::has_reverse_index(tty) {
            tty.redraw_region(out, context);
            return out.effects();
        }
        Self::prepare_scroll(tty, out, context);
        tty.cursor_pane_output(
            out,
            context,
            Point {
                x: cursor.x,
                y: context.scroll_upper,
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

    fn scroll_up(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
        count: u32,
    ) -> TtyEffects {
        if Self::cannot_scroll(tty, out, context) {
            tty.redraw_region(out, context);
            return out.effects();
        }
        Self::prepare_scroll(tty, out, context);
        let term = tty.term();
        let region = tty
            .cursor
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
                .cursor
                .row()
                .unwrap_or(0);
            tty.cursor_output(out, 0, y);
            tty.put_code_i(out, TtyCode::TTYC_INDN, count as i32);
        }
        out.effects()
    }

    fn scroll_down(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
        count: u32,
    ) -> TtyEffects {
        let cursor = context.cursor();
        if Self::cannot_scroll(tty, out, context) || !Self::has_reverse_index(tty) {
            tty.redraw_region(out, context);
            return out.effects();
        }
        Self::prepare_scroll(tty, out, context);
        tty.cursor_pane_output(
            out,
            context,
            Point {
                x: cursor.x,
                y: context.scroll_upper,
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

    fn prepare_screen_clear(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
    ) -> TtyEffects {
        let size = context.size();
        tty.default_attributes(out, context.background(), context.cell_style());
        tty.region_pane_output(out, context, 0, size.height - 1);
        tty.margin_off_output(out);
        out.effects()
    }

    fn clear_end_of_screen(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
    ) -> TtyEffects {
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

    fn clear_start_of_screen(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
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

    fn clear_screen(tty: &mut Tty, out: &mut TtyOutputContext<'_>, context: &TtyCommandContext) -> TtyEffects {
        let size = context.size();
        Self::prepare_screen_clear(tty, out, context);
        let area = Rect {
            origin: Point::default(),
            size,
        };
        tty.clear_pane_area(out, context, area, context.background());
        out.effects()
    }

    fn alignment_test(tty: &mut Tty, out: &mut TtyOutputContext<'_>, context: &TtyCommandContext) -> TtyEffects {
        let size = context.size();
        if context
            .flags
            .contains(TtyContextFlags::WINDOW_BIGGER)
            || out.overlay_checks_content()
        {
            out.redraw_target();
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

    fn write_cell(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
        cell: &Cell,
    ) -> TtyEffects {
        let cursor = context.cursor();
        let (cursor_x, cursor_y) = (cursor.x, cursor.y);
        if !context.is_visible(cursor_x, cursor_y, 1, 1) {
            return out.effects();
        }
        let (Some(px), Some(py)) = (context.terminal_x(cursor_x), context.terminal_y(cursor_y)) else {
            return out.effects();
        };
        let width = u32::from(
            cell.character
                .width(),
        );
        if width == 1 && !tty.check_overlay(out, px, py) {
            return out.effects();
        }
        if width > 1 {
            tty.check_overlay_range(out, px, py, width);
            let mut visible = 0;
            for_each_range(tty, out, |_, _, range| visible += range.nx);
            if visible < width {
                let (screen_cursor_x, screen_cursor_y) = context
                    .drawing_screen()
                    .cursor();
                tty.draw_line(
                    out,
                    context.drawing_screen(),
                    Point {
                        x: screen_cursor_x,
                        y: screen_cursor_y,
                    },
                    width,
                    Point {
                        x: px,
                        y: py,
                    },
                    Some(context.cell_style()),
                );
                return out.effects();
            }
        }
        if tty
            .last_column()
            .is_some_and(|last| px > last)
            && cursor_y == context.scroll_lower
            && tty.full_width(context)
        {
            tty.region_pane_output(out, context, context.scroll_upper, context.scroll_lower);
        }
        tty.margin_off_output(out);
        let invalidate = context
            .flags
            .contains(TtyContextFlags::CELL_INVALIDATE);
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

    fn write_cells(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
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
            .flags
            .contains(TtyContextFlags::WINDOW_BIGGER)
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
                out.redraw_target();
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
        let (Some(px), Some(py)) = (context.terminal_x(cursor_x), context.terminal_y(cursor_y)) else {
            return out.effects();
        };
        tty.check_overlay_range(out, px, py, count);
        for_each_range(tty, out, |tty, out, range| {
            let column = cursor_x + range.px - px;
            tty.cursor_pane_unless_wrap_output(
                out,
                context,
                Point {
                    x: column,
                    y: cursor_y,
                },
            );
            let visible = &bytes[(range.px - px) as usize..][..range.nx as usize];
            tty.put_text(out, visible, range.nx);
        });
        out.effects()
    }
}

impl TtyCommand<'_> {
    fn raw_string(tty: &mut Tty, out: &mut TtyOutputContext<'_>, bytes: &[u8]) -> TtyEffects {
        tty.flags |= TtyFlags::NO_BLOCK;
        tty.add(out, bytes);
        tty.invalidate_output(out);
        out.effects()
    }

    fn start_command_sync(
        tty: &mut Tty,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
    ) -> TtyEffects {
        let flags = context.flags;
        let has_overlay = out.has_overlay();
        let wanted = if flags.contains(TtyContextFlags::OVERLAY_SYNC) {
            flags.contains(TtyContextFlags::SYNC)
        } else {
            flags.contains(TtyContextFlags::SYNC) || has_overlay
        };
        if wanted {
            return tty.sync_start(out);
        }
        out.effects()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::server_client::dispatch_client_tty_output;
    use std::ptr;

    mod client_selection {
        use super::*;

        /// Given two ready clients, when a callback stops, skips or sends, then only selected clients receive bytes.
        #[test]
        fn callback_outcomes_control_dispatch_without_reordering_clients() {
            // Given
            let callbacks: [(TtySetClientCallback, [&[u8]; 2]); 3] = [
                (Some(|_, _, _| TtyClientSelection::Stop), [b"", b""]),
                (
                    Some(|core, _, client| {
                        if core.with_registry(|registry| registry.client_keys()[0] == client) {
                            TtyClientSelection::Skip
                        } else {
                            TtyClientSelection::Send
                        }
                    }),
                    [b"", b"selected"],
                ),
                (Some(|_, _, _| TtyClientSelection::Send), [b"selected", b"selected"]),
            ];
            for (callback, expected) in callbacks {
                let fixture = crate::terminal::input::test_support::PaneFixture::new(2);
                let mut context = TtyCommandContext::default();
                context.set_client = callback;
                // When
                PreparedTtyDispatch::new(TtyCommand::RawString(b"selected"), &mut context).send(fixture.core());
                // Then
                assert_eq!(fixture.tty_bytes(0), expected[0]);
                assert_eq!(fixture.tty_bytes(1), expected[1]);
            }
        }
    }

    mod output_families {
        use super::*;
        use crate::terminal::tty::tests::Fixture;

        fn fixture(capabilities: &[&[u8]]) -> Fixture {
            let fixture = Fixture::new();
            let extended_keys = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
            let options = fixture
                .core()
                .global_options();
            options
                .borrow_mut()
                .set_default(fixture.core(), extended_keys);
            let mut term = Box::new(TermCaps::new(None, b"test", None));
            for capability in capabilities {
                term.apply(capability, false);
            }
            fixture.with_registered_tty(|tty| tty.install_term(term));
            fixture
        }

        fn send(fixture: &Fixture, command: TtyOutputCommand<'_>) {
            dispatch_client_tty_output(fixture.core(), fixture.client_key(), command);
        }

        fn bytes(fixture: &Fixture) -> Vec<u8> {
            crate::terminal::tty::test_support::tty_bytes(fixture.core(), fixture.client_key())
        }

        /// Given output at the redraw budget, when checked, then blocking discards once and rejects later bytes.
        #[test]
        fn reaching_the_output_budget_blocks_and_discards_pending_bytes() {
            // Given
            let runtime = crate::runtime::build_current_thread().expect("TTY block runtime");
            let _entered = runtime.enter();
            let fixture = fixture(&[]);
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
                dispatch_client_tty_output(fixture.core(), fixture.client_key(), TtyOutputCommand::Block),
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
                dispatch_client_tty_output(fixture.core(), fixture.client_key(), TtyOutputCommand::Block),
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
            fixture
                .core()
                .with_registry(|registry| {
                    assert_eq!(
                        registry
                            .client(fixture.client_key())
                            .unwrap()
                            .discarded(),
                        9
                    );
                });
            send(&fixture, TtyOutputCommand::BlockExpired);
            fixture
                .core()
                .with_registry(|registry| {
                    assert_eq!(
                        registry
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
                dispatch_client_tty_output(fixture.core(), fixture.client_key(), TtyOutputCommand::Block),
                0
            );
            assert_eq!(bytes(&fixture), b"123456789", "NO_BLOCK discarded output");
            assert_eq!(
                dispatch_client_tty_output(fixture.core(), fixture.client_key(), TtyOutputCommand::Block),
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
                send(&fixture, TtyOutputCommand::Cell(cell, TtyCellStyle::default()));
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
            screen.init(fixture.core(), 80, 3, 0);
            let mut context = TtyCommandContext::default();
            context.capture_drawing_state(&screen);
            context.defaults = GRID_DEFAULT_CELL;
            context.clear_with(Colour::Default);
            context.visible_width = 80;
            context.visible_height = 3;
            send(&fixture, TtyOutputCommand::Cursor(2, 1));

            send(&fixture, TtyOutputCommand::Command(TtyCommand::ClearCharacters(3), &context));
            send(&fixture, TtyOutputCommand::Command(TtyCommand::ClearScreen, &context));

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
        use crate::terminal::tty::tests::Fixture;
        use crate::terminal::tty_term::TermCaps;
        use std::sync::atomic::{AtomicUsize, Ordering};

        static REDRAWS: AtomicUsize = AtomicUsize::new(0);

        /// A live terminal with deterministic capability strings and a three-row drawing target.
        fn fixture() -> (Fixture, TtyCommandContext) {
            let fixture = Fixture::new();
            let extended_keys = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
            fixture
                .core()
                .global_options()
                .borrow_mut()
                .set_default(fixture.core(), extended_keys);
            let mut term = Box::new(TermCaps::new(None, b"test", None));
            for capability in [b"el=end".as_slice(), b"el1=start", b"Sync=S%p1%d;", b"Ms=%p1%s::%p2%s;"] {
                term.apply(capability, false);
            }
            fixture.with_registered_tty(|tty| {
                tty.term = Some(term);
                tty.cursor_x = Some(0);
                tty.cursor
                    .set_row(Some(0));
            });
            let mut screen = Screen::default();
            screen.init(fixture.core(), 80, 3, 0);
            let mut context = TtyCommandContext::default();
            context.capture_drawing_state(&screen);
            context.defaults = GRID_DEFAULT_CELL;
            context.clear_with(Colour::Default);
            context.visible_width = 80;
            context.visible_height = 3;
            (fixture, context)
        }

        fn execute(fixture: &Fixture, context: &TtyCommandContext, command: TtyCommand<'_>) {
            dispatch_client_tty_output(
                fixture.core(),
                fixture.client_key(),
                TtyOutputCommand::Command(command, context),
            );
        }

        fn bytes(fixture: &Fixture) -> Vec<u8> {
            crate::terminal::tty::test_support::tty_bytes(fixture.core(), fixture.client_key())
        }

        /// Given synchronized output, when start and end repeat, then only one pair reaches the terminal.
        #[test]
        fn synchronized_updates_emit_one_start_and_end() {
            // Given
            let (fixture, _) = fixture();
            // When
            for command in [
                TtyOutputCommand::SyncStart,
                TtyOutputCommand::SyncStart,
                TtyOutputCommand::SyncEnd,
                TtyOutputCommand::SyncEnd,
            ] {
                dispatch_client_tty_output(fixture.core(), fixture.client_key(), command);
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
            let command = TtyCommand::SetSelection {
                clip: b"c\0",
                data: b"x\xff",
            };
            // When
            execute(&fixture, &context, command);
            assert!(bytes(&fixture).is_empty(), "unstarted terminal sent selection");
            fixture.with_registered_tty(|tty| {
                tty.flags
                    .insert(TtyFlags::STARTED)
            });
            execute(&fixture, &context, command);
            // Then
            assert_eq!(bytes(&fixture), b"c:eP8=;", "clipboard encoding changed");
            assert!(
                fixture.with_registered_tty(|tty| tty
                    .flags
                    .contains(TtyFlags::NO_BLOCK)),
                "selection lost no-block flag"
            );
        }

        /// Given synchronized output, when starts repeat or output is blocked, then each transition is emitted once.
        #[test]
        fn sync_transitions_ignore_duplicates_and_blocked_output() {
            // Given
            let (fixture, _) = fixture();
            // When
            dispatch_client_tty_output(fixture.core(), fixture.client_key(), TtyOutputCommand::SyncStart);
            dispatch_client_tty_output(fixture.core(), fixture.client_key(), TtyOutputCommand::SyncStart);
            fixture.with_registered_tty(|tty| {
                tty.flags
                    .insert(TtyFlags::BLOCK)
            });
            dispatch_client_tty_output(fixture.core(), fixture.client_key(), TtyOutputCommand::SyncEnd);
            assert!(
                fixture.with_registered_tty(|tty| tty
                    .flags
                    .contains(TtyFlags::SYNCING)),
                "blocked end closed sync"
            );
            fixture.with_registered_tty(|tty| {
                tty.flags
                    .remove(TtyFlags::BLOCK)
            });
            dispatch_client_tty_output(fixture.core(), fixture.client_key(), TtyOutputCommand::SyncEnd);
            dispatch_client_tty_output(fixture.core(), fixture.client_key(), TtyOutputCommand::SyncEnd);
            // Then
            assert_eq!(bytes(&fixture), b"S1;S2;", "sync sequence changed");
            assert!(
                fixture.with_registered_tty(|tty| !tty
                    .flags
                    .contains(TtyFlags::SYNCING)),
                "sync stayed open"
            );
        }

        /// Given a target requiring full redraw, when alignment cannot be drawn, then its callback runs exactly once.
        #[test]
        fn full_redraw_is_requested_once_without_terminal_output() {
            // Given
            let (fixture, mut context) = fixture();
            context
                .flags
                .insert(TtyContextFlags::WINDOW_BIGGER);
            context.redraw = Some(|_, _| {
                REDRAWS.fetch_add(1, Ordering::SeqCst);
            });
            REDRAWS.store(0, Ordering::SeqCst);
            // When
            execute(&fixture, &context, TtyCommand::AlignmentTest);
            // Then
            assert_eq!(REDRAWS.load(Ordering::SeqCst), 1, "redraw callback count changed");
            assert!(bytes(&fixture).is_empty(), "redraw fallback sent bytes");
        }

        /// Given a blank full-width line, when drawn, then erase bytes are used and cursor suppression is restored.
        #[test]
        fn blank_line_uses_erase_and_restores_cursor_flag() {
            // Given
            let (fixture, _) = fixture();
            fixture.with_registered_tty(|tty| tty.width = 12);
            let mut screen = Screen::default();
            screen.init(fixture.core(), 12, 1, 0);
            // When
            dispatch_client_tty_output(
                fixture.core(),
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
                    .flags
                    .contains(TtyFlags::NO_CURSOR)),
                "drawing leaked cursor suppression"
            );
        }
    }

    mod raw_output {
        use super::*;
        use crate::terminal::tty::tests::Fixture;

        /// A live, unopened terminal with a registered client, without terminal capabilities.
        fn execute_raw(fixture: &Fixture, bytes: &[u8]) {
            dispatch_client_tty_output(
                fixture.core(),
                fixture.client_key(),
                TtyOutputCommand::Command(TtyCommand::RawString(bytes), &TtyCommandContext::default()),
            );
        }

        /// Given raw non-UTF-8 bytes, when sent, then output preserves every byte and invalidates drawing state.
        #[test]
        fn raw_bytes_keep_order_and_invalidate_the_terminal() {
            // Given
            let fixture = Fixture::new();
            fixture.with_registered_tty(|tty| {
                tty.term = Some(Box::new(TermCaps::new(None, b"test", None)));
                tty.cursor_x = Some(3);
            });
            // When
            execute_raw(&fixture, b"first\0\xff");
            execute_raw(&fixture, b"second");
            // Then
            let output = crate::terminal::tty::test_support::tty_bytes(fixture.core(), fixture.client_key());
            assert_eq!(output, b"first\0\xffsecond", "raw output {output:?}");
            fixture.with_registered_tty(|tty| {
                assert_eq!(tty.cursor_x, None, "raw output must forget the cursor");
                assert_eq!(
                    *tty.attributes
                        .current(),
                    GRID_DEFAULT_CELL,
                    "raw output must forget attributes"
                );
                assert!(
                    tty.flags
                        .contains(TtyFlags::NO_BLOCK),
                    "raw output must not be discarded later"
                );
            });
        }
    }

    #[test]
    fn commands_capture_only_the_rows_their_handlers_can_read() {
        let _core = crate::terminal::tty::test_support::drawing_core();
        let mut screen = Screen::default();
        screen.init(&_core, 12, 6, 0);
        screen.set_cursor(Point {
            x: 3,
            y: 4,
        });
        screen.set_scroll_region(1, 5);
        let mut context = TtyCommandContext::default();
        context.capture_drawing_state(&screen);
        let cell = GRID_DEFAULT_CELL;
        let mut wide = cell;
        wide.character
            .set_width(2);

        for command in [
            TtyCommand::RedrawLine(2),
            TtyCommand::InsertCharacters(2),
            TtyCommand::DeleteCharacters(2),
            TtyCommand::Cells {
                cell: &cell,
                bytes: b"ab",
            },
            TtyCommand::Cell(&wide),
        ] {
            assert_eq!(command.capture_rows(&context), Some((4, 4)), "{command:?}");
        }
        for command in [
            TtyCommand::InsertLines(2),
            TtyCommand::DeleteLines(2),
            TtyCommand::ReverseIndex,
            TtyCommand::ScrollUp(2),
            TtyCommand::ScrollDown(2),
        ] {
            assert_eq!(command.capture_rows(&context), Some((1, 5)), "{command:?}");
        }
        for command in [
            TtyCommand::Cell(&cell),
            TtyCommand::ClearCharacters(2),
            TtyCommand::ClearEndOfScreen,
            TtyCommand::ClearStartOfScreen,
            TtyCommand::ClearScreen,
            TtyCommand::AlignmentTest,
            TtyCommand::SetSelection {
                clip: b"c\0",
                data: b"data",
            },
            TtyCommand::RawString(b"raw"),
            TtyCommand::SyncStart,
        ] {
            assert_eq!(command.capture_rows(&context), None, "{command:?}");
        }
    }

    #[test]
    fn prepared_dispatch_borrows_payloads_but_not_the_screen() {
        let _core = crate::terminal::tty::test_support::drawing_core();
        let mut screen = Screen::default();
        screen.init(&_core, 12, 6, 0);
        let mut context = TtyCommandContext::default();
        context.capture_drawing_state(&screen);
        let cell = GRID_DEFAULT_CELL;
        let bytes = *b"abc";
        let prepared = context.prepare_dispatch(
            TtyCommand::Cells {
                cell: &cell,
                bytes: &bytes,
            },
            &screen,
        );
        screen.set_cursor_x(7);
        let TtyCommand::Cells {
            cell: borrowed_cell,
            bytes: borrowed_bytes,
        } = prepared.command
        else {
            unreachable!("prepared command keeps its variant");
        };
        assert!(ptr::eq(borrowed_cell, &cell));
        assert!(ptr::eq(borrowed_bytes.as_ptr(), bytes.as_ptr()));
        prepared.send(&_core);
        assert_eq!(screen.cursor_x(), 7);
    }
}
