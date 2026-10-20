use crate::emulator::screen_write::ScreenWriter;
use crate::format::{FormatDrawInputs, format_draw};
use crate::kernel::attributes::CellAttributes;
use crate::kernel::border::BoxLines;
use crate::kernel::cell::Cell;
use crate::kernel::geometry::Point;
use crate::platform::bytes::c_string_bytes;

/// Box drawing workflow combining emulator borders with a borrowed styled title.
pub struct BoxDrawing;

impl BoxDrawing {
    /// Draws a `width` by `height` box with an optional title, leaving the cursor in place.
    /// Port of `screen_write_box()`; both dimensions must be at least two. Title bytes remain borrowed
    /// through their first NUL, and cell/format output may re-enter the released screen.
    pub fn draw_box(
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
