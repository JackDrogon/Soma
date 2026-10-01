use super::*;

// Box-drawing cell types (tmux `CELL_*`), indexes into the border tables.
pub(super) const CELL_UD: i32 = 1;
pub(super) const CELL_LR: i32 = 2;
pub(super) const CELL_RD: i32 = 3;
pub(super) const CELL_LD: i32 = 4;
pub(super) const CELL_RU: i32 = 5;
pub(super) const CELL_LU: i32 = 6;
pub(super) const CELL_URD: i32 = 9;
pub(super) const CELL_ULD: i32 = 10;
/// ACS characters for each cell type, drawn with the alternate charset.
pub(super) const CELL_BORDERS: &[u8; 13] = b" xqlkmjwvtun~";
pub(super) const SIMPLE_BORDERS: &[u8; 13] = b" |-+++++++++.";
pub(super) const PADDED_BORDERS: &[u8; 13] = b"             ";

/// Sets `cell` to the `cell_type` piece of a box drawn with `lines`.
pub(super) fn screen_write_box_border_set(lines: BoxLines, cell_type: i32, cell: &mut Cell) {
    let index = cell_type as usize;
    match lines {
        BoxLines::BOX_LINES_DOUBLE => {
            cell.attributes
                .remove(CellAttributes::CHARSET);
            cell.character
                .copy_from(tty_acs_double_borders(cell_type));
        }
        BoxLines::BOX_LINES_HEAVY => {
            cell.attributes
                .remove(CellAttributes::CHARSET);
            cell.character
                .copy_from(tty_acs_heavy_borders(cell_type));
        }
        BoxLines::BOX_LINES_ROUNDED => {
            cell.attributes
                .remove(CellAttributes::CHARSET);
            cell.character
                .copy_from(tty_acs_rounded_borders(cell_type));
        }
        BoxLines::BOX_LINES_SIMPLE => {
            cell.attributes
                .remove(CellAttributes::CHARSET);
            cell.character = Utf8Char::from_byte(SIMPLE_BORDERS[index]);
        }
        BoxLines::BOX_LINES_PADDED => {
            cell.attributes
                .remove(CellAttributes::CHARSET);
            cell.character = Utf8Char::from_byte(PADDED_BORDERS[index]);
        }
        BoxLines::BOX_LINES_SINGLE | BoxLines::BOX_LINES_DEFAULT => {
            cell.attributes
                .insert(CellAttributes::CHARSET);
            cell.character = Utf8Char::from_byte(CELL_BORDERS[index]);
        }
        _ => {}
    }
}

/// The cell a line or box is drawn with: `template`, or the default cell.
pub(super) fn border_cell(template: Option<&Cell>) -> Cell {
    match template {
        Some(cell) => *cell,
        None => grid_default_cell,
    }
}

/// Draws a horizontal line `width` long from the cursor, with a tee at the
/// `left` or `right` end joining a vertical border. The cursor stays put.
pub fn screen_write_hline(
    writer: &mut ScreenWriter<'_>,
    width: u32,
    left: i32,
    right: i32,
    lines: BoxLines,
    border_template: Option<&Cell>,
) {
    let (cursor_x, cursor_y) = (
        writer
            .screen
            .cursor_x,
        writer
            .screen
            .cursor_y,
    );
    let mut cell = border_cell(border_template);
    cell.attributes
        .insert(CellAttributes::CHARSET);

    let first = if left != 0 { CELL_URD } else { CELL_LR };
    screen_write_box_border_set(lines, first, &mut cell);
    writer.write_cell(&cell);
    screen_write_box_border_set(lines, CELL_LR, &mut cell);
    // Never 0: every caller passes a menu width + 4 or a tree/client preview width,
    // which mode_tree only draws when it is non-zero (mode-tree.c box_x != 0).
    for _ in 1..width - 1 {
        writer.write_cell(&cell);
    }
    let last = if right != 0 { CELL_ULD } else { CELL_LR };
    screen_write_box_border_set(lines, last, &mut cell);
    writer.write_cell(&cell);

    writer.set_cursor(Some(cursor_x), Some(cursor_y));
}

/// Draws a vertical ACS line `height` long down from the cursor, with a tee
/// at the `top` or `bottom` end. The cursor stays put.
pub fn screen_write_vline(
    writer: &mut ScreenWriter<'_>,
    height: u32,
    top: i32,
    bottom: i32,
    template: Option<&Cell>,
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

    writer.put_char(&cell, if top != 0 { b'w' } else { b'x' });
    // Never 0: callers pass a non-zero preview height (mode-tree.c box_y != 0) or
    // `sy - i` only when `i < sy`.
    for i in 1..height - 1 {
        writer.set_cursor(Some(cursor_x), Some(cursor_y + i));
        writer.put_char(&cell, b'x');
    }
    writer.set_cursor(Some(cursor_x), Some(cursor_y + height - 1));
    writer.put_char(&cell, if bottom != 0 { b'v' } else { b'x' });

    writer.set_cursor(Some(cursor_x), Some(cursor_y));
}
