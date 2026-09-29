use super::clip::{
    for_each_range, tty_check_overlay, tty_clamp_line, tty_clear_pane_area, tty_clear_pane_line, tty_draw_pane,
    tty_is_visible, tty_redraw_region,
};
use super::*;

unsafe fn tty_emulate_repeat(tty: *mut Tty, code: TtyCode, code1: TtyCode, count: u32) {
    let term = (*tty).term();
    if term.has(code) {
        tty_putcode_i(tty, code, count as i32);
    } else {
        for _ in 0..count {
            tty_putcode(tty, code1);
        }
    }
}

/// Redraws the command's count of cells at its cursor, where they show.
pub unsafe fn tty_cmd_redrawline(tty: *mut Tty, ctx: *const TtyCommandContext) {
    let (cursor_x, cursor_y) = ((*ctx).cursor_x, (*ctx).cursor_y);
    let Some((columns, row)) = tty_clamp_line(
        &*ctx,
        cursor_x,
        cursor_y,
        (*ctx)
            .argument
            .count(),
    ) else {
        return;
    };
    let ranges = tty_check_overlay_range(tty, columns.start, row, columns.length);
    for_each_range(ranges, |range| {
        let column = cursor_x + columns.skip + range.px - columns.start;
        let style = (*ctx).style_context();
        tty_draw_line_from(&mut *tty, &(*ctx).screen, column, cursor_y, range.nx, range.px, row, Some(&style));
    });
}

/// Starts a synchronized update (DECSET 2026) unless one is open or output
/// is blocked.
pub unsafe fn tty_sync_start(tty: *mut Tty) {
    let flags = (*tty).flags;
    if flags.intersects(TtyFlags::BLOCK | TtyFlags::SYNCING) {
        return;
    }
    (*tty).flags |= TtyFlags::SYNCING;
    let term = (*tty).term();
    if term.has(TtyCode::TTYC_SYNC) {
        let client_name = (&*tty).client_name();
        crate::log_debug!("{} sync start", LogBytes(&client_name));
        tty_putcode_i(tty, TtyCode::TTYC_SYNC, 1);
    }
}

/// Ends the open synchronized update, unless output is blocked.
pub unsafe fn tty_sync_end(tty: *mut Tty) {
    let flags = (*tty).flags;
    if flags.contains(TtyFlags::BLOCK) || !flags.contains(TtyFlags::SYNCING) {
        return;
    }
    (*tty).flags &= !TtyFlags::SYNCING;
    let term = (*tty).term();
    if term.has(TtyCode::TTYC_SYNC) {
        let client_name = (&*tty).client_name();
        crate::log_debug!("{} sync end", LogBytes(&client_name));
        tty_putcode_i(tty, TtyCode::TTYC_SYNC, 2);
    }
}

fn tty_client_ready(ctx: &TtyCommandContext, client: &Client) -> bool {
    if client
        .session()
        .is_null()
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
    if ctx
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

fn tty_command_rows(command: TtyCommand, context: &TtyCommandContext) -> Option<(u32, u32)> {
    if ptr::fn_addr_eq(command, tty_cmd_cell as TtyCommand) {
        let wide = context
            .cell
            .as_ref()
            .is_some_and(|cell| {
                cell.character
                    .width()
                    > 1
            });
        return wide.then_some((context.cursor_y, context.cursor_y));
    }
    let draws_cursor_line =
        [tty_cmd_redrawline as TtyCommand, tty_cmd_insertcharacter, tty_cmd_deletecharacter, tty_cmd_cells]
            .into_iter()
            .any(|candidate| ptr::fn_addr_eq(command, candidate));
    if draws_cursor_line {
        return Some((context.cursor_y, context.cursor_y));
    }
    let draws_scroll_region = [
        tty_cmd_insertline as TtyCommand,
        tty_cmd_deleteline,
        tty_cmd_reverseindex,
        tty_cmd_linefeed,
        tty_cmd_scrollup,
        tty_cmd_scrolldown,
    ]
    .into_iter()
    .any(|candidate| ptr::fn_addr_eq(command, candidate));
    draws_scroll_region.then_some((context.scroll_upper, context.scroll_lower))
}

impl TtyCommandContext {
    pub(crate) fn prepare_dispatch<'context>(
        &'context mut self,
        command: TtyCommand,
        screen: &Screen,
    ) -> PreparedTtyDispatch<'context> {
        if let Some((first_row, last_row)) = tty_command_rows(command, self) {
            self.snapshot_screen(screen, first_row, last_row);
        }
        PreparedTtyDispatch {
            command,
            context: self,
        }
    }
}

pub(crate) struct PreparedTtyDispatch<'context> {
    command: TtyCommand,
    context: &'context mut TtyCommandContext,
}

impl PreparedTtyDispatch<'_> {
    /// Sends the prepared command after its source-screen borrow has ended.
    pub(crate) fn send(self) {
        // SAFETY: preparation owns every value consumed by the command and
        // installs the typed target callbacks that validate each live client.
        unsafe {
            let Self {
                command,
                context,
            } = self;
            let Some(set_client) = context.set_client else {
                return;
            };
            for client in server_clients!(snapshot) {
                if tty_client_ready(context, &*client) {
                    match set_client(context, client) {
                        -1 => break,
                        0 => {}
                        _ => command(&raw mut (*client).tty, context),
                    }
                }
            }
        }
    }
}

unsafe fn tty_edit_characters(tty: *mut Tty, ctx: *const TtyCommandContext, code: TtyCode, code1: TtyCode) {
    let overlay_checks_content = (&*tty).overlay_checks_content();
    let (has_code, has_code1) = {
        let term = (&*tty).term();
        (term.has(code), term.has(code1))
    };
    if (*ctx)
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
        || !(&*tty).full_width(&*ctx)
        || tty_fake_bce(tty, &raw const (*ctx).defaults, (*ctx).background) != 0
        || !has_code && !has_code1
        || overlay_checks_content
    {
        tty_draw_pane(tty, ctx, (*ctx).cursor_y);
        return;
    }
    let style = (*ctx).style_context();
    tty_default_attributes(tty, (*ctx).background, ptr::from_ref(&style));
    tty_cursor_pane(tty, ctx, (*ctx).cursor_x, (*ctx).cursor_y);
    tty_emulate_repeat(
        tty,
        code,
        code1,
        (*ctx)
            .argument
            .count(),
    );
}

pub unsafe fn tty_cmd_insertcharacter(tty: *mut Tty, ctx: *const TtyCommandContext) {
    tty_edit_characters(tty, ctx, TtyCode::TTYC_ICH, TtyCode::TTYC_ICH1);
}

pub unsafe fn tty_cmd_deletecharacter(tty: *mut Tty, ctx: *const TtyCommandContext) {
    tty_edit_characters(tty, ctx, TtyCode::TTYC_DCH, TtyCode::TTYC_DCH1);
}

pub unsafe fn tty_cmd_clearcharacter(tty: *mut Tty, ctx: *const TtyCommandContext) {
    let style = (*ctx).style_context();
    tty_default_attributes(tty, (*ctx).background, ptr::from_ref(&style));
    let (x, y) = ((*ctx).cursor_x, (*ctx).cursor_y);
    tty_clear_pane_line(
        tty,
        ctx,
        y,
        x,
        (*ctx)
            .argument
            .count(),
        (*ctx).background,
    );
}

unsafe fn tty_edit_lines(tty: *mut Tty, ctx: *const TtyCommandContext, code: TtyCode, code1: TtyCode) {
    let overlay_checks_content = (&*tty).overlay_checks_content();
    let (has_region, has_code1) = {
        let term = (&*tty).term();
        (term.has(TtyCode::TTYC_CSR), term.has(code1))
    };
    if (*ctx)
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
        || !(&*tty).full_width(&*ctx)
        || tty_fake_bce(tty, &raw const (*ctx).defaults, (*ctx).background) != 0
        || !has_region
        || !has_code1
        || (*ctx).width == 1
        || (*ctx).height == 1
        || overlay_checks_content
    {
        tty_redraw_region(tty, ctx);
        return;
    }
    let style = (*ctx).style_context();
    tty_default_attributes(tty, (*ctx).background, ptr::from_ref(&style));
    tty_region_pane(tty, ctx, (*ctx).scroll_upper, (*ctx).scroll_lower);
    tty_margin_off(tty);
    tty_cursor_pane(tty, ctx, (*ctx).cursor_x, (*ctx).cursor_y);
    tty_emulate_repeat(
        tty,
        code,
        code1,
        (*ctx)
            .argument
            .count(),
    );
    (*tty).cursor_x = None;
    (*tty).cursor_y = None;
}

pub unsafe fn tty_cmd_insertline(tty: *mut Tty, ctx: *const TtyCommandContext) {
    tty_edit_lines(tty, ctx, TtyCode::TTYC_IL, TtyCode::TTYC_IL1);
}

pub unsafe fn tty_cmd_deleteline(tty: *mut Tty, ctx: *const TtyCommandContext) {
    tty_edit_lines(tty, ctx, TtyCode::TTYC_DL, TtyCode::TTYC_DL1);
}

pub unsafe fn tty_cmd_clearline(tty: *mut Tty, ctx: *const TtyCommandContext) {
    let style = (*ctx).style_context();
    tty_default_attributes(tty, (*ctx).background, ptr::from_ref(&style));
    tty_clear_pane_line(tty, ctx, (*ctx).cursor_y, 0, (*ctx).width, (*ctx).background);
}

pub unsafe fn tty_cmd_clearendofline(tty: *mut Tty, ctx: *const TtyCommandContext) {
    let nx = (*ctx).width - (*ctx).cursor_x;
    let style = (*ctx).style_context();
    tty_default_attributes(tty, (*ctx).background, ptr::from_ref(&style));
    tty_clear_pane_line(tty, ctx, (*ctx).cursor_y, (*ctx).cursor_x, nx, (*ctx).background);
}

pub unsafe fn tty_cmd_clearstartofline(tty: *mut Tty, ctx: *const TtyCommandContext) {
    let style = (*ctx).style_context();
    tty_default_attributes(tty, (*ctx).background, ptr::from_ref(&style));
    let nx = (*ctx).cursor_x + 1;
    tty_clear_pane_line(tty, ctx, (*ctx).cursor_y, 0, nx, (*ctx).background);
}

unsafe fn tty_cannot_scroll(tty: *mut Tty, ctx: *const TtyCommandContext) -> bool {
    let terminal = &*tty;
    let overlay_checks_content = terminal.overlay_checks_content();
    let (has_margins, has_region) = {
        let term = terminal.term();
        (
            term.flags
                .contains(TermFlags::DECSLRM),
            term.has(TtyCode::TTYC_CSR),
        )
    };
    (*ctx)
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
        || !(&*tty).full_width(&*ctx) && !has_margins
        || tty_fake_bce(tty, &raw const (*ctx).defaults, Colour::Default) != 0
        || !has_region
        || (*ctx).width == 1
        || (*ctx).height == 1
        || overlay_checks_content
}

unsafe fn tty_has_reverse_index(tty: *mut Tty) -> bool {
    let term = (&*tty).term();
    term.has(TtyCode::TTYC_RI) || term.has(TtyCode::TTYC_RIN)
}

unsafe fn tty_prepare_scroll(tty: *mut Tty, ctx: *const TtyCommandContext) {
    let style = (*ctx).style_context();
    tty_default_attributes(tty, (*ctx).background, ptr::from_ref(&style));
    tty_region_pane(tty, ctx, (*ctx).scroll_upper, (*ctx).scroll_lower);
    tty_margin_pane(tty, ctx);
}

pub unsafe fn tty_cmd_reverseindex(tty: *mut Tty, ctx: *const TtyCommandContext) {
    if (*ctx).cursor_y != (*ctx).scroll_upper {
        return;
    }
    if tty_cannot_scroll(tty, ctx) || !tty_has_reverse_index(tty) {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_prepare_scroll(tty, ctx);
    tty_cursor_pane(tty, ctx, (*ctx).cursor_x, (*ctx).scroll_upper);
    let term = (*tty).term();
    if term.has(TtyCode::TTYC_RI) {
        tty_putcode(tty, TtyCode::TTYC_RI);
    } else {
        tty_putcode_i(tty, TtyCode::TTYC_RIN, 1);
    }
}

pub unsafe fn tty_cmd_linefeed(tty: *mut Tty, ctx: *const TtyCommandContext) {
    if (*ctx).cursor_y != (*ctx).scroll_lower {
        return;
    }
    if tty_cannot_scroll(tty, ctx) {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_prepare_scroll(tty, ctx);
    let x = (*ctx).offset_x + (*ctx).cursor_x as i32;
    if i64::from(x) > i64::from((*tty).scroll_right) {
        let Some(y) = (*ctx).terminal_y((*ctx).cursor_y) else {
            return;
        };
        if (*tty)
            .term()
            .flags
            .contains(TermFlags::DECSLRM)
        {
            tty_cursor(tty, (*tty).scroll_right, y);
        } else {
            tty_cursor(tty, 0, y);
        }
    } else {
        tty_cursor_pane(tty, ctx, (*ctx).cursor_x, (*ctx).cursor_y);
    }
    tty_putc(tty, b'\n');
}

pub unsafe fn tty_cmd_scrollup(tty: *mut Tty, ctx: *const TtyCommandContext) {
    if tty_cannot_scroll(tty, ctx) {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_prepare_scroll(tty, ctx);
    let count = (*ctx)
        .argument
        .count();
    let term = (*tty).term();
    if count == 1 || !term.has(TtyCode::TTYC_INDN) {
        if term
            .flags
            .contains(TermFlags::DECSLRM)
        {
            tty_cursor(tty, (*tty).scroll_right, (*tty).scroll_lower);
        } else {
            tty_cursor(tty, 0, (*tty).scroll_lower);
        }
        for _ in 0..count {
            tty_putc(tty, b'\n');
        }
    } else {
        let y = (*tty)
            .cursor_y
            .unwrap_or(0);
        tty_cursor(tty, 0, y);
        tty_putcode_i(tty, TtyCode::TTYC_INDN, count as i32);
    }
}

pub unsafe fn tty_cmd_scrolldown(tty: *mut Tty, ctx: *const TtyCommandContext) {
    if tty_cannot_scroll(tty, ctx) || !tty_has_reverse_index(tty) {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_prepare_scroll(tty, ctx);
    tty_cursor_pane(tty, ctx, (*ctx).cursor_x, (*ctx).scroll_upper);
    let count = (*ctx)
        .argument
        .count();
    let term = (*tty).term();
    if term.has(TtyCode::TTYC_RIN) {
        tty_putcode_i(tty, TtyCode::TTYC_RIN, count as i32);
    } else {
        for _ in 0..count {
            tty_putcode(tty, TtyCode::TTYC_RI);
        }
    }
}

unsafe fn tty_prepare_screen_clear(tty: *mut Tty, ctx: *const TtyCommandContext) {
    let style = (*ctx).style_context();
    tty_default_attributes(tty, (*ctx).background, ptr::from_ref(&style));
    tty_region_pane(tty, ctx, 0, (*ctx).height - 1);
    tty_margin_off(tty);
}

pub unsafe fn tty_cmd_clearendofscreen(tty: *mut Tty, ctx: *const TtyCommandContext) {
    let (cursor_x, cursor_y) = ((*ctx).cursor_x, (*ctx).cursor_y);
    let (width, height, background) = ((*ctx).width, (*ctx).height, (*ctx).background);
    tty_prepare_screen_clear(tty, ctx);
    let below = height - cursor_y - 1;
    tty_clear_pane_area(tty, ctx, cursor_y + 1, below, 0, width, background);
    let rest = width.wrapping_sub(cursor_x);
    tty_clear_pane_line(tty, ctx, cursor_y, cursor_x, rest, background);
}

pub unsafe fn tty_cmd_clearstartofscreen(tty: *mut Tty, ctx: *const TtyCommandContext) {
    let (cursor_x, cursor_y) = ((*ctx).cursor_x, (*ctx).cursor_y);
    let (width, background) = ((*ctx).width, (*ctx).background);
    tty_prepare_screen_clear(tty, ctx);
    tty_clear_pane_area(tty, ctx, 0, cursor_y, 0, width, background);
    tty_clear_pane_line(tty, ctx, cursor_y, 0, cursor_x + 1, background);
}

pub unsafe fn tty_cmd_clearscreen(tty: *mut Tty, ctx: *const TtyCommandContext) {
    tty_prepare_screen_clear(tty, ctx);
    tty_clear_pane_area(tty, ctx, 0, (*ctx).height, 0, (*ctx).width, (*ctx).background);
}

pub unsafe fn tty_cmd_alignmenttest(tty: *mut Tty, ctx: *const TtyCommandContext) {
    if (*ctx)
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
        || (&*tty).overlay_checks_content()
    {
        (*ctx)
            .redraw
            .expect("tty command without redraw callback")(&*ctx);
        return;
    }
    let style = (*ctx).style_context();
    tty_attributes(tty, &grid_default_cell, ptr::from_ref(&style));
    tty_region_pane(tty, ctx, 0, (*ctx).height - 1);
    tty_margin_off(tty);
    for y in 0..(*ctx).height {
        tty_cursor_pane(tty, ctx, 0, y);
        for _ in 0..(*ctx).width {
            tty_putc(tty, b'E');
        }
    }
}

pub unsafe fn tty_cmd_cell(tty: *mut Tty, ctx: *const TtyCommandContext) {
    let cell = (*ctx)
        .cell
        .as_ref()
        .expect("the cell command was given no cell");
    let (cursor_x, cursor_y) = ((*ctx).cursor_x, (*ctx).cursor_y);
    if !tty_is_visible(&*ctx, cursor_x, cursor_y, 1, 1) {
        return;
    }
    let (Some(px), Some(py)) = ((*ctx).terminal_x(cursor_x), (*ctx).terminal_y(cursor_y)) else {
        return;
    };
    let width = u32::from(
        cell.character
            .width(),
    );
    if width == 1 && !tty_check_overlay(tty, px, py) {
        return;
    }
    if width > 1 {
        let ranges = tty_check_overlay_range(tty, px, py, width);
        let mut visible = 0;
        for_each_range(ranges, |range| visible += range.nx);
        if visible < width {
            let style = (*ctx).style_context();
            let (screen_cursor_x, screen_cursor_y) = (*ctx)
                .screen
                .cursor();
            tty_draw_line_from(
                &mut *tty,
                &(*ctx).screen,
                screen_cursor_x,
                screen_cursor_y,
                width,
                px,
                py,
                Some(&style),
            );
            return;
        }
    }
    if (*tty)
        .last_column()
        .is_some_and(|last| px > last)
        && cursor_y == (*ctx).scroll_lower
        && (&*tty).full_width(&*ctx)
    {
        tty_region_pane(tty, ctx, (*ctx).scroll_upper, (*ctx).scroll_lower);
    }
    tty_margin_off(tty);
    let invalidate = (*ctx)
        .flags
        .contains(TtyContextFlags::CELL_INVALIDATE);
    if invalidate {
        tty_invalidate(tty);
    }
    tty_cursor_pane_unless_wrap(tty, ctx, cursor_x, cursor_y);
    let style = (*ctx).style_context();
    tty_cell(tty, cell, ptr::from_ref(&style));
    if invalidate {
        tty_invalidate(tty);
    }
}

pub unsafe fn tty_cmd_cells(tty: *mut Tty, ctx: *const TtyCommandContext) {
    let bytes = (*ctx)
        .argument
        .bytes();
    let (cursor_x, cursor_y) = ((*ctx).cursor_x, (*ctx).cursor_y);
    let count = bytes.len() as u32;
    if !tty_is_visible(&*ctx, cursor_x, cursor_y, count, 1) {
        return;
    }
    let x = (*ctx).offset_x + cursor_x as i32;
    if (*ctx)
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
        && (x < (*ctx).visible_x as i32
            || i64::from(x + count as i32) > i64::from((*ctx).visible_x) + i64::from((*ctx).visible_width))
    {
        if tty_will_wrap(tty, ctx, cursor_x, cursor_y) {
            (*ctx)
                .redraw
                .expect("tty command without redraw callback")(&*ctx);
        } else {
            tty_draw_pane(tty, ctx, cursor_y);
        }
        return;
    }
    tty_margin_off(tty);
    tty_cursor_pane_unless_wrap(tty, ctx, cursor_x, cursor_y);
    let cell = (*ctx)
        .cell
        .as_ref()
        .expect("the cells command was given no cell");
    let style = (*ctx).style_context();
    tty_attributes(tty, cell, ptr::from_ref(&style));
    let (Some(px), Some(py)) = ((*ctx).terminal_x(cursor_x), (*ctx).terminal_y(cursor_y)) else {
        return;
    };
    for_each_range(tty_check_overlay_range(tty, px, py, count), |range| {
        let column = cursor_x + range.px - px;
        tty_cursor_pane_unless_wrap(tty, ctx, column, cursor_y);
        let visible = &bytes[(range.px - px) as usize..][..range.nx as usize];
        tty_putn(
            tty,
            visible
                .as_ptr()
                .cast(),
            visible.len(),
            range.nx,
        );
    });
}

pub unsafe fn tty_cmd_setselection(tty: *mut Tty, ctx: *const TtyCommandContext) {
    let TtyCommandArgument::Selection {
        clip,
        data,
    } = &(*ctx).argument
    else {
        unreachable!("the selection command was given no selection")
    };
    tty_set_selection(
        tty,
        clip.as_ptr()
            .cast(),
        data.as_ptr()
            .cast(),
        data.len(),
    );
}

pub unsafe fn tty_set_selection(
    tty: *mut Tty,
    clip: *const ::core::ffi::c_char,
    buf: *const ::core::ffi::c_char,
    len: usize,
) {
    let flags = (*tty).flags;
    let term = (*tty).term();
    if !flags.contains(TtyFlags::STARTED) || !term.has(TtyCode::TTYC_MS) {
        return;
    }
    let mut encoded = vec![0_u8; 4 * len.div_ceil(3) + 1];
    let _ =
        crate::platform::base64::b64_ntop(::core::slice::from_raw_parts(buf.cast::<u8>(), len), &mut encoded);
    (*tty).flags |= TtyFlags::NO_BLOCK;
    tty_putcode_ss(
        tty,
        TtyCode::TTYC_MS,
        clip,
        encoded
            .as_ptr()
            .cast(),
    );
}

pub unsafe fn tty_cmd_rawstring(tty: *mut Tty, ctx: *const TtyCommandContext) {
    (*tty).flags |= TtyFlags::NO_BLOCK;
    tty_add(
        tty,
        (*ctx)
            .argument
            .bytes(),
    );
    tty_invalidate(tty);
}

pub unsafe fn tty_cmd_syncstart(tty: *mut Tty, ctx: *const TtyCommandContext) {
    let flags = (*ctx).flags;
    let has_overlay = (&*tty)
        .client_access()
        .read(Client::has_overlay);
    let wanted = if flags.contains(TtyContextFlags::OVERLAY_SYNC) {
        flags.contains(TtyContextFlags::SYNC)
    } else {
        flags.contains(TtyContextFlags::SYNC) || has_overlay
    };
    if wanted {
        tty_sync_start(tty);
    }
}
