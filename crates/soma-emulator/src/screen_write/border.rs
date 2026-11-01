use std::ops::Index;

use soma_kernel::attributes::CellAttributes;
use soma_kernel::border::{BoxLines, PaneBorderLines};
use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};
use soma_text::utf8::utf8_char::Utf8Char;

/// Border junctions shared by box drawing, pane previews and screen redraw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderCellType {
    /// A straight segment joining the cells above and below.
    Vertical,
    /// A straight segment joining the cells to the left and right.
    Horizontal,
    /// A top-left corner joining the cells below and to the right.
    DownRight,
    /// A top-right corner joining the cells below and to the left.
    DownLeft,
    /// A bottom-left corner joining the cells above and to the right.
    UpRight,
    /// A bottom-right corner joining the cells above and to the left.
    UpLeft,
    /// A horizontal segment with an additional branch downward.
    DownTee,
    /// A horizontal segment with an additional branch upward.
    UpTee,
    /// A vertical segment with an additional branch to the right.
    RightTee,
    /// A vertical segment with an additional branch to the left.
    LeftTee,
    /// A junction joining cells in all four directions.
    Cross,
    /// No border junction; the selected style supplies its background fill marker.
    None,
}

/// Owned glyph table indexed only by `BorderCellType`, including its no-junction fill marker.
/// Entries follow the enum order, not tmux's C cell numbers.
struct BorderTable<T>([T; 12]);

impl<T> Index<BorderCellType> for BorderTable<T> {
    type Output = T;

    fn index(&self, kind: BorderCellType) -> &T {
        &self.0[kind as usize]
    }
}

const ACS_BORDERS: BorderTable<u8> = BorderTable(*b"xqlkmjwvtun~");
const ASCII_BORDERS: BorderTable<u8> = BorderTable(*b"|-+++++++++.");
static DOUBLE_BORDERS: BorderTable<Utf8Char> = BorderTable([
    Utf8Char::from_parts(b"\xE2\x95\x91", 1),
    Utf8Char::from_parts(b"\xE2\x95\x90", 1),
    Utf8Char::from_parts(b"\xE2\x95\x94", 1),
    Utf8Char::from_parts(b"\xE2\x95\x97", 1),
    Utf8Char::from_parts(b"\xE2\x95\x9A", 1),
    Utf8Char::from_parts(b"\xE2\x95\x9D", 1),
    Utf8Char::from_parts(b"\xE2\x95\xA6", 1),
    Utf8Char::from_parts(b"\xE2\x95\xA9", 1),
    Utf8Char::from_parts(b"\xE2\x95\xA0", 1),
    Utf8Char::from_parts(b"\xE2\x95\xA3", 1),
    Utf8Char::from_parts(b"\xE2\x95\xAC", 1),
    Utf8Char::from_parts(b"\xC2\xB7", 1),
]);
static HEAVY_BORDERS: BorderTable<Utf8Char> = BorderTable([
    Utf8Char::from_parts(b"\xE2\x94\x83", 1),
    Utf8Char::from_parts(b"\xE2\x94\x81", 1),
    Utf8Char::from_parts(b"\xE2\x94\x8F", 1),
    Utf8Char::from_parts(b"\xE2\x94\x93", 1),
    Utf8Char::from_parts(b"\xE2\x94\x97", 1),
    Utf8Char::from_parts(b"\xE2\x94\x9B", 1),
    Utf8Char::from_parts(b"\xE2\x94\xB3", 1),
    Utf8Char::from_parts(b"\xE2\x94\xBB", 1),
    Utf8Char::from_parts(b"\xE2\x94\xA3", 1),
    Utf8Char::from_parts(b"\xE2\x94\xAB", 1),
    Utf8Char::from_parts(b"\xE2\x95\x8B", 1),
    Utf8Char::from_parts(b"\xC2\xB7", 1),
]);
static ROUNDED_BORDERS: BorderTable<Utf8Char> = BorderTable([
    Utf8Char::from_parts(b"\xE2\x94\x82", 1),
    Utf8Char::from_parts(b"\xE2\x94\x80", 1),
    Utf8Char::from_parts(b"\xE2\x95\xAD", 1),
    Utf8Char::from_parts(b"\xE2\x95\xAE", 1),
    Utf8Char::from_parts(b"\xE2\x95\xB0", 1),
    Utf8Char::from_parts(b"\xE2\x95\xAF", 1),
    Utf8Char::from_parts(b"\xE2\x94\xB3", 1),
    Utf8Char::from_parts(b"\xE2\x94\xBB", 1),
    Utf8Char::from_parts(b"\xE2\x94\x9C", 1),
    Utf8Char::from_parts(b"\xE2\x94\xA4", 1),
    Utf8Char::from_parts(b"\xE2\x95\x8B", 1),
    Utf8Char::from_parts(b"\xC2\xB7", 1),
]);

impl BorderCellType {
    /// The single-line ACS character; the caller selects the alternate charset.
    pub fn single(self) -> Utf8Char {
        Utf8Char::from_byte(ACS_BORDERS[self])
    }

    /// Applies a box style without changing the template's other attributes.
    pub(crate) fn set_box_cell(self, lines: BoxLines, cell: &mut Cell) {
        let character = match lines {
            BoxLines::BOX_LINES_DOUBLE => DOUBLE_BORDERS[self],
            BoxLines::BOX_LINES_HEAVY => HEAVY_BORDERS[self],
            BoxLines::BOX_LINES_ROUNDED => ROUNDED_BORDERS[self],
            BoxLines::BOX_LINES_SIMPLE => Utf8Char::from_byte(ASCII_BORDERS[self]),
            BoxLines::BOX_LINES_PADDED => Utf8Char::from_byte(b' '),
            BoxLines::BOX_LINES_SINGLE | BoxLines::BOX_LINES_DEFAULT => self.single(),
            _ => return,
        };
        let charset = matches!(lines, BoxLines::BOX_LINES_SINGLE | BoxLines::BOX_LINES_DEFAULT);
        cell.attributes
            .set(CellAttributes::CHARSET, charset);
        cell.character = character;
    }

    /// Applies a pane style, preserving numbered borders and the no-pane fill marker.
    pub fn set_pane_cell(self, lines: PaneBorderLines, pane_index: Option<u32>, cell: &mut Cell) {
        cell.attributes
            .remove(CellAttributes::CHARSET);
        cell.character = match lines {
            PaneBorderLines::PANE_LINES_NUMBER if self == Self::None => {
                cell.attributes
                    .insert(CellAttributes::CHARSET);
                self.single()
            }
            PaneBorderLines::PANE_LINES_NUMBER => {
                let character = match pane_index {
                    Some(index) => b'0' + (index % 10) as u8,
                    None => b'*',
                };
                Utf8Char::from_byte(character)
            }
            PaneBorderLines::PANE_LINES_DOUBLE => DOUBLE_BORDERS[self],
            PaneBorderLines::PANE_LINES_HEAVY => HEAVY_BORDERS[self],
            PaneBorderLines::PANE_LINES_ROUNDED => ROUNDED_BORDERS[self],
            PaneBorderLines::PANE_LINES_SIMPLE => Utf8Char::from_byte(ASCII_BORDERS[self]),
            PaneBorderLines::PANE_LINES_NONE | PaneBorderLines::PANE_LINES_SPACES => Utf8Char::from_byte(b' '),
            _ => {
                cell.attributes
                    .insert(CellAttributes::CHARSET);
                self.single()
            }
        };
    }
}

/// The cell a line or box is drawn with: `template`, or the default cell.
pub(super) fn border_cell(template: Option<&Cell>) -> Cell {
    match template {
        Some(cell) => *cell,
        None => GRID_DEFAULT_CELL,
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::cell::CellFlags;
    use soma_kernel::colour::colour::Colour;

    use super::*;

    #[test]
    fn unknown_styles_leave_the_border_cell_unchanged() {
        let template = Cell {
            character: Utf8Char::from_byte(b'!'),
            attributes: CellAttributes::BRIGHT | CellAttributes::CHARSET,
            ..GRID_DEFAULT_CELL
        };
        let mut cell = template;
        BorderCellType::DownRight.set_box_cell(BoxLines::from_option(99), &mut cell);
        assert_eq!(cell, template);
    }

    mod box_cells {
        use super::*;

        /// Given every box style and junction, when applied, then bytes, width and unrelated style stay fixed.
        #[test]
        fn every_style_preserves_each_junction_and_template() {
            // Given
            let template = Cell {
                attributes: CellAttributes::BRIGHT | CellAttributes::CHARSET,
                foreground: Colour::Palette(2),
                background: Colour::Palette(3),
                flags: CellFlags::NO_PALETTE,
                ..GRID_DEFAULT_CELL
            };
            let styles = [
                (BoxLines::BOX_LINES_DEFAULT, "xqlkmjwvtun~", true),
                (BoxLines::BOX_LINES_SINGLE, "xqlkmjwvtun~", true),
                (BoxLines::BOX_LINES_SIMPLE, "|-+++++++++.", false),
                (BoxLines::BOX_LINES_DOUBLE, "║═╔╗╚╝╦╩╠╣╬·", false),
                (BoxLines::BOX_LINES_HEAVY, "┃━┏┓┗┛┳┻┣┫╋·", false),
                (BoxLines::BOX_LINES_ROUNDED, "│─╭╮╰╯┳┻├┤╋·", false),
                (BoxLines::BOX_LINES_PADDED, "            ", false),
            ];
            let kinds = [
                BorderCellType::Vertical,
                BorderCellType::Horizontal,
                BorderCellType::DownRight,
                BorderCellType::DownLeft,
                BorderCellType::UpRight,
                BorderCellType::UpLeft,
                BorderCellType::DownTee,
                BorderCellType::UpTee,
                BorderCellType::RightTee,
                BorderCellType::LeftTee,
                BorderCellType::Cross,
                BorderCellType::None,
            ];
            for (lines, glyphs, charset) in styles {
                for (kind, glyph) in kinds
                    .into_iter()
                    .zip(glyphs.chars())
                {
                    let mut cell = template;
                    // When
                    kind.set_box_cell(lines, &mut cell);
                    // Then
                    let mut bytes = [0; 4];
                    let mut expected = template;
                    expected.character = Utf8Char::from_parts(
                        glyph
                            .encode_utf8(&mut bytes)
                            .as_bytes(),
                        1,
                    );
                    expected
                        .attributes
                        .set(CellAttributes::CHARSET, charset);
                    assert_eq!(cell, expected, "style {lines:?}, junction {kind:?}");
                }
            }
        }

        /// Given no box lines or an unknown style, when applied, then the existing cell is untouched.
        #[test]
        fn absent_and_unknown_styles_leave_the_cell_unchanged() {
            // Given
            let template = Cell {
                character: Utf8Char::from_byte(b'!'),
                attributes: CellAttributes::BRIGHT | CellAttributes::CHARSET,
                ..GRID_DEFAULT_CELL
            };
            for lines in [BoxLines::BOX_LINES_NONE, BoxLines::from_option(99)] {
                let mut cell = template;
                // When
                BorderCellType::DownRight.set_box_cell(lines, &mut cell);
                // Then
                assert_eq!(cell, template, "style {lines:?}");
            }
        }
    }
}
