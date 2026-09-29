use super::*;

/// Redraws the scroll region after a command the terminal cannot apply:
/// line by line when it is small, otherwise through the redraw callback.
pub(super) unsafe fn tty_redraw_region(tty: *mut Tty, ctx: *const TtyCommandContext) {
    let client_name = (&*tty).client_name();
    let name = LogBytes(&client_name);
    let large = (*ctx).scroll_lower < (*ctx).scroll_upper
        || (*ctx).scroll_lower - (*ctx).scroll_upper >= (*ctx).height / 2;
    if large
        || (*ctx)
            .flags
            .contains(TtyContextFlags::PANE_OBSCURED)
    {
        crate::log_debug!("tty_redraw_region: {name} large region redraw");
        (*ctx)
            .redraw
            .expect("tty command without redraw callback")(&*ctx);
        return;
    }
    crate::log_debug!(
        "tty_redraw_region: {name} small region redraw ({}-{})",
        (*ctx).scroll_upper,
        (*ctx).scroll_lower
    );
    for y in (*ctx).scroll_upper..=(*ctx).scroll_lower {
        tty_draw_pane(tty, ctx, y);
    }
}

/// Whether any of the `nx` by `ny` cells at `px`,`py` in the target region
/// show on the terminal.
pub(super) fn tty_is_visible(ctx: &TtyCommandContext, px: u32, py: u32, nx: u32, ny: u32) -> bool {
    if nx == 0 || ny == 0 {
        return false;
    }
    if !ctx
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
    {
        return true;
    }
    let x = ctx.window_offset_x + px as i32;
    let y = ctx.window_offset_y + py as i32;
    if ctx.visible_width == 0 || ctx.visible_height == 0 || x < 0 || y < 0 {
        // C treats a negative origin as an unsigned coordinate beyond the view.
        return false;
    }
    let visible_right = i64::from(ctx.visible_x) + i64::from(ctx.visible_width);
    let visible_bottom = i64::from(ctx.visible_y) + i64::from(ctx.visible_height);
    x + nx as i32 > ctx.visible_x as i32
        && i64::from(x) < visible_right
        && y + ny as i32 > ctx.visible_y as i32
        && i64::from(y) < visible_bottom
}

/// One axis of a span of the target region clipped to what the terminal shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ClippedSpan {
    /// Cells of the span left off at its start.
    pub(super) skip: u32,
    /// Where what is left starts on the terminal.
    pub(super) start: u32,
    pub(super) length: u32,
}

/// Clips `length` cells starting at `window_start` in the window
/// (`terminal_start` once moved past a top status line) to the visible part
/// `visible_start`, `visible_length`. The caller says whether the span starts
/// inside it because tmux compares line columns signed and the rest unsigned.
fn clip_span(
    starts_visible: bool,
    window_start: i32,
    terminal_start: i32,
    length: u32,
    visible_start: u32,
    visible_length: u32,
) -> ClippedSpan {
    let visible_end = i64::from(visible_start) + i64::from(visible_length);
    let ends_visible = i64::from(window_start + length as i32) <= visible_end;
    match (starts_visible, ends_visible) {
        (true, true) => ClippedSpan {
            skip: 0,
            // Negative terminal positions are deliberately clipped at the drawing boundary.
            start: (terminal_start - visible_start as i32).max(0) as u32,
            length,
        },
        // Cut at both ends: tmux skips `visible_start` cells.
        (false, false) => ClippedSpan {
            skip: visible_start,
            start: 0,
            length: visible_length,
        },
        (false, true) => {
            let skip = u32::try_from(visible_start as i32 - terminal_start).unwrap_or(length);
            ClippedSpan {
                skip,
                start: 0,
                length: length.saturating_sub(skip),
            }
        }
        (true, false) => {
            let start = (terminal_start - visible_start as i32).max(0) as u32;
            ClippedSpan {
                skip: 0,
                start,
                length: visible_length.saturating_sub(start),
            }
        }
    }
}

/// Clips `nx` cells at `px`,`py` of the target region to the part the
/// terminal shows, returning the columns and the terminal row; `None` when
/// none of them show.
pub(super) fn tty_clamp_line(ctx: &TtyCommandContext, px: u32, py: u32, nx: u32) -> Option<(ClippedSpan, u32)> {
    if !tty_is_visible(ctx, px, py, nx, 1) {
        return None;
    }
    let window_x = ctx.window_offset_x + px as i32;
    let columns = clip_span(
        window_x >= ctx.visible_x as i32,
        window_x,
        ctx.offset_x + px as i32,
        nx,
        ctx.visible_x,
        ctx.visible_width,
    );
    if columns.length > nx {
        crate::fatalx!("tty_clamp_line: x too big, {} > {nx}", columns.length);
    }
    Some((columns, ctx.terminal_y(py)?))
}

/// Clears `nx` cells at `px`,`py` on the terminal, erasing where the terminal
/// can and nothing covers the line, otherwise writing spaces.
unsafe fn tty_clear_line(tty: *mut Tty, defaults: *const Cell, py: u32, px: u32, nx: u32, bg: Colour) {
    let client_name = (&*tty).client_name();
    let overlay_checks_content = (&*tty).overlay_checks_content();
    crate::log_debug!("tty_clear_line: {}, {nx} at {px},{py}", LogBytes(&client_name));
    if nx == 0 {
        return;
    }
    let (has_clear_to_end, has_clear_to_start, has_clear_characters) = {
        let term = (&*tty).term();
        (term.has(TtyCode::TTYC_EL), term.has(TtyCode::TTYC_EL1), term.has(TtyCode::TTYC_ECH))
    };
    if !overlay_checks_content && tty_fake_bce(tty, defaults, bg) == 0 {
        if (px >= (*tty).width || nx >= (*tty).width - px) && has_clear_to_end {
            tty_cursor(tty, px, py);
            tty_putcode(tty, TtyCode::TTYC_EL);
            return;
        }
        if px == 0 && has_clear_to_start {
            tty_cursor(tty, nx - 1, py);
            tty_putcode(tty, TtyCode::TTYC_EL1);
            return;
        }
        if has_clear_characters {
            tty_cursor(tty, px, py);
            tty_putcode_i(tty, TtyCode::TTYC_ECH, nx as i32);
            return;
        }
    }
    for_each_range(tty_check_overlay_range(tty, px, py, nx), |range| {
        tty_cursor(tty, range.px, py);
        tty_repeat_space(tty, range.nx);
    });
}

/// Runs `draw` on each non-empty range of `ranges`, reading the list afresh
/// every time: `draw` may check overlays again, which reuses (and may grow)
/// the same list, and C carried on with whatever it then held.
pub(super) unsafe fn for_each_range(ranges: *mut VisibleRanges, mut draw: impl FnMut(VisibleRange)) {
    let mut index = 0;
    while index
        < (*ranges)
            .ranges
            .len()
    {
        let range = (&(*ranges).ranges)[index];
        if range.nx != 0 {
            draw(range);
        }
        index += 1;
    }
}

/// Clears `nx` cells at `px`,`py` of the target region where they show.
pub(super) unsafe fn tty_clear_pane_line(
    tty: *mut Tty,
    ctx: *const TtyCommandContext,
    py: u32,
    px: u32,
    nx: u32,
    bg: Colour,
) {
    let client_name = (&*tty).client_name();
    crate::log_debug!("tty_clear_pane_line: {}, {nx} at {px},{py}", LogBytes(&client_name));
    let Some((columns, row)) = tty_clamp_line(&*ctx, px, py, nx) else {
        return;
    };
    let ranges = tty_check_overlay_range(tty, columns.start, row, columns.length);
    for_each_range(ranges, |range| {
        tty_clear_line(tty, &raw const (*ctx).defaults, row, range.px, range.nx, bg);
    });
}

/// Clips the `nx` by `ny` cells at `px`,`py` of the target region to the part
/// the terminal shows; `None` when none of them show.
fn tty_clamp_area(
    ctx: &TtyCommandContext,
    px: u32,
    py: u32,
    nx: u32,
    ny: u32,
) -> Option<(ClippedSpan, ClippedSpan)> {
    if !tty_is_visible(ctx, px, py, nx, ny) {
        return None;
    }
    let window_x = ctx.window_offset_x + px as i32;
    let window_y = ctx.window_offset_y + py as i32;
    let mut columns = clip_span(
        window_x >= ctx.visible_x as i32,
        window_x,
        ctx.offset_x + px as i32,
        nx,
        ctx.visible_x,
        ctx.visible_width,
    );
    if !ctx
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
        && window_x < 0
        && window_x + nx as i32 >= 0
    {
        // C's area clamp uses unsigned origins, unlike its signed line clamp.
        columns = ClippedSpan {
            skip: 0,
            // Wraps like C: a negative pane offset crosses this unsigned area-clamp boundary.
            start: (ctx.offset_x as u32)
                .wrapping_add(px)
                .wrapping_sub(ctx.visible_x),
            length: nx,
        };
    }
    if columns.length > nx {
        crate::fatalx!("tty_clamp_area: x too big, {} > {nx}", columns.length);
    }
    let rows = clip_span(
        window_y >= ctx.visible_y as i32,
        window_y,
        ctx.offset_y + py as i32,
        ny,
        ctx.visible_y,
        ctx.visible_height,
    );
    if rows.length > ny {
        crate::fatalx!("tty_clamp_area: y too big, {} > {ny}", rows.length);
    }
    Some((columns, rows))
}

/// Clears the `nx` by `ny` cells at `px`,`py` on the terminal with the
/// cheapest sequence it has, or line by line.
unsafe fn tty_clear_area(
    tty: *mut Tty,
    ctx: *const TtyCommandContext,
    py: u32,
    mut ny: u32,
    px: u32,
    mut nx: u32,
    bg: Colour,
) {
    let client_name = (&*tty).client_name();
    let overlay_checks_content = (&*tty).overlay_checks_content();
    let defaults: *const Cell = &raw const (*ctx).defaults;
    crate::log_debug!("tty_clear_area: {}, {nx},{ny} at {px},{py}", LogBytes(&client_name));
    if nx == 0 || ny == 0 {
        return;
    }
    if px >= (*tty).width || py >= (*tty).height {
        return;
    }
    let right = px + nx.min((*tty).width - px);
    let bottom = py + ny.min((*tty).height - py);
    nx = right - px;
    ny = bottom - py;
    let (has_clear_to_end, has_rectfill, has_margins, has_region, has_scroll) = {
        let term = (&*tty).term();
        (
            term.has(TtyCode::TTYC_ED),
            term.flags
                .contains(TermFlags::DECFRA),
            term.flags
                .contains(TermFlags::DECSLRM),
            term.has(TtyCode::TTYC_CSR),
            term.has(TtyCode::TTYC_INDN),
        )
    };
    if !overlay_checks_content && tty_fake_bce(tty, defaults, bg) == 0 {
        // Step 1: the rest of the terminal from row `py` down.
        if px == 0 && right >= (*tty).width && bottom >= (*tty).height && has_clear_to_end {
            tty_cursor(tty, 0, py);
            tty_putcode(tty, TtyCode::TTYC_ED);
            return;
        }
        // Step 2: a rectangle filled with the background (DECFRA).
        if has_rectfill && !bg.is_default_or_terminal() {
            let sequence = format!("\x1B[32;{};{};{bottom};{right}$x", py + 1, px + 1);
            tty_put_bytes(tty, sequence.as_bytes());
            return;
        }
        // Step 3: scroll the rows out of a region of full-width lines, or of
        // a region with margins.
        let full_width = px == 0 && right >= (*tty).width;
        let with_margins = nx > 2 && has_margins;
        if ny > 2 && (full_width || with_margins) && has_region && has_scroll {
            tty_region(tty, py, bottom - 1);
            if full_width {
                tty_margin_off(tty);
            } else {
                tty_margin(tty, px, right - 1);
            }
            tty_putcode_i(tty, TtyCode::TTYC_INDN, ny as i32);
            return;
        }
    }
    let mut y = py;
    while y < bottom {
        tty_clear_line(tty, defaults, y, px, nx, bg);
        y += 1;
    }
}

/// Clears the `nx` by `ny` cells at `px`,`py` of the target region where
/// they show.
pub(super) unsafe fn tty_clear_pane_area(
    tty: *mut Tty,
    ctx: *const TtyCommandContext,
    py: u32,
    ny: u32,
    px: u32,
    nx: u32,
    bg: Colour,
) {
    if let Some((columns, rows)) = tty_clamp_area(&*ctx, px, py, nx, ny) {
        tty_clear_area(tty, ctx, rows.start, rows.length, columns.start, columns.length, bg);
    }
}

/// Draws line `py` of the target region where it shows.
pub(super) unsafe fn tty_draw_pane(tty: *mut Tty, ctx: *const TtyCommandContext, py: u32) {
    let width = (*ctx).width;
    let client_name = (&*tty).client_name();
    crate::log_debug!("tty_draw_pane: {} {py}", LogBytes(&client_name));
    if !(*ctx)
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
    {
        let (Some(x), Some(y)) = ((*ctx).terminal_x(0), (*ctx).terminal_y(py)) else {
            return;
        };
        for_each_range(tty_check_overlay_range(tty, x, y, width), |range| {
            let column = range.px - x;
            let style = (*ctx).style_context();
            tty_draw_line_from(&mut *tty, &(*ctx).screen, column, py, range.nx, range.px, y, Some(&style));
        });
        return;
    }
    let Some((columns, row)) = tty_clamp_line(&*ctx, 0, py, width) else {
        return;
    };
    let ranges = tty_check_overlay_range(tty, columns.start, row, columns.length);
    for_each_range(ranges, |range| {
        let column = columns.skip + range.px - columns.start;
        let style = (*ctx).style_context();
        tty_draw_line_from(&mut *tty, &(*ctx).screen, column, py, range.nx, range.px, row, Some(&style));
    });
}

/// Whether no overlay covers the cell at `px`,`py` on the terminal.
pub(super) unsafe fn tty_check_overlay(tty: *mut Tty, px: u32, py: u32) -> bool {
    !server_client_ranges_is_empty(&*tty_check_overlay_range(tty, px, py, 1))
}

/// The parts of `nx` cells at `px`,`py` on the terminal that no overlay
/// covers. The list is reused by the next check.
pub unsafe fn tty_check_overlay_range(tty: *mut Tty, px: u32, py: u32, nx: u32) -> *mut VisibleRanges {
    let core = (&*tty).core();
    let client = (&*tty).client_key();
    if let Some(ranges) = server_client_overlay_visible_ranges(core.state(), client, px, py, nx) {
        return ranges;
    }
    // Nothing covers the terminal: the whole span is one range.
    let ranges = &mut (*tty)
        .r
        .ranges;
    ranges.clear();
    ranges.push(VisibleRange {
        px,
        nx,
    });
    &raw mut (*tty).r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(bigger: bool) -> TtyCommandContext {
        TtyCommandContext {
            screen: TtyDrawingScreen::default(),
            redraw: None,
            set_client: None,
            target: TtyCommandTarget::Detached,
            cell: None,
            flags: if bigger {
                TtyContextFlags::WINDOW_BIGGER
            } else {
                TtyContextFlags::empty()
            },
            argument: TtyCommandArgument::None,
            cursor_x: 0,
            cursor_y: 0,
            scroll_upper: 0,
            scroll_lower: 0,
            offset_x: 0,
            offset_y: 0,
            window_offset_x: 0,
            window_offset_y: 0,
            width: 0,
            height: 0,
            background: Colour::Default,
            defaults: Cell::ZEROED,
            style: TtyCommandStyle::default(),
            visible_x: 0,
            visible_y: 0,
            visible_width: 0,
            visible_height: 0,
        }
    }

    fn panned(x: i32) -> TtyCommandContext {
        let mut ctx = context(true);
        (ctx.window_offset_x, ctx.offset_x) = (x, x);
        (ctx.visible_x, ctx.visible_width) = (10, 20);
        ctx.visible_height = 24;
        ctx
    }

    fn line(ctx: &TtyCommandContext, px: u32, py: u32, nx: u32) -> Option<[u32; 4]> {
        tty_clamp_line(ctx, px, py, nx).map(|(columns, row)| [columns.skip, columns.start, columns.length, row])
    }

    #[test]
    fn pinned_clipping() {
        let mut whole = context(false);
        whole.visible_width = 80;
        assert_eq!(line(&whole, 3, 2, 5), Some([0, 3, 5, 2]), "all visible");
        assert_eq!(line(&panned(25), 0, 1, 10), Some([0, 15, 5, 1]), "cut at the end");
        assert_eq!(line(&panned(5), 0, 1, 10), Some([5, 0, 5, 1]), "cut at the start");
        assert_eq!(line(&panned(5), 0, 1, 40), Some([10, 0, 20, 1]), "cut at both ends");
        assert_eq!(line(&panned(40), 0, 1, 5), None, "right of what shows");

        let mut floating = context(false);
        (floating.window_offset_x, floating.offset_x) = (-3, -3);
        (floating.visible_width, floating.visible_height) = (80, 24);
        assert_eq!(line(&floating, 0, 0, 10), Some([3, 0, 7, 0]));
        let (columns, rows) = tty_clamp_area(&floating, 0, 0, 10, 2).unwrap();
        assert_eq!((columns.start, columns.length), ((-3_i32) as u32, 10));
        assert_eq!((rows.skip, rows.start, rows.length), (0, 0, 2));
        floating.flags = TtyContextFlags::WINDOW_BIGGER;
        assert_eq!(line(&floating, 0, 0, 10), None, "C's unsigned visibility rejects a negative origin");
        assert!(tty_clamp_area(&floating, 0, 0, 10, 2).is_none());
    }

    #[test]
    fn empty_spans_and_views_draw_nothing() {
        let mut ctx = panned(10);
        assert_eq!(line(&ctx, 0, 0, 0), None);
        assert!(tty_clamp_area(&ctx, 0, 0, 10, 0).is_none());
        ctx.visible_width = 0;
        assert_eq!(line(&ctx, 0, 0, 10), None);
        assert!(tty_clamp_area(&ctx, 0, 0, 10, 2).is_none());
    }

    #[test]
    fn pane_margins_keep_signed_offsets_and_c_narrowing() {
        let mut ctx = context(true);
        ctx.offset_x = -3;
        ctx.visible_width = 20;
        ctx.width = 10;
        assert_eq!(pane_margin_bounds(&ctx), (0, 6));
        ctx.offset_x = 30;
        assert_eq!(pane_margin_bounds(&ctx), (20, 20));
    }
}
