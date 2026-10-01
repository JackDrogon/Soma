use super::cursor::{
    tty_cursor_output as tty_cursor, tty_margin_off_output as tty_margin_off, tty_margin_output as tty_margin,
    tty_region_output as tty_region,
};
use super::*;
use crate::app::core::CoreState;
use crate::geometry::{Point, Rect, Size};

/// Redraws the scroll region after a command the terminal cannot apply:
/// line by line when it is small, otherwise through the redraw callback.
pub(super) fn tty_redraw_region(tty: &mut Tty, out: &mut TtyOutputContext<'_>, context: &TtyCommandContext) {
    let name = LogBytes(out.name());
    let large = context.scroll_lower < context.scroll_upper
        || context.scroll_lower - context.scroll_upper
            >= context
                .size()
                .height
                / 2;
    if large
        || context
            .flags
            .contains(TtyContextFlags::PANE_OBSCURED)
    {
        crate::log_debug!("tty_redraw_region: {name} large region redraw");
        out.redraw_target();
        return;
    }
    crate::log_debug!(
        "tty_redraw_region: {name} small region redraw ({}-{})",
        context.scroll_upper,
        context.scroll_lower
    );
    for y in context.scroll_upper..=context.scroll_lower {
        tty_draw_pane(tty, out, context, y);
    }
}

/// Whether any of the `nx` by `ny` cells at `px`,`py` in the target region
/// show on the terminal.
pub(super) fn tty_is_visible(context: &TtyCommandContext, px: u32, py: u32, nx: u32, ny: u32) -> bool {
    if nx == 0 || ny == 0 {
        return false;
    }
    if !context
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
    {
        return true;
    }
    let offset = context.window_offset();
    let x = offset.x + px as i32;
    let y = offset.y + py as i32;
    if context.visible_width == 0 || context.visible_height == 0 || x < 0 || y < 0 {
        // C treats a negative origin as an unsigned coordinate beyond the view.
        return false;
    }
    let visible_right = i64::from(context.visible_x) + i64::from(context.visible_width);
    let visible_bottom = i64::from(context.visible_y) + i64::from(context.visible_height);
    x + nx as i32 > context.visible_x as i32
        && i64::from(x) < visible_right
        && y + ny as i32 > context.visible_y as i32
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
pub(super) fn tty_clamp_line(
    context: &TtyCommandContext,
    px: u32,
    py: u32,
    nx: u32,
) -> Option<(ClippedSpan, u32)> {
    if !tty_is_visible(context, px, py, nx, 1) {
        return None;
    }
    let window_x = context.window_offset_x + px as i32;
    let columns = clip_span(
        window_x >= context.visible_x as i32,
        window_x,
        context.offset_x + px as i32,
        nx,
        context.visible_x,
        context.visible_width,
    );
    if columns.length > nx {
        crate::fatalx!("tty_clamp_line: x too big, {} > {nx}", columns.length);
    }
    Some((columns, context.terminal_y(py)?))
}

/// Clears `nx` cells at `px`,`py` on the terminal, erasing where the terminal
/// can and nothing covers the line, otherwise writing spaces.
fn tty_clear_line(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    defaults: &Cell,
    py: u32,
    px: u32,
    nx: u32,
    bg: Colour,
) {
    let overlay_checks_content = out.overlay_checks_content();
    crate::log_debug!("tty_clear_line: {}, {nx} at {px},{py}", LogBytes(out.name()));
    if nx == 0 {
        return;
    }
    let (has_clear_to_end, has_clear_to_start, has_clear_characters) = {
        let term = tty.term();
        (term.has(TtyCode::TTYC_EL), term.has(TtyCode::TTYC_EL1), term.has(TtyCode::TTYC_ECH))
    };
    if !overlay_checks_content && !tty.fake_bce(defaults, bg) {
        if (px >= tty.width || nx >= tty.width - px) && has_clear_to_end {
            tty_cursor(tty, out, px, py);
            tty.put_code(out, TtyCode::TTYC_EL);
            return;
        }
        if px == 0 && has_clear_to_start {
            tty_cursor(tty, out, nx - 1, py);
            tty.put_code(out, TtyCode::TTYC_EL1);
            return;
        }
        if has_clear_characters {
            tty_cursor(tty, out, px, py);
            tty.put_code_i(out, TtyCode::TTYC_ECH, nx as i32);
            return;
        }
    }
    tty_check_overlay_range(tty, out, px, py, nx);
    for_each_range(tty, out, |tty, out, range| {
        tty_cursor(tty, out, range.px, py);
        tty.repeat_space(out, range.nx);
    });
}

/// Runs `draw` on each non-empty range of `ranges`, reading the list afresh
/// every time: `draw` may check overlays again, which reuses (and may grow)
/// the same list, and C carried on with whatever it then held.
pub(super) fn for_each_range(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    mut draw: impl FnMut(&mut Tty, &mut TtyOutputContext<'_>, VisibleRange),
) {
    let mut index = 0;
    while let Some(&range) = out
        .ranges(tty)
        .ranges
        .get(index)
    {
        if range.nx != 0 {
            draw(tty, out, range);
        }
        index += 1;
    }
}

/// Clears `nx` cells at `px`,`py` of the target region where they show.
pub(super) fn tty_clear_pane_line(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    context: &TtyCommandContext,
    py: u32,
    px: u32,
    nx: u32,
    bg: Colour,
) {
    crate::log_debug!("tty_clear_pane_line: {}, {nx} at {px},{py}", LogBytes(out.name()));
    let Some((columns, row)) = tty_clamp_line(context, px, py, nx) else {
        return;
    };
    tty_check_overlay_range(tty, out, columns.start, row, columns.length);
    for_each_range(tty, out, |tty, out, range| {
        tty_clear_line(tty, out, &context.defaults, row, range.px, range.nx, bg);
    });
}

/// Clips the `nx` by `ny` cells at `px`,`py` of the target region to the part
/// the terminal shows; `None` when none of them show.
fn tty_clamp_area(
    context: &TtyCommandContext,
    px: u32,
    py: u32,
    nx: u32,
    ny: u32,
) -> Option<(ClippedSpan, ClippedSpan)> {
    if !tty_is_visible(context, px, py, nx, ny) {
        return None;
    }
    let window_x = context.window_offset_x + px as i32;
    let window_y = context.window_offset_y + py as i32;
    let mut columns = clip_span(
        window_x >= context.visible_x as i32,
        window_x,
        context.offset_x + px as i32,
        nx,
        context.visible_x,
        context.visible_width,
    );
    if !context
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
        && window_x < 0
        && window_x + nx as i32 >= 0
    {
        // C's area clamp uses unsigned origins, unlike its signed line clamp.
        columns = ClippedSpan {
            skip: 0,
            // Wraps like C: a negative pane offset crosses this unsigned area-clamp boundary.
            start: (context.offset_x as u32)
                .wrapping_add(px)
                .wrapping_sub(context.visible_x),
            length: nx,
        };
    }
    if columns.length > nx {
        crate::fatalx!("tty_clamp_area: x too big, {} > {nx}", columns.length);
    }
    let rows = clip_span(
        window_y >= context.visible_y as i32,
        window_y,
        context.offset_y + py as i32,
        ny,
        context.visible_y,
        context.visible_height,
    );
    if rows.length > ny {
        crate::fatalx!("tty_clamp_area: y too big, {} > {ny}", rows.length);
    }
    Some((columns, rows))
}

/// Clears a terminal area with the cheapest sequence it has, or line by line.
fn tty_clear_area(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    context: &TtyCommandContext,
    area: Rect,
    bg: Colour,
) {
    let Point {
        x: px,
        y: py,
    } = area.origin;
    let Size {
        width: mut nx,
        height: mut ny,
    } = area.size;
    let overlay_checks_content = out.overlay_checks_content();
    let defaults = &context.defaults;
    crate::log_debug!("tty_clear_area: {}, {nx},{ny} at {px},{py}", LogBytes(out.name()));
    if nx == 0 || ny == 0 {
        return;
    }
    if px >= tty.width || py >= tty.height {
        return;
    }
    let right = px + nx.min(tty.width - px);
    let bottom = py + ny.min(tty.height - py);
    nx = right - px;
    ny = bottom - py;
    let (has_clear_to_end, has_rectfill, has_margins, has_region, has_scroll) = {
        let term = tty.term();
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
    if !overlay_checks_content && !tty.fake_bce(defaults, bg) {
        // Step 1: the rest of the terminal from row `py` down.
        if px == 0 && right >= tty.width && bottom >= tty.height && has_clear_to_end {
            tty_cursor(tty, out, 0, py);
            tty.put_code(out, TtyCode::TTYC_ED);
            return;
        }
        // Step 2: a rectangle filled with the background (DECFRA).
        if has_rectfill && !bg.is_default_or_terminal() {
            let sequence = format!("\x1B[32;{};{};{bottom};{right}$x", py + 1, px + 1);
            tty.put_bytes(out, sequence.as_bytes());
            return;
        }
        // Step 3: scroll the rows out of a region of full-width lines, or of
        // a region with margins.
        let full_width = px == 0 && right >= tty.width;
        let with_margins = nx > 2 && has_margins;
        if ny > 2 && (full_width || with_margins) && has_region && has_scroll {
            tty_region(tty, out, py, bottom - 1);
            if full_width {
                tty_margin_off(tty, out);
            } else {
                tty_margin(tty, out, px, right - 1);
            }
            tty.put_code_i(out, TtyCode::TTYC_INDN, ny as i32);
            return;
        }
    }
    for y in py..bottom {
        tty_clear_line(tty, out, defaults, y, px, nx, bg);
    }
}

/// Clears the part of the target area that shows on the terminal.
pub(super) fn tty_clear_pane_area(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    context: &TtyCommandContext,
    area: Rect,
    bg: Colour,
) {
    if let Some((columns, rows)) = tty_clamp_area(
        context,
        area.origin
            .x,
        area.origin
            .y,
        area.size
            .width,
        area.size
            .height,
    ) {
        let area = Rect {
            origin: Point {
                x: columns.start,
                y: rows.start,
            },
            size: Size {
                width: columns.length,
                height: rows.length,
            },
        };
        tty_clear_area(tty, out, context, area, bg);
    }
}

/// Draws line `py` of the target region where it shows.
pub(super) fn tty_draw_pane(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    context: &TtyCommandContext,
    py: u32,
) {
    let width = context
        .size()
        .width;
    crate::log_debug!("tty_draw_pane: {} {py}", LogBytes(out.name()));
    if !context
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
    {
        let (Some(x), Some(y)) = (context.terminal_x(0), context.terminal_y(py)) else {
            return;
        };
        tty_check_overlay_range(tty, out, x, y, width);
        for_each_range(tty, out, |tty, out, range| {
            let column = range.px - x;
            tty_draw_line(
                tty,
                out,
                context.drawing_screen(),
                Point {
                    x: column,
                    y: py,
                },
                range.nx,
                Point {
                    x: range.px,
                    y,
                },
                Some(context.cell_style()),
            );
        });
        return;
    }
    let Some((columns, row)) = tty_clamp_line(context, 0, py, width) else {
        return;
    };
    tty_check_overlay_range(tty, out, columns.start, row, columns.length);
    for_each_range(tty, out, |tty, out, range| {
        let column = columns.skip + range.px - columns.start;
        tty_draw_line(
            tty,
            out,
            context.drawing_screen(),
            Point {
                x: column,
                y: py,
            },
            range.nx,
            Point {
                x: range.px,
                y: row,
            },
            Some(context.cell_style()),
        );
    });
}

/// Whether no overlay covers the cell at `px`,`py` on the terminal.
pub(super) fn tty_check_overlay(tty: &mut Tty, out: &mut TtyOutputContext<'_>, px: u32, py: u32) -> bool {
    tty_check_overlay_range(tty, out, px, py, 1);
    !server_client_ranges_is_empty(out.ranges(tty))
}

/// The parts of `nx` cells at `px`,`py` on the terminal that no overlay
/// covers. The list is reused by the next check.
pub(super) fn tty_check_overlay_range(tty: &mut Tty, out: &mut TtyOutputContext<'_>, px: u32, py: u32, nx: u32) {
    out.check_ranges(
        tty,
        Point {
            x: px,
            y: py,
        },
        nx,
    );
}

/// Range-table access between output boundaries, where a redraw may expand formats or call back.
pub(crate) struct TtyClip<'a> {
    core: &'a CoreState,
    client: ClientKey,
}

impl<'a> TtyClip<'a> {
    pub(crate) fn new(core: &'a CoreState, client: ClientKey) -> Self {
        Self {
            core,
            client,
        }
    }

    pub(crate) fn prepare(&self, position: Point, width: u32) {
        self.core
            .with_registry_mut(|registry| {
                let Some(client) = registry.client_mut(self.client) else {
                    return;
                };
                if let Some(overlay) = client
                    .overlay
                    .as_deref_mut()
                    .filter(|overlay| overlay.checks_content())
                {
                    overlay.visible_ranges(position.x, position.y, width);
                } else {
                    client
                        .tty
                        .r
                        .ranges
                        .clear();
                    client
                        .tty
                        .r
                        .ranges
                        .push(VisibleRange {
                            px: position.x,
                            nx: width,
                        });
                }
            });
    }

    pub(crate) fn range(&self, index: usize) -> Option<VisibleRange> {
        self.core
            .with_registry(|registry| {
                let client = registry.client(self.client)?;
                let ranges = match client
                    .overlay
                    .as_deref()
                {
                    Some(overlay) if overlay.checks_content() => &overlay.r,
                    _ => {
                        &client
                            .tty
                            .r
                    }
                };
                ranges
                    .ranges
                    .get(index)
                    .copied()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod nested_ranges {
        use super::*;

        /// Given a reused range table, when a draw replaces and grows it, then later ranges come from the new table.
        #[test]
        fn nested_draw_reloads_the_remaining_ranges() {
            // Given
            let core = crate::app::core::test_core();
            let mut tty = Tty::new();
            tty.r
                .ranges = vec![
                VisibleRange {
                    px: 1,
                    nx: 2,
                },
                VisibleRange {
                    px: 9,
                    nx: 1,
                },
            ];
            let mut written = 0;
            let mut discarded = 0;
            let colours = [Colour::Default; ThemeColour::COUNT];
            let log = std::cell::RefCell::new(None);
            let mut out = TtyOutputContext::new(
                b"nested",
                ClientFlags::empty(),
                ClientTheme::THEME_UNKNOWN,
                &colours,
                (&mut written, &mut discarded),
                TtyOutputOptions::resolve(&core, false),
                &log,
            );
            let mut drawn = Vec::new();
            // When
            for_each_range(&mut tty, &mut out, |tty, _, range| {
                drawn.push((range.px, range.nx));
                if drawn.len() == 1 {
                    tty.r
                        .ranges = vec![
                        VisibleRange {
                            px: 0,
                            nx: 0,
                        },
                        VisibleRange {
                            px: 5,
                            nx: 3,
                        },
                        VisibleRange {
                            px: 12,
                            nx: 2,
                        },
                    ];
                }
            });
            // Then
            assert_eq!(drawn, [(1, 2), (5, 3), (12, 2)], "nested range reload changed");
        }
    }

    mod clipping_ranges {
        use super::*;

        /// Given a span exactly touching the viewport, when clipped, then both endpoints stay unchanged.
        #[test]
        fn exact_viewport_span_keeps_all_columns() {
            // Given
            let context = panned(10);
            // When
            let clipped = line(&context, 0, 2, 20);
            // Then
            assert_eq!(clipped, Some([0, 0, 20, 2]), "clipped span {clipped:?}");
        }
    }

    fn context(bigger: bool) -> TtyCommandContext {
        let mut context = TtyCommandContext::default();
        context
            .flags
            .set(TtyContextFlags::WINDOW_BIGGER, bigger);
        context.clear_with(Colour::Default);
        context
    }

    fn panned(x: i32) -> TtyCommandContext {
        let mut context = context(true);
        (context.window_offset_x, context.offset_x) = (x, x);
        (context.visible_x, context.visible_width) = (10, 20);
        context.visible_height = 24;
        context
    }

    fn line(context: &TtyCommandContext, px: u32, py: u32, nx: u32) -> Option<[u32; 4]> {
        tty_clamp_line(context, px, py, nx)
            .map(|(columns, row)| [columns.skip, columns.start, columns.length, row])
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
        let mut context = panned(10);
        assert_eq!(line(&context, 0, 0, 0), None);
        assert!(tty_clamp_area(&context, 0, 0, 10, 0).is_none());
        context.visible_width = 0;
        assert_eq!(line(&context, 0, 0, 10), None);
        assert!(tty_clamp_area(&context, 0, 0, 10, 2).is_none());
    }

    #[test]
    fn pane_margins_keep_signed_offsets_and_c_narrowing() {
        let _core = crate::terminal::tty::test_support::drawing_core();
        let mut context = context(true);
        context.offset_x = -3;
        context.visible_width = 20;
        let mut screen = Screen::default();
        screen.init(&_core, 10, 1, 0);
        context.capture_drawing_state(&screen);
        assert_eq!(pane_margin_bounds(&context), (0, 6));
        context.offset_x = 30;
        assert_eq!(pane_margin_bounds(&context), (20, 20));
    }
}
