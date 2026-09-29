use super::*;

/// Edits `count` characters (at least one, at most to the end of the line)
/// at the cursor with `edit_grid`, then has the terminals do the same with
/// `command`.
unsafe fn screen_write_edit_characters(
    writer: &mut ScreenWriter<'_>,
    count: u32,
    background: Colour,
    edit_grid: impl FnOnce(&mut Grid, u32, u32, u32),
    command: TtyCommand,
    from: &str,
) {
    let screen = writer.screen_pointer();
    let columns = (&*screen)
        .grid()
        .width;
    if (*screen).cursor_x >= columns {
        return;
    }
    let count = count
        .max(1)
        .min(columns - (*screen).cursor_x);

    let mut tty_context = empty_tty_context();
    writer.init_tty_context(&mut tty_context, false, true);
    tty_context.background = background;
    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    edit_grid((&mut *screen).grid_mut(), cursor_x, cursor_y, count);
    screen_write_collect_flush(writer, false, from);
    tty_context.argument = TtyCommandArgument::Count(count);
    if !screen_write_should_draw_line(writer, (*screen).cursor_y) {
        return;
    }
    writer.dispatch_or_redraw(&mut tty_context, command, Redraw::Line((*screen).cursor_y));
}

/// Inserts `count` blank characters at the cursor (ICH).
pub unsafe fn screen_write_insertcharacter(writer: &mut ScreenWriter<'_>, count: u32, bg: Colour) {
    screen_write_edit_characters(
        writer,
        count,
        bg,
        |grid, x, y, count| grid.view_insert_cells(x, y, count, bg),
        tty_cmd_insertcharacter,
        "screen_write_insertcharacter",
    );
}

/// Deletes `count` characters at the cursor (DCH).
pub unsafe fn screen_write_deletecharacter(writer: &mut ScreenWriter<'_>, count: u32, bg: Colour) {
    screen_write_edit_characters(
        writer,
        count,
        bg,
        |grid, x, y, count| grid.view_delete_cells(x, y, count, bg),
        tty_cmd_deletecharacter,
        "screen_write_deletecharacter",
    );
}

/// Clears `count` characters at the cursor (ECH).
pub unsafe fn screen_write_clearcharacter(writer: &mut ScreenWriter<'_>, count: u32, bg: Colour) {
    screen_write_edit_characters(
        writer,
        count,
        bg,
        |grid, x, y, count| grid.view_clear(x, y, count, 1, bg),
        tty_cmd_clearcharacter,
        "screen_write_clearcharacter",
    );
}
/// Inserts `count` blank lines (at least one) at the cursor (IL), pushing
/// down the lines below it within the scroll region, or to the bottom of the
/// screen when the cursor is outside the region.
pub unsafe fn screen_write_insertline(writer: &mut ScreenWriter<'_>, count: u32, bg: Colour) {
    let screen = writer.screen_pointer();
    let rows = (&*screen)
        .grid()
        .height;
    let cursor_y = (*screen).cursor_y;
    let outside_region = cursor_outside_region(&*screen);
    let bottom = if outside_region {
        rows
    } else {
        (*screen)
            .scroll_lower
            .checked_add(1)
            .unwrap_or(0)
    };
    let room = bottom
        .checked_sub(cursor_y)
        .unwrap_or(0);
    let count = count
        .max(1)
        .min(room);
    if count == 0 {
        return;
    }

    let mut tty_context = empty_tty_context();
    writer.init_tty_context(&mut tty_context, true, true);
    tty_context.background = bg;
    if outside_region {
        (&mut *screen)
            .grid_mut()
            .view_insert_lines(cursor_y, count, bg);
    } else {
        (&mut *screen)
            .grid_mut()
            .view_insert_lines_region((*screen).scroll_lower, cursor_y, count, bg);
    }
    screen_write_collect_flush(writer, false, "screen_write_insertline");
    tty_context.argument = TtyCommandArgument::Count(count);
    if !screen_write_should_draw_lines(writer, cursor_y, room) {
        return;
    }
    writer.dispatch_or_redraw(&mut tty_context, tty_cmd_insertline, Redraw::Pane);
}

/// Deletes `count` lines (at least one) at the cursor (DL), pulling up the
/// lines below it within the scroll region, or from the bottom of the
/// screen when the cursor is outside the region.
pub unsafe fn screen_write_deleteline(writer: &mut ScreenWriter<'_>, count: u32, bg: Colour) {
    let screen = writer.screen_pointer();
    let rows = (&*screen)
        .grid()
        .height;
    let cursor_y = (*screen).cursor_y;
    let outside_region = cursor_outside_region(&*screen);
    let region_rows = region_rows(&*screen);
    let (room, draw_from, draw_rows) = if outside_region {
        (rows.saturating_sub(cursor_y), (*screen).scroll_upper, region_rows)
    } else {
        let below = (*screen).scroll_lower - cursor_y + 1;
        (below, cursor_y, below)
    };
    let count = count
        .max(1)
        .min(room);
    if count == 0 {
        return;
    }

    let mut tty_context = empty_tty_context();
    writer.init_tty_context(&mut tty_context, true, true);
    tty_context.background = bg;
    if outside_region {
        (&mut *screen)
            .grid_mut()
            .view_delete_lines(cursor_y, count, bg);
    } else {
        (&mut *screen)
            .grid_mut()
            .view_delete_lines_region((*screen).scroll_lower, cursor_y, count, bg);
    }
    screen_write_collect_flush(writer, false, "screen_write_deleteline");
    tty_context.argument = TtyCommandArgument::Count(count);
    if !screen_write_should_draw_lines(writer, draw_from, draw_rows) {
        return;
    }
    writer.dispatch_or_redraw(&mut tty_context, tty_cmd_deleteline, Redraw::Pane);
}
