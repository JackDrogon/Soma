use super::clip::{
    for_each_range, tty_check_overlay, tty_clamp_line, tty_clear_pane_area, tty_clear_pane_line, tty_draw_pane,
    tty_is_visible, tty_redraw_region,
};
use super::cursor::{
    tty_cursor_output as tty_cursor, tty_cursor_pane_output as tty_cursor_pane,
    tty_cursor_pane_unless_wrap_output as tty_cursor_pane_unless_wrap, tty_invalidate_output as tty_invalidate,
    tty_margin_off_output as tty_margin_off, tty_margin_pane_output as tty_margin_pane,
    tty_region_pane_output as tty_region_pane,
};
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

fn tty_emulate_repeat(tty: &mut Tty, out: &mut TtyOutputContext<'_>, code: TtyCode, code1: TtyCode, count: u32) {
    let term = tty.term();
    if term.has(code) {
        tty.put_code_i(out, code, count as i32);
    } else {
        for _ in 0..count {
            tty.put_code(out, code1);
        }
    }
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
        let Some((columns, row)) = tty_clamp_line(context, cursor_x, cursor_y, count) else {
            return out.effects();
        };
        tty_check_overlay_range(tty, out, columns.start, row, columns.length);
        for_each_range(tty, out, |tty, out, range| {
            let column = cursor_x + columns.skip + range.px - columns.start;
            tty_draw_line(
                tty,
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

/// Starts a synchronized update (DECSET 2026) unless one is open or output
/// is blocked.
pub(super) fn tty_sync_start(tty: &mut Tty, out: &mut TtyOutputContext<'_>) -> TtyEffects {
    let flags = tty.flags;
    if flags.intersects(TtyFlags::BLOCK | TtyFlags::SYNCING) {
        return out.effects();
    }
    tty.flags |= TtyFlags::SYNCING;
    let term = tty.term();
    if term.has(TtyCode::TTYC_SYNC) {
        crate::log_debug!("{} sync start", LogBytes(out.name()));
        tty.put_code_i(out, TtyCode::TTYC_SYNC, 1);
    }
    out.effects()
}

/// Ends the open synchronized update, unless output is blocked.
pub(super) fn tty_sync_end(tty: &mut Tty, out: &mut TtyOutputContext<'_>) -> TtyEffects {
    let flags = tty.flags;
    if flags.contains(TtyFlags::BLOCK) || !flags.contains(TtyFlags::SYNCING) {
        return out.effects();
    }
    tty.flags &= !TtyFlags::SYNCING;
    let term = tty.term();
    if term.has(TtyCode::TTYC_SYNC) {
        crate::log_debug!("{} sync end", LogBytes(out.name()));
        tty.put_code_i(out, TtyCode::TTYC_SYNC, 2);
    }
    out.effects()
}

fn tty_client_ready(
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
            .tty
            .term
            .is_none()
    {
        return false;
    }
    if client
        .flags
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
        .flags
        .intersects(crate::app::server_client::ClientFlags::REDRAW_WINDOW)
        && !client
            .tty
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
                tty_clear_pane_line(tty, out, context, cursor.y, cursor.x, count, context.background());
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
            } => tty_set_selection(tty, out, clip, data),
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
                    .is_some_and(|client| tty_client_ready(context, client, registry))
            });
            if ready {
                #[cfg(test)]
                context.record_dispatch(command);
                match set_client(core, context, client) {
                    -1 => break,
                    0 => {}
                    _ => {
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
            tty_draw_pane(tty, out, context, cursor.y);
            return out.effects();
        }
        tty.default_attributes(out, context.background(), context.cell_style());
        tty_cursor_pane(tty, out, context, context.cursor());
        tty_emulate_repeat(tty, out, code, code1, count);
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
            tty_redraw_region(tty, out, context);
            return out.effects();
        }
        tty.default_attributes(out, context.background(), context.cell_style());
        tty_region_pane(tty, out, context, context.scroll_upper, context.scroll_lower);
        tty_margin_off(tty, out);
        tty_cursor_pane(tty, out, context, context.cursor());
        tty_emulate_repeat(tty, out, code, code1, count);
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
            .flags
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
        tty_region_pane(tty, out, context, context.scroll_upper, context.scroll_lower);
        tty_margin_pane(tty, out, context);
        out.effects()
    }

    fn reverse_index(tty: &mut Tty, out: &mut TtyOutputContext<'_>, context: &TtyCommandContext) -> TtyEffects {
        let cursor = context.cursor();
        if cursor.y != context.scroll_upper {
            return out.effects();
        }
        if Self::cannot_scroll(tty, out, context) || !Self::has_reverse_index(tty) {
            tty_redraw_region(tty, out, context);
            return out.effects();
        }
        Self::prepare_scroll(tty, out, context);
        tty_cursor_pane(
            tty,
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
            tty_redraw_region(tty, out, context);
            return out.effects();
        }
        Self::prepare_scroll(tty, out, context);
        let term = tty.term();
        let region = tty
            .cursor
            .region();
        if count == 1 || !term.has(TtyCode::TTYC_INDN) {
            if term
                .flags
                .contains(TermFlags::DECSLRM)
            {
                tty_cursor(tty, out, region.right, region.lower);
            } else {
                tty_cursor(tty, out, 0, region.lower);
            }
            for _ in 0..count {
                tty.put_byte(out, b'\n');
            }
        } else {
            let y = tty
                .cursor
                .row()
                .unwrap_or(0);
            tty_cursor(tty, out, 0, y);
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
            tty_redraw_region(tty, out, context);
            return out.effects();
        }
        Self::prepare_scroll(tty, out, context);
        tty_cursor_pane(
            tty,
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
        tty_region_pane(tty, out, context, 0, size.height - 1);
        tty_margin_off(tty, out);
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
        tty_clear_pane_area(tty, out, context, area, background);
        let rest = width.wrapping_sub(cursor_x);
        tty_clear_pane_line(tty, out, context, cursor_y, cursor_x, rest, background);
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
        tty_clear_pane_area(tty, out, context, area, background);
        tty_clear_pane_line(tty, out, context, cursor_y, 0, cursor_x + 1, background);
        out.effects()
    }

    fn clear_screen(tty: &mut Tty, out: &mut TtyOutputContext<'_>, context: &TtyCommandContext) -> TtyEffects {
        let size = context.size();
        Self::prepare_screen_clear(tty, out, context);
        let area = Rect {
            origin: Point::default(),
            size,
        };
        tty_clear_pane_area(tty, out, context, area, context.background());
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
        attributes::tty_attributes_output(tty, out, &grid_default_cell, context.cell_style());
        tty_region_pane(tty, out, context, 0, size.height - 1);
        tty_margin_off(tty, out);
        for y in 0..size.height {
            tty_cursor_pane(
                tty,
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
        if !tty_is_visible(context, cursor_x, cursor_y, 1, 1) {
            return out.effects();
        }
        let (Some(px), Some(py)) = (context.terminal_x(cursor_x), context.terminal_y(cursor_y)) else {
            return out.effects();
        };
        let width = u32::from(
            cell.character
                .width(),
        );
        if width == 1 && !tty_check_overlay(tty, out, px, py) {
            return out.effects();
        }
        if width > 1 {
            tty_check_overlay_range(tty, out, px, py, width);
            let mut visible = 0;
            for_each_range(tty, out, |_, _, range| visible += range.nx);
            if visible < width {
                let (screen_cursor_x, screen_cursor_y) = context
                    .drawing_screen()
                    .cursor();
                tty_draw_line(
                    tty,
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
            tty_region_pane(tty, out, context, context.scroll_upper, context.scroll_lower);
        }
        tty_margin_off(tty, out);
        let invalidate = context
            .flags
            .contains(TtyContextFlags::CELL_INVALIDATE);
        if invalidate {
            tty_invalidate(tty, out);
        }
        tty_cursor_pane_unless_wrap(
            tty,
            out,
            context,
            Point {
                x: cursor_x,
                y: cursor_y,
            },
        );
        attributes::tty_cell_output(tty, out, cell, context.cell_style());
        if invalidate {
            tty_invalidate(tty, out);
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
        if !tty_is_visible(context, cursor_x, cursor_y, count, 1) {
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
                tty_draw_pane(tty, out, context, cursor_y);
            }
            return out.effects();
        }
        tty_margin_off(tty, out);
        tty_cursor_pane_unless_wrap(
            tty,
            out,
            context,
            Point {
                x: cursor_x,
                y: cursor_y,
            },
        );
        attributes::tty_attributes_output(tty, out, cell, context.cell_style());
        let (Some(px), Some(py)) = (context.terminal_x(cursor_x), context.terminal_y(cursor_y)) else {
            return out.effects();
        };
        tty_check_overlay_range(tty, out, px, py, count);
        for_each_range(tty, out, |tty, out, range| {
            let column = cursor_x + range.px - px;
            tty_cursor_pane_unless_wrap(
                tty,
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

pub(super) fn tty_set_selection(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    clip: &[u8],
    data: &[u8],
) -> TtyEffects {
    let flags = tty.flags;
    let term = tty.term();
    if !flags.contains(TtyFlags::STARTED) || !term.has(TtyCode::TTYC_MS) {
        return out.effects();
    }
    let mut encoded = vec![
        0_u8;
        4 * data
            .len()
            .div_ceil(3)
            + 1
    ];
    let length =
        crate::platform::base64::b64_ntop(data, &mut encoded).expect("base64 buffer is sized for the input");
    tty.flags |= TtyFlags::NO_BLOCK;
    tty.put_code_ss(out, TtyCode::TTYC_MS, clip, &encoded[..length]);
    out.effects()
}

impl TtyCommand<'_> {
    fn raw_string(tty: &mut Tty, out: &mut TtyOutputContext<'_>, bytes: &[u8]) -> TtyEffects {
        tty.flags |= TtyFlags::NO_BLOCK;
        output::tty_add(tty, out, bytes);
        tty_invalidate(tty, out);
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
            return tty_sync_start(tty, out);
        }
        out.effects()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::server_client::dispatch_client_tty_output;
    use std::ptr;

    mod command_output {
        use super::*;
        use crate::terminal::tty::tests::Fixture;
        use crate::terminal::tty_term::{TermCaps, tty_term_apply};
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
            let mut term = TermCaps::unregistered_for_test();
            for capability in [b"el=end".as_slice(), b"el1=start", b"Sync=S%p1%d;", b"Ms=%p1%s::%p2%s;"] {
                tty_term_apply(&mut term, capability, false);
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
            context.defaults = grid_default_cell;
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
            fixture.with_registered_tty(|tty| {
                let chunks = tty
                    .output
                    .chunks()
                    .iter();
                chunks
                    .flatten()
                    .copied()
                    .collect()
            })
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
                tty.term = Some(TermCaps::unregistered_for_test());
                tty.cursor_x = Some(3);
            });
            // When
            execute_raw(&fixture, b"first\0\xff");
            execute_raw(&fixture, b"second");
            // Then
            fixture.with_registered_tty(|tty| {
                let chunks = tty
                    .output
                    .chunks()
                    .iter();
                let output: Vec<_> = chunks
                    .flatten()
                    .copied()
                    .collect();
                assert_eq!(output, b"first\0\xffsecond", "raw output {output:?}");
                assert_eq!(tty.cursor_x, None, "raw output must forget the cursor");
                assert_eq!(
                    *tty.attributes
                        .current(),
                    grid_default_cell,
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
        screen.cursor_x = 3;
        screen.cursor_y = 4;
        screen.scroll_upper = 1;
        screen.scroll_lower = 5;
        let mut context = TtyCommandContext::default();
        context.capture_drawing_state(&screen);
        let cell = grid_default_cell;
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
        let cell = grid_default_cell;
        let bytes = *b"abc";
        let prepared = context.prepare_dispatch(
            TtyCommand::Cells {
                cell: &cell,
                bytes: &bytes,
            },
            &screen,
        );
        screen.cursor_x = 7;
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
        assert_eq!(screen.cursor_x, 7);
    }
}
