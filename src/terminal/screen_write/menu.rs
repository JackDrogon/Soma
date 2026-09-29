use super::*;

/// Draws `menu` in a box at the cursor, highlighting item `choice` (if not
/// negative) with `choice_template`. The cursor stays put.
pub unsafe fn screen_write_menu(
    writer: &mut ScreenWriter<'_>,
    menu: *mut Menu,
    choice: i32,
    lines: BoxLines,
    menu_template: *const Cell,
    border_template: *const Cell,
    choice_template: *const Cell,
) {
    let screen = writer.screen_pointer();
    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    let menu_ref = &*menu;
    let width = menu_ref.width;
    let mut item_cell = *menu_template;

    screen_write_box(writer, width + 4, menu_ref.count + 2, lines, border_template, menu_ref.title);
    for i in 0..menu_ref.count {
        let row = cursor_y + 1 + i;
        let item = &*menu_ref
            .items
            .add(i as usize);
        let name = item.name;
        if name.is_null() {
            // A separator: a line across the box joined to both sides.
            screen_write_cursormove(writer, Some(cursor_x), Some(row), false);
            screen_write_hline(writer, width + 4, 1, 1, lines, border_template);
            continue;
        }

        // A name starting with '-' is a disabled item, never highlighted.
        let disabled = *name as u8 == b'-';
        let chosen = choice >= 0 && i == u32::try_from(choice).expect("nonnegative choice") && !disabled;
        let cell: *const Cell = if chosen { choice_template } else { &item_cell };
        screen_write_cursormove(writer, Some(cursor_x + 1), Some(row), false);
        for _ in 0..width + 2 {
            screen_write_putc(writer, cell, b' ');
        }
        screen_write_cursormove(writer, Some(cursor_x + 2), Some(row), false);
        let mut name_length = 0;
        while *name.add(name_length) != 0 {
            name_length += 1;
        }
        let name_bytes = std::slice::from_raw_parts(name.cast(), name_length);
        if disabled {
            item_cell
                .attributes
                .insert(CellAttributes::DIM);
            format_draw(&mut *writer, &item_cell, width, &name_bytes[1..], None, false);
            item_cell
                .attributes
                .remove(CellAttributes::DIM);
        } else {
            format_draw(&mut *writer, &*cell, width, name_bytes, None, false);
        }
    }

    screen_write_set_cursor(writer, Some(cursor_x), Some(cursor_y));
}

/// Draws a `width` by `height` box from the cursor with `title` along its
/// top edge. The cursor stays put.
pub unsafe fn screen_write_box(
    writer: &mut ScreenWriter<'_>,
    width: u32,
    height: u32,
    lines: BoxLines,
    template: *const Cell,
    title: *const c_char,
) {
    let screen = writer.screen_pointer();
    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    let mut cell = border_cell(template.as_ref());
    cell.attributes
        .insert(CellAttributes::CHARSET);
    cell.flags
        .insert(CellFlags::NO_PALETTE);

    // Width and height are at least 2: callers add 2 or 4 to a count, bordered
    // popups are drawn only above 2x2 and the mode-tree preview needs `sy - h > 4`.
    // Step 1: the top edge.
    screen_write_box_border_set(lines, CELL_RD, &mut cell);
    screen_write_cell(writer, &cell);
    screen_write_box_border_set(lines, CELL_LR, &mut cell);
    for _ in 1..width - 1 {
        screen_write_cell(writer, &cell);
    }
    screen_write_box_border_set(lines, CELL_LD, &mut cell);
    screen_write_cell(writer, &cell);

    // Step 2: the bottom edge.
    screen_write_set_cursor(writer, Some(cursor_x), Some(cursor_y + height - 1));
    screen_write_box_border_set(lines, CELL_RU, &mut cell);
    screen_write_cell(writer, &cell);
    screen_write_box_border_set(lines, CELL_LR, &mut cell);
    for _ in 1..width - 1 {
        screen_write_cell(writer, &cell);
    }
    screen_write_box_border_set(lines, CELL_LU, &mut cell);
    screen_write_cell(writer, &cell);

    // Step 3: both sides.
    screen_write_box_border_set(lines, CELL_UD, &mut cell);
    let right_x = cursor_x + width - 1;
    for i in 1..height - 1 {
        let row = cursor_y + i;
        screen_write_set_cursor(writer, Some(cursor_x), Some(row));
        screen_write_cell(writer, &cell);
        screen_write_set_cursor(writer, Some(right_x), Some(row));
        screen_write_cell(writer, &cell);
    }

    if !title.is_null() {
        cell.attributes
            .remove(CellAttributes::CHARSET);
        screen_write_cursormove(writer, Some(cursor_x + 2), Some(cursor_y), false);
        // A bordered popup may be three columns wide; C lays its right-aligned title left of the box.
        let mut title_length = 0;
        while *title.add(title_length) != 0 {
            title_length += 1;
        }
        format_draw(
            &mut *writer,
            &cell,
            width.wrapping_sub(4),
            std::slice::from_raw_parts(title.cast(), title_length),
            None,
            false,
        );
    }
    screen_write_set_cursor(writer, Some(cursor_x), Some(cursor_y));
}
