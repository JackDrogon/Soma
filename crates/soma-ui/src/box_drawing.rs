use soma_emulator::screen_write::screen_writer::ScreenWriter;
use soma_format::draw::drawing::{FormatDrawInputs, format_draw};
use soma_kernel::attributes::CellAttributes;
use soma_kernel::border::BoxLines;
use soma_kernel::cell::Cell;
use soma_kernel::geometry::Point;
use soma_text::c_string::c_string_bytes;

/// Box drawing workflow combining emulator borders with a borrowed styled title.
pub(crate) struct BoxDrawing;

impl BoxDrawing {
    /// Draws a `width` by `height` box with an optional title, leaving the cursor in place.
    /// Port of `screen_write_box()`; both dimensions must be at least two. Title bytes remain borrowed
    /// through their first NUL, and cell/format output may re-enter the released screen.
    pub(crate) fn draw_box(
        inputs: &FormatDrawInputs<'_>,
        writer: &mut ScreenWriter<'_>,
        width: u32,
        height: u32,
        lines: BoxLines,
        template: Option<&Cell>,
        title: Option<&[u8]>,
    ) {
        let Point {
            x: cursor_x,
            y: cursor_y,
        } = writer
            .screen()
            .cursor();
        let mut cell = writer.draw_box_border(width, height, lines, template);

        if let Some(title) = title {
            cell.attributes
                .remove(CellAttributes::CHARSET);
            writer.cursor_move(Some(cursor_x + 2), Some(cursor_y), false);
            // A bordered popup may be three columns wide; C lays its right-aligned title left of the box.
            format_draw(inputs, writer, &cell, width.wrapping_sub(4), c_string_bytes(title), None, false);
        }
        writer.set_cursor(Some(cursor_x), Some(cursor_y));
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::cell::{CellFlags, GRID_DEFAULT_CELL};
    use soma_kernel::colour::colour::Colour;

    use super::*;

    mod boxes {
        use soma_config::options::option_def::OptionDef;
        use soma_emulator::screen::screen::Screen;
        use soma_format::draw::drawing::FormatDrawInputs;

        use super::*;
        use crate::box_drawing::BoxDrawing;
        use crate::test_fixtures::{UiFixture, row_bytes};

        fn render(sx: u32, sy: u32, write: impl FnOnce(&UiFixture, &mut ScreenWriter<'_>)) -> Vec<Vec<Cell>> {
            let fixture = UiFixture::new();
            let globals = fixture
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"extended-keys").unwrap(), None);
            let emulator = fixture.emulator();
            let mut screen = Screen::default();
            screen.init(emulator.screen_resources(), sx, sy, 0);
            emulator.with_writer(|borrow| {
                let mut writer = ScreenWriter::start(borrow, &mut screen);
                write(&fixture, &mut writer);
                writer.finish();
            });
            let rows = (0..sy)
                .map(|y| {
                    (0..sx)
                        .map(|x| {
                            screen
                                .grid()
                                .view_cell(x, y)
                        })
                        .collect()
                })
                .collect();
            screen.free();
            rows
        }

        #[test]
        fn a_title_wider_than_a_narrow_box_lands_where_c_puts_it() {
            // A box narrower than 4 hands `format_draw` an available width of
            // `width - 4`, which wraps to UINT_MAX in C. The title then starts two
            // columns in and runs past the box, and a right-aligned title wraps its
            // column to the left of the box. Debug builds used to panic here.
            let draw = |title: &str| {
                let rows = render(20, 4, |fixture, writer| {
                    writer.cursor_move(Some(8), Some(0), false);
                    BoxDrawing::draw_box(
                        &FormatDrawInputs {
                            style_links: fixture
                                .borrow()
                                .formats()
                                .style_links(),
                            screen_resources: fixture
                                .emulator()
                                .screen_resources(),
                        },
                        writer,
                        3,
                        3,
                        BoxLines::BOX_LINES_DEFAULT,
                        None,
                        Some(title.as_bytes()),
                    );
                });
                rows[0].clone()
            };
            let default_aligned = draw("pop");
            assert_eq!(row_bytes(&default_aligned[10..13]), b"pop");
            let right_aligned = draw("#[align=right]pop");
            assert_eq!(row_bytes(&right_aligned[6..9]), b"pop");
        }

        /// Given each border style and a minimum-sized box, when drawn, then corners, sides and style match.
        #[test]
        fn all_border_styles_keep_the_interior_and_cursor() {
            // Given
            let template = Cell {
                attributes: CellAttributes::BRIGHT,
                foreground: Colour::Palette(2),
                ..Cell::default()
            };
            let cases = [
                (BoxLines::BOX_LINES_DEFAULT, ["l", "q", "k", "x", "m", "j"]),
                (BoxLines::BOX_LINES_SINGLE, ["l", "q", "k", "x", "m", "j"]),
                (BoxLines::BOX_LINES_SIMPLE, ["+", "-", "+", "|", "+", "+"]),
                (BoxLines::BOX_LINES_DOUBLE, ["╔", "═", "╗", "║", "╚", "╝"]),
                (BoxLines::BOX_LINES_HEAVY, ["┏", "━", "┓", "┃", "┗", "┛"]),
                (BoxLines::BOX_LINES_ROUNDED, ["╭", "─", "╮", "│", "╰", "╯"]),
                (BoxLines::BOX_LINES_PADDED, [" ", " ", " ", " ", " ", " "]),
            ];
            for (lines, glyphs) in cases {
                for (width, height) in [(2, 2), (6, 4)] {
                    let rows = render(10, 6, |fixture, writer| {
                        writer.cursor_move(Some(2), Some(1), false);

                        // When
                        BoxDrawing::draw_box(
                            &FormatDrawInputs {
                                style_links: fixture
                                    .borrow()
                                    .formats()
                                    .style_links(),
                                screen_resources: fixture
                                    .emulator()
                                    .screen_resources(),
                            },
                            writer,
                            width,
                            height,
                            lines,
                            Some(&template),
                            None,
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
                    });
                    for y in 0..height as usize {
                        for x in 0..width as usize {
                            let glyph = match (x, y) {
                                (0, 0) => glyphs[0],
                                (x, 0) if x == width as usize - 1 => glyphs[2],
                                (_, 0) => glyphs[1],
                                (0, y) if y == height as usize - 1 => glyphs[4],
                                (x, y) if x == width as usize - 1 && y == height as usize - 1 => glyphs[5],
                                (_, y) if y == height as usize - 1 => glyphs[1],
                                (0, _) => glyphs[3],
                                (x, _) if x == width as usize - 1 => glyphs[3],
                                _ => {
                                    assert_eq!(rows[y + 1][x + 2], GRID_DEFAULT_CELL);
                                    continue;
                                }
                            };
                            let cell = &rows[y + 1][x + 2];
                            assert_eq!(
                                cell.character
                                    .as_bytes(),
                                glyph.as_bytes()
                            );
                            assert_eq!(cell.foreground, template.foreground);
                            assert!(
                                cell.attributes
                                    .contains(CellAttributes::BRIGHT)
                            );
                            assert!(
                                cell.flags
                                    .contains(CellFlags::NO_PALETTE)
                            );
                            let charset =
                                matches!(lines, BoxLines::BOX_LINES_DEFAULT | BoxLines::BOX_LINES_SINGLE);
                            assert_eq!(
                                cell.attributes
                                    .contains(CellAttributes::CHARSET),
                                charset
                            );
                        }
                    }
                }
            }
        }
    }
}
