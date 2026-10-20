use crate::emulator::screen_write::ScreenWriter;
use crate::format::box_drawing::BoxDrawing;
use crate::format::{FormatDrawInputs, format_draw};
use crate::kernel::attributes::CellAttributes;
use crate::kernel::border::BoxLines;
use crate::kernel::cell::Cell;
use crate::kernel::geometry::Point;
use crate::platform::bytes::c_string_bytes;
use crate::ui::overlay::menu::Menu;

/// Cell templates for normal rows, optional borders and the selected enabled row.
pub struct MenuDrawStyle<'a> {
    pub normal: &'a Cell,
    pub border: Option<&'a Cell>,
    pub selected: &'a Cell,
}

/// Draws a menu at the cursor, highlighting the selected enabled item.
/// Labels and the title stay borrowed from the menu; the cursor stays put.
pub fn draw_menu(
    inputs: &FormatDrawInputs<'_>,
    writer: &mut ScreenWriter<'_>,
    menu: &Menu,
    choice: Option<usize>,
    lines: BoxLines,
    styles: MenuDrawStyle<'_>,
) {
    let MenuDrawStyle {
        normal: menu_template,
        border: border_template,
        selected: choice_template,
    } = styles;
    let Point {
        x: cursor_x,
        y: cursor_y,
    } = writer
        .screen()
        .cursor();
    let border = u32::from(lines != BoxLines::BOX_LINES_NONE);
    let width = menu.content_width(lines);
    let size = menu.size(lines);
    let mut item_cell = *menu_template;

    let (title, names) = menu.drawing();
    if border != 0 {
        BoxDrawing::draw_box(inputs, writer, size.width, size.height, lines, border_template, Some(title));
    }
    for (index, name) in names.enumerate() {
        let row = cursor_y + border + index as u32;
        let Some(name) = name else {
            // A separator: a line across the box joined to both sides.
            writer.cursor_move(Some(cursor_x), Some(row), false);
            writer.hline(size.width, true, true, lines, border_template);
            continue;
        };

        // A name starting with '-' is a disabled item, never highlighted.
        let name = c_string_bytes(name);
        let disabled = name.first() == Some(&b'-');
        let chosen = choice == Some(index) && !disabled;
        let cell = if chosen { choice_template } else { &item_cell };
        writer.cursor_move(Some(cursor_x + border), Some(row), false);
        for _ in 0..width + 2 {
            writer.put_char(cell, b' ');
        }
        writer.cursor_move(Some(cursor_x + border + 1), Some(row), false);
        if disabled {
            item_cell
                .attributes
                .insert(CellAttributes::DIM);
            format_draw(inputs, writer, &item_cell, width, &name[1..], None, false);
            item_cell
                .attributes
                .remove(CellAttributes::DIM);
        } else {
            format_draw(inputs, writer, cell, width, name, None, false);
        }
    }

    writer.set_cursor(Some(cursor_x), Some(cursor_y));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulator::screen::Screen;
    use crate::emulator::test_support::screen_write::ScreenOptions;
    use crate::kernel::colour::Colour;

    mod drawing {
        use super::*;
        use crate::client::test_support::register_test_client;
        use crate::kernel::colour::AnsiColour;
        use crate::kernel::key::Key;
        use crate::ui::overlay::menu::MenuItemSpec;

        #[test]
        fn borderless_menu_omits_title_and_edges_but_keeps_padding_separator_and_styles() {
            let selected = Cell {
                background: Colour::Palette(220),
                ..Cell::default()
            };
            let border = Cell {
                background: Colour::Palette(235),
                ..crate::kernel::cell::GRID_DEFAULT_CELL
            };
            let options = ScreenOptions::install();
            let core = options.core();
            let ui = core.ui_borrow();
            let mut screen = Screen::default();
            screen.init(ui.screen_resources(), 40, 7, 0);
            {
                ui.with_writer(|borrow| {
                    let mut writer = ScreenWriter::start(borrow, &mut screen);
                    for row in 0..7 {
                        writer.cursor_move(Some(0), Some(row), false);
                        for _ in 0..40 {
                            writer.put_char(&Cell::default(), b'.');
                        }
                    }
                    let client = register_test_client(core, b"borderless-menu");
                    core.client_borrow()
                        .with_clients_mut(|clients| {
                            let tty = clients
                                .client_mut(client)
                                .unwrap()
                                .tty_mut();
                            tty.set_size(
                                crate::kernel::geometry::Size {
                                    width: 40,
                                    height: 7,
                                },
                                tty.cell_pixels(),
                            );
                        });
                    let mut menu = Menu::new(
                        core.mux_borrow()
                            .widths(),
                        b"This title must not reserve width",
                    );
                    for name in [b"one".as_slice(), b"", b"-disabled", b"four"] {
                        menu.add_item(
                            ui,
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
                    writer.cursor_move(Some(2), Some(1), false);
                    draw_menu(
                        &FormatDrawInputs {
                            style_links: core
                                .format_borrow()
                                .style_links(),
                            screen_resources: ui.screen_resources(),
                        },
                        &mut writer,
                        &menu,
                        Some(0),
                        BoxLines::BOX_LINES_NONE,
                        MenuDrawStyle {
                            normal: &Cell::default(),
                            border: Some(&border),
                            selected: &selected,
                        },
                    );
                    assert_eq!(
                        writer
                            .screen()
                            .cursor(),
                        Point {
                            x: 2,
                            y: 1
                        }
                    );
                    writer.finish();
                });
            }
            let rows: Vec<Vec<_>> = (0..7)
                .map(|y| {
                    (0..40)
                        .map(|x| {
                            screen
                                .grid()
                                .view_cell(x, y)
                        })
                        .collect()
                })
                .collect();
            assert_eq!(row_text(&rows[0], 0, 40), vec![b'.'; 40]);
            assert_eq!(row_text(&rows[1], 2, 10), b" one      ");
            assert!(
                rows[1][2..12]
                    .iter()
                    .all(|cell| cell.background == selected.background)
            );
            assert_eq!(row_text(&rows[2], 2, 10), b"          ");
            assert!(
                rows[2][2..12]
                    .iter()
                    .all(|cell| cell.background == border.background)
            );
            assert_eq!(row_text(&rows[3], 2, 10), b" disabled ");
            assert!(
                rows[3][3]
                    .attributes
                    .contains(CellAttributes::DIM)
            );
            assert_eq!(row_text(&rows[4], 2, 10), b" four     ");
            assert!(
                !rows[4][3]
                    .attributes
                    .contains(CellAttributes::DIM)
            );
            for row in &rows[1..5] {
                assert_eq!(row_text(row, 0, 2), b"..");
                assert_eq!(row_text(row, 12, 28), vec![b'.'; 28]);
            }
            assert_eq!(row_text(&rows[5], 0, 40), vec![b'.'; 40]);
        }

        /// Given enabled, separator and disabled labels, when selected, then only an enabled label highlights.
        #[test]
        fn disabled_labels_keep_their_style_and_the_cursor_stays_put() {
            // Given
            let options = ScreenOptions::install();
            let core = options.core();
            let ui = core.ui_borrow();
            let mut screen = Screen::default();
            screen.init(ui.screen_resources(), 40, 8, 0);
            {
                ui.with_writer(|borrow| {
                    let mut writer = ScreenWriter::start(borrow, &mut screen);
                    let client = register_test_client(core, b"menu");
                    core.client_borrow()
                        .with_clients_mut(|clients| {
                            let tty = clients
                                .client_mut(client)
                                .unwrap()
                                .tty_mut();
                            let mut size = tty.size();
                            size.width = 40;
                            tty.set_size(size, tty.cell_pixels());
                        });
                    let mut menu = Menu::new(
                        core.mux_borrow()
                            .widths(),
                        b"title",
                    );
                    for name in [b"one".as_slice(), b"", b"-disabled", b"four"] {
                        menu.add_item(
                            ui,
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
                    draw_menu(
                        &FormatDrawInputs {
                            style_links: core
                                .format_borrow()
                                .style_links(),
                            screen_resources: ui.screen_resources(),
                        },
                        &mut writer,
                        &menu,
                        Some(2),
                        BoxLines::BOX_LINES_DEFAULT,
                        MenuDrawStyle {
                            normal: &template,
                            border: None,
                            selected: &selected,
                        },
                    );

                    // Then
                    assert_eq!(
                        writer
                            .screen()
                            .cursor(),
                        Point {
                            x: 2,
                            y: 1
                        }
                    );
                    writer.finish();
                });
            }
            let rows: Vec<Vec<_>> = (0..8)
                .map(|y| {
                    (0..40)
                        .map(|x| {
                            screen
                                .grid()
                                .view_cell(x, y)
                        })
                        .collect()
                })
                .collect();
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
}
