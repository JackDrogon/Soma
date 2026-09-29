use super::*;

/// Copies the `width` by `height` block of `source` at `x`,`y` (a history
/// position) to the cursor, drawing each cell as it goes. The cursor is left
/// where it was.
pub unsafe fn screen_write_fast_copy(
    writer: &mut ScreenWriter<'_>,
    source: *mut Screen,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) {
    let screen = writer.screen_pointer();
    let pane = writer.pane();
    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    if width == 0 || height == 0 {
        return;
    }
    let (pane_x, pane_y) = pane_offset(pane.as_ref());

    let mut tty_context = empty_tty_context();
    let mut cell = Cell::default();
    for source_y in y..y + height {
        let source_grid = (&*source).grid();
        if source_y >= source_grid.history_size + source_grid.height {
            break;
        }
        (*screen).cursor_x = cursor_x;
        writer.init_tty_context(&mut tty_context, false, false);
        let ranges = window_visible_ranges(
            pane,
            pane_x + (*screen).cursor_x as i32,
            pane_y + (*screen).cursor_y as i32,
            width,
        );
        for source_x in x..x + width {
            let source_stored = (&*source)
                .grid()
                .line(source_y)
                .stored_cell_count();
            let target_stored = (&*screen)
                .grid()
                .line((*screen).cursor_y)
                .stored_cell_count();
            if source_x >= source_stored && (*screen).cursor_x >= target_stored {
                break;
            }
            cell = (&*source)
                .grid()
                .cell(source_x, source_y);
            if source_x
                + u32::from(
                    cell.character
                        .width(),
                )
                > x + width
            {
                break;
            }
            (*screen)
                .grid_mut()
                .view_set_cell((*screen).cursor_x, (*screen).cursor_y, &cell);
            // Wraps like C: floating pane origins can be negative relative to the window.
            if !window_position_is_visible(
                &ranges,
                (*screen)
                    .cursor_x
                    .wrapping_add_signed(pane_x),
            ) {
                break;
            }
            tty_context.cell = Some(cell);
            tty_context.flags &= TtyContextFlags::OVERLAY_SYNC | TtyContextFlags::SYNC;
            writer.dispatch(tty_cmd_cell, &mut tty_context);
            tty_context.cursor_x += 1;
            (*screen).cursor_x += 1;
        }
        (*screen).cursor_y += 1;
    }
    (*screen).cursor_x = cursor_x;
    (*screen).cursor_y = cursor_y;
}

/// Copies a `width` by `height` view of `source` to the cursor: the part
/// around its cursor, which is drawn reversed, or its top left corner.
pub unsafe fn screen_write_preview(writer: &mut ScreenWriter<'_>, source: *mut Screen, width: u32, height: u32) {
    screen_write_preview_rows(writer, source, width, Some(height));
}

/// `None` means C's short-preview height underflow: start at the top and copy
/// all source rows, rather than passing a wrapped count to the copy loop.
pub(crate) unsafe fn screen_write_preview_rows(
    writer: &mut ScreenWriter<'_>,
    source: *mut Screen,
    width: u32,
    height: Option<u32>,
) {
    let screen = writer.screen_pointer();
    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    let shows_cursor = (*source)
        .mode
        .contains(ScreenMode::CURSOR);
    let (source_width, source_height, source_history_size) = {
        let grid = (&*source).grid();
        (grid.width, grid.height, grid.history_size)
    };
    let copy_height = height.unwrap_or(source_height);

    // Keep the source cursor a third of the way into the view where the
    // source is big enough.
    let view_start = |cursor: u32, view: u32, size: u32| {
        let mut start = cursor.saturating_sub(view / 3);
        if view > size.saturating_sub(start) {
            start = size.saturating_sub(view);
        }
        start
    };
    let (x, y) = if shows_cursor {
        (
            view_start((*source).cursor_x, width, source_width),
            height.map_or(0, |rows| view_start((*source).cursor_y, rows, source_height)),
        )
    } else {
        (0, 0)
    };

    screen_write_fast_copy(writer, source, x, source_history_size + y, width, copy_height);
    if shows_cursor {
        let mut cell = (&*source)
            .grid()
            .view_cell((*source).cursor_x, (*source).cursor_y);
        cell.attributes
            .insert(CellAttributes::REVERSE);
        screen_write_set_cursor(
            writer,
            Some(cursor_x + ((*source).cursor_x - x)),
            Some(cursor_y + ((*source).cursor_y - y)),
        );
        screen_write_cell(writer, &cell);
    }
}
