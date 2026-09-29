use super::*;

/// Moves the cursor, clamped to the screen; `None` leaves an axis unchanged.
/// A pane's window then rechecks its offset shortly.
pub(super) unsafe fn screen_write_set_cursor(writer: &mut ScreenWriter<'_>, x: Option<u32>, y: Option<u32>) {
    let pane_pointer = writer.pane();
    let screen = &mut *writer.screen;
    if x == Some(screen.cursor_x) && y == Some(screen.cursor_y) {
        return;
    }
    if let Some(x) = x {
        let grid = screen.grid();
        let width = grid.width;
        // The direct setter stores UINT_MAX when a nonzero x is clamped on a zero-width grid.
        screen.cursor_x = if x > width {
            width
                .checked_sub(1)
                .unwrap_or(u32::MAX)
        } else {
            x
        };
    }
    if let Some(y) = y {
        let grid = screen.grid();
        let height = grid.height;
        screen.cursor_y = if height != 0 && y >= height { height - 1 } else { y };
    }
    if pane_pointer.is_null() {
        return;
    }

    let pane = &*pane_pointer;
    let window = &*pane.window();
    let model = window.model();
    let key = window
        .key
        .expect("registered window has no model key");
    let owner = DeadlineOwner::Window(key);
    if !model.is_armed(owner, DeadlineKind::WindowOffset) {
        let order = window
            .offset_deadline_order
            .expect("registered window has no offset deadline order");
        model
            .try_arm(owner, DeadlineKind::WindowOffset, order, Instant::now() + Duration::from_millis(10))
            .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    }
}

/// Turns on `mode` for the screen.
pub fn screen_write_mode_set(writer: &mut ScreenWriter<'_>, mode: ScreenMode) {
    let screen = &mut *writer.screen;
    screen
        .mode
        .insert(mode);
    crate::log_debug!("screen_write_mode_set: {}", mode);
}

/// Turns off `mode` for the screen.
pub fn screen_write_mode_clear(writer: &mut ScreenWriter<'_>, mode: ScreenMode) {
    let screen = &mut *writer.screen;
    screen
        .mode
        .remove(mode);
    crate::log_debug!("screen_write_mode_clear: {}", mode);
}

/// Moves the cursor up `count` lines (at least one), stopping at the top of
/// the scroll region when it starts inside it.
pub unsafe fn screen_write_cursorup(writer: &mut ScreenWriter<'_>, count: u32) {
    let screen = &*writer.screen;
    let grid = screen.grid();
    let (x, y) = (screen.cursor_x, screen.cursor_y);
    let room = if y < screen.scroll_upper {
        y
    } else {
        y - screen.scroll_upper
    };
    let count = count
        .max(1)
        .min(room);
    let column = if x == grid.width { x.checked_sub(1) } else { Some(x) };
    screen_write_set_cursor(writer, column, Some(y - count));
}
/// Moves the cursor down `count` lines (at least one), stopping at the
/// bottom of the scroll region when it starts inside it.
pub unsafe fn screen_write_cursordown(writer: &mut ScreenWriter<'_>, count: u32) {
    let screen = &*writer.screen;
    let grid = screen.grid();
    let (x, y) = (screen.cursor_x, screen.cursor_y);
    let room = if y > screen.scroll_lower {
        // Outside the region, a cursor at the bottom cannot move further.
        grid.height
            .saturating_sub(y.saturating_add(1))
    } else {
        screen.scroll_lower - y
    };
    let count = count
        .max(1)
        .min(room);
    if x != grid.width && count == 0 {
        return;
    }
    let column = if x == grid.width { x.checked_sub(1) } else { Some(x) };
    screen_write_set_cursor(writer, column, Some(y + count));
}
/// Moves the cursor right `count` columns (at least one), stopping at the
/// last column.
pub unsafe fn screen_write_cursorright(writer: &mut ScreenWriter<'_>, count: u32) {
    let screen = &*writer.screen;
    let grid = screen.grid();
    let (x, y) = (screen.cursor_x, screen.cursor_y);
    // A wrap-pending cursor at sx is allowed to move; the setter clamps it.
    let room = x
        .checked_add(1)
        .and_then(|next| {
            grid.width
                .checked_sub(next)
        })
        .unwrap_or(u32::MAX);
    let count = count
        .max(1)
        .min(room);
    if count == 0 {
        return;
    }
    screen_write_set_cursor(writer, Some(x + count), Some(y));
}
/// Moves the cursor left `count` columns (at least one), stopping at the
/// first column.
pub unsafe fn screen_write_cursorleft(writer: &mut ScreenWriter<'_>, count: u32) {
    let screen = writer.screen_pointer();
    let (x, y) = ((*screen).cursor_x, (*screen).cursor_y);
    let count = count
        .max(1)
        .min(x);
    if count == 0 {
        return;
    }
    screen_write_set_cursor(writer, Some(x - count), Some(y));
}
/// Moves the cursor back one column, onto the end of the line above when
/// this line continues it.
pub unsafe fn screen_write_backspace(writer: &mut ScreenWriter<'_>) {
    let screen = &*writer.screen;
    let grid = screen.grid();
    let history_size = grid.history_size;
    let width = grid.width;
    let (mut x, mut y) = (screen.cursor_x, screen.cursor_y);
    if x == 0 {
        if y == 0 {
            return;
        }
        let above = screen
            .grid()
            .line(history_size + y - 1);
        if above
            .flags
            .contains(LineFlags::WRAPPED)
        {
            y -= 1;
            let column = width.checked_sub(1);
            screen_write_set_cursor(writer, column, Some(y));
            return;
        }
    } else {
        x -= 1;
    }
    screen_write_set_cursor(writer, Some(x), Some(y));
}

/// Whether the cursor is outside the scroll region.
pub(super) fn cursor_outside_region(screen: &Screen) -> bool {
    screen.cursor_y < screen.scroll_upper || screen.cursor_y > screen.scroll_lower
}

/// Moves the cursor to `x`,`y` (`None` keeps a coordinate), clamped to the
/// screen. With `origin` set and origin mode on, `y` counts from the top of
/// the scroll region and stops at its bottom.
pub unsafe fn screen_write_cursormove(
    writer: &mut ScreenWriter<'_>,
    mut x: Option<u32>,
    mut y: Option<u32>,
    origin: bool,
) {
    let screen = writer.screen_pointer();
    let (columns, rows) = {
        let grid = (&*screen).grid();
        (grid.width, grid.height)
    };
    if origin
        && (*screen)
            .mode
            .contains(ScreenMode::ORIGIN)
    {
        if let Some(row) = y {
            y = Some(if row > (*screen).scroll_lower - (*screen).scroll_upper {
                (*screen).scroll_lower
            } else {
                row + (*screen).scroll_upper
            });
        }
    }
    if let Some(column) = x {
        if columns != 0 && column >= columns {
            x = Some(columns - 1);
        }
    }
    if let Some(row) = y {
        if rows != 0 && row >= rows {
            y = Some(rows - 1);
        }
    }
    crate::log_debug!(
        "screen_write_cursormove: from {},{} to {},{}",
        (*screen).cursor_x,
        (*screen).cursor_y,
        x.unwrap_or(u32::MAX),
        y.unwrap_or(u32::MAX)
    );
    screen_write_set_cursor(writer, x, y);
}

/// Moves the cursor to the start of its line.
pub unsafe fn screen_write_carriagereturn(writer: &mut ScreenWriter<'_>) {
    screen_write_set_cursor(writer, Some(0), None);
}
