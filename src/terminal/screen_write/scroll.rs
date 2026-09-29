use super::*;

/// Lines in the scroll region.
pub(super) fn region_rows(screen: &Screen) -> u32 {
    let grid = screen.grid();
    if grid.height == 0 {
        return 0;
    }
    screen.scroll_lower - screen.scroll_upper + 1
}

/// Lines to scroll the region for a requested `count`: one when none is
/// given, and never more than the region holds.
fn scroll_count(screen: &Screen, count: u32) -> u32 {
    if count == 0 { 1 } else { count.min(region_rows(screen)) }
}

/// Moves the cursor up a line, scrolling the region down when it is at the
/// top of it (RI).
pub unsafe fn screen_write_reverseindex(writer: &mut ScreenWriter<'_>, bg: Colour) {
    let screen = writer.screen_pointer();
    if (*screen).cursor_y != (*screen).scroll_upper {
        if (*screen).cursor_y > 0 {
            screen_write_set_cursor(writer, None, Some((*screen).cursor_y - 1));
        }
        return;
    }

    (*screen)
        .grid_mut()
        .view_scroll_region_down((*screen).scroll_upper, (*screen).scroll_lower, bg);
    screen_write_collect_flush(writer, false, "screen_write_reverseindex");
    let mut tty_context = empty_tty_context();
    writer.init_tty_context(&mut tty_context, true, true);
    tty_context.background = bg;
    if !screen_write_should_draw_lines(writer, (*screen).scroll_upper, region_rows(&*screen)) {
        return;
    }
    writer.dispatch_or_redraw(&mut tty_context, tty_cmd_reverseindex, Redraw::Pane);
}

/// Sets the scroll region to lines `upper..=lower` (DECSTBM) and homes the
/// cursor. A region of fewer than two lines is ignored.
pub unsafe fn screen_write_scrollregion(writer: &mut ScreenWriter<'_>, upper: u32, lower: u32) {
    let screen = writer.screen_pointer();
    let grid = (*screen).grid();
    let Some(last_row) = grid
        .height
        .checked_sub(1)
    else {
        return;
    };
    let (upper, lower) = (upper.min(last_row), lower.min(last_row));
    if upper >= lower {
        return;
    }
    screen_write_collect_flush(writer, false, "screen_write_scrollregion");
    screen_write_set_cursor(writer, Some(0), Some(0));
    (*screen).scroll_upper = upper;
    (*screen).scroll_lower = lower;
}

/// Moves the cursor down a line, scrolling the region up when it is at the
/// bottom of it; `wrapped` marks the line as continuing into the next.
/// Scrolls are collected and sent together.
pub unsafe fn screen_write_linefeed(writer: &mut ScreenWriter<'_>, wrapped: i32, bg: Colour) {
    let screen = writer.screen_pointer();
    let cursor_y = (*screen).cursor_y;
    let (line_index, rows) = {
        let grid = (&*screen).grid();
        (grid.history_size + cursor_y, grid.height)
    };
    if wrapped != 0 {
        (&mut *screen)
            .grid_mut()
            .line_mut(line_index)
            .flags
            .insert(LineFlags::WRAPPED);
    }
    crate::log_debug!(
        "screen_write_linefeed: at {},{} (region {}-{})",
        (*screen).cursor_x,
        (*screen).cursor_y,
        (*screen).scroll_upper,
        (*screen).scroll_lower
    );

    // Collected scrolls share one background; send them before changing it.
    if bg
        != writer
            .state
            .background
    {
        screen_write_collect_flush(writer, true, "screen_write_linefeed");
        writer
            .state
            .background = bg;
    }
    if cursor_y != (*screen).scroll_lower {
        if cursor_y < rows.saturating_sub(1) {
            screen_write_set_cursor(writer, None, Some(cursor_y + 1));
        }
        return;
    }
    (&mut *screen)
        .grid_mut()
        .view_scroll_region_up((*screen).scroll_upper, (*screen).scroll_lower, bg);
    screen_write_collect_scroll(writer, bg);
    writer
        .state
        .scrolled += 1;
}

/// Scrolls the region up `count` lines (at least one, at most the region)
/// (SU); the scrolls are collected and sent together.
pub unsafe fn screen_write_scrollup(writer: &mut ScreenWriter<'_>, count: u32, bg: Colour) {
    let screen = writer.screen_pointer();
    let count = scroll_count(&*screen, count);
    if bg
        != writer
            .state
            .background
    {
        screen_write_collect_flush(writer, true, "screen_write_scrollup");
        writer
            .state
            .background = bg;
    }
    for _ in 0..count {
        (*screen)
            .grid_mut()
            .view_scroll_region_up((*screen).scroll_upper, (*screen).scroll_lower, bg);
        screen_write_collect_scroll(writer, bg);
    }
    writer
        .state
        .scrolled += count;
}

/// Scrolls the region down `count` lines (at least one, at most the region)
/// (SD).
pub unsafe fn screen_write_scrolldown(writer: &mut ScreenWriter<'_>, count: u32, bg: Colour) {
    let screen = writer.screen_pointer();
    let mut tty_context = empty_tty_context();
    writer.init_tty_context(&mut tty_context, true, true);
    tty_context.background = bg;
    let count = scroll_count(&*screen, count);
    for _ in 0..count {
        (*screen)
            .grid_mut()
            .view_scroll_region_down((*screen).scroll_upper, (*screen).scroll_lower, bg);
    }
    screen_write_collect_flush(writer, false, "screen_write_scrolldown");
    tty_context.argument = TtyCommandArgument::Count(count);
    if !screen_write_should_draw_lines(writer, (*screen).scroll_upper, region_rows(&*screen)) {
        return;
    }
    writer.dispatch_or_redraw(&mut tty_context, tty_cmd_scrolldown, Redraw::Pane);
}
