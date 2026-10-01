use super::*;
/// Draws a boxed menu at the cursor, highlighting the selected enabled item.
/// Labels and the title stay borrowed from the menu; the cursor stays put.
pub fn draw_menu(
    writer: &mut ScreenWriter<'_>,
    menu: &Menu,
    choice: Option<usize>,
    lines: BoxLines,
    menu_template: &Cell,
    border_template: Option<&Cell>,
    choice_template: &Cell,
) {
    let (cursor_x, cursor_y) = (
        writer
            .screen
            .cursor_x,
        writer
            .screen
            .cursor_y,
    );
    let width = menu.width;
    let mut item_cell = *menu_template;

    let (title, names) = menu.drawing();
    screen_write_box(writer, width + 4, menu.count + 2, lines, border_template, Some(title));
    for (index, name) in names.enumerate() {
        let row = cursor_y + 1 + index as u32;
        let Some(name) = name else {
            // A separator: a line across the box joined to both sides.
            writer.cursor_move(Some(cursor_x), Some(row), false);
            screen_write_hline(writer, width + 4, 1, 1, lines, border_template);
            continue;
        };

        // A name starting with '-' is a disabled item, never highlighted.
        let name = c_string_bytes(name);
        let disabled = name.first() == Some(&b'-');
        let chosen = choice == Some(index) && !disabled;
        let cell = if chosen { choice_template } else { &item_cell };
        writer.cursor_move(Some(cursor_x + 1), Some(row), false);
        for _ in 0..width + 2 {
            writer.put_char(cell, b' ');
        }
        writer.cursor_move(Some(cursor_x + 2), Some(row), false);
        if disabled {
            item_cell
                .attributes
                .insert(CellAttributes::DIM);
            format_draw(writer, &item_cell, width, &name[1..], None, false);
            item_cell
                .attributes
                .remove(CellAttributes::DIM);
        } else {
            format_draw(writer, cell, width, name, None, false);
        }
    }

    writer.set_cursor(Some(cursor_x), Some(cursor_y));
}

/// Draws a `width` by `height` box from the cursor with `title` along its
/// top edge. The cursor stays put.
pub fn screen_write_box(
    writer: &mut ScreenWriter<'_>,
    width: u32,
    height: u32,
    lines: BoxLines,
    template: Option<&Cell>,
    title: Option<&[u8]>,
) {
    let (cursor_x, cursor_y) = (
        writer
            .screen
            .cursor_x,
        writer
            .screen
            .cursor_y,
    );
    let mut cell = border_cell(template);
    cell.attributes
        .insert(CellAttributes::CHARSET);
    cell.flags
        .insert(CellFlags::NO_PALETTE);

    // Width and height are at least 2: callers add 2 or 4 to a count, bordered
    // popups are drawn only above 2x2 and the mode-tree preview needs `sy - h > 4`.
    // Step 1: the top edge.
    screen_write_box_border_set(lines, CELL_RD, &mut cell);
    writer.write_cell(&cell);
    screen_write_box_border_set(lines, CELL_LR, &mut cell);
    for _ in 1..width - 1 {
        writer.write_cell(&cell);
    }
    screen_write_box_border_set(lines, CELL_LD, &mut cell);
    writer.write_cell(&cell);

    // Step 2: the bottom edge.
    writer.set_cursor(Some(cursor_x), Some(cursor_y + height - 1));
    screen_write_box_border_set(lines, CELL_RU, &mut cell);
    writer.write_cell(&cell);
    screen_write_box_border_set(lines, CELL_LR, &mut cell);
    for _ in 1..width - 1 {
        writer.write_cell(&cell);
    }
    screen_write_box_border_set(lines, CELL_LU, &mut cell);
    writer.write_cell(&cell);

    // Step 3: both sides.
    screen_write_box_border_set(lines, CELL_UD, &mut cell);
    let right_x = cursor_x + width - 1;
    for i in 1..height - 1 {
        let row = cursor_y + i;
        writer.set_cursor(Some(cursor_x), Some(row));
        writer.write_cell(&cell);
        writer.set_cursor(Some(right_x), Some(row));
        writer.write_cell(&cell);
    }

    if let Some(title) = title {
        cell.attributes
            .remove(CellAttributes::CHARSET);
        writer.cursor_move(Some(cursor_x + 2), Some(cursor_y), false);
        // A bordered popup may be three columns wide; C lays its right-aligned title left of the box.
        format_draw(writer, &cell, width.wrapping_sub(4), c_string_bytes(title), None, false);
    }
    writer.set_cursor(Some(cursor_x), Some(cursor_y));
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::screen_write::test_support::render;

    mod drawing {
        use super::*;
        use crate::app::server_client::Client;
        use crate::config::key_string::Key;
        use crate::terminal::colour::AnsiColour;
        use crate::ui::menu::MenuItemSpec;

        /// Given enabled, separator and disabled labels, when selected, then only an enabled label highlights.
        #[test]
        fn disabled_labels_keep_their_style_and_the_cursor_stays_put() {
            // Given
            let rows = render(40, 8, |writer| {
                let core = writer.core();
                let mut client = Box::new(Client::empty());
                client
                    .tty
                    .width = 40;
                let client = core
                    .with_registry_mut(|registry| registry.try_insert_client(client))
                    .unwrap_or_else(|_| panic!("menu test client registry is full"));
                let mut menu = Menu::new(core.utf8(), b"title");
                for name in [b"one".as_slice(), b"", b"-disabled", b"four"] {
                    menu.add_item(
                        core,
                        MenuItemSpec {
                            name,
                            key: Key::NONE,
                            command: None,
                        },
                        None,
                        client,
                        None,
                    );
                }
                let template = Cell {
                    foreground: Colour::Basic(AnsiColour::Green),
                    ..Cell::default()
                };
                let selected = Cell {
                    foreground: Colour::Basic(AnsiColour::Red),
                    ..template
                };
                writer.cursor_move(Some(2), Some(1), false);

                // When
                draw_menu(writer, &menu, Some(2), BoxLines::BOX_LINES_DEFAULT, &template, None, &selected);

                // Then
                assert_eq!(
                    (
                        writer
                            .screen
                            .cursor_x,
                        writer
                            .screen
                            .cursor_y
                    ),
                    (2, 1)
                );
            });
            assert_eq!(row_text(&rows[2], 4, 3), b"one");
            assert_eq!(row_text(&rows[4], 4, 8), b"disabled");
            assert_eq!(rows[4][4].foreground, Colour::Basic(AnsiColour::Green));
            assert!(
                rows[4][4]
                    .attributes
                    .contains(CellAttributes::DIM)
            );
            assert!(
                rows[3][4]
                    .attributes
                    .contains(CellAttributes::CHARSET),
                "separator is a box line"
            );
            assert!(
                !rows[5][4]
                    .attributes
                    .contains(CellAttributes::DIM),
                "disabled style cannot leak to the next item"
            );
        }
    }
    use std::ffi::CStr;

    fn row_text(row: &[Cell], start: usize, count: usize) -> Vec<u8> {
        let mut text = Vec::new();
        for cell in &row[start..start + count] {
            text.extend_from_slice(
                cell.character
                    .as_bytes(),
            );
        }
        text
    }

    #[test]
    fn a_title_wider_than_a_narrow_box_lands_where_c_puts_it() {
        // A box narrower than 4 hands `format_draw` an available width of
        // `width - 4`, which wraps to UINT_MAX in C. The title then starts two
        // columns in and runs past the box, and a right-aligned title wraps its
        // column to the left of the box. Debug builds used to panic here.
        let draw = |title: &'static CStr| {
            let rows = render(20, 4, |writer| {
                writer.cursor_move(Some(8), Some(0), false);
                screen_write_box(writer, 3, 3, BoxLines::BOX_LINES_DEFAULT, None, Some(title.to_bytes()));
            });
            rows[0].clone()
        };
        let default_aligned = draw(c"pop");
        assert_eq!(row_text(&default_aligned, 10, 3), b"pop");
        let right_aligned = draw(c"#[align=right]pop");
        assert_eq!(row_text(&right_aligned, 6, 3), b"pop");
    }
}
