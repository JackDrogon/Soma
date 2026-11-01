use std::fmt;

use soma_text::utf8::utf8_char::Utf8Char;

use crate::attributes::CellAttributes;
use crate::colour::colour::{AnsiColour, Colour};
use crate::link::LinkId;

bitflags::bitflags! {
    /// Cell state flags (tmux `GRID_FLAG_*`); the same bits are stored in packed grid entries.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    #[repr(transparent)]
    pub struct CellFlags: u8 {
        /// In a packed entry: the one-byte foreground is a 256-colour palette index.
        const FOREGROUND_256 = 0x1;
        /// In a packed entry: the one-byte background is a 256-colour palette index.
        const BACKGROUND_256 = 0x2;
        /// Continuation column of a wide character.
        const PADDING = 0x4;
        /// In a packed entry: the cell is stored in the line's extended entries.
        const EXTENDED = 0x8;
        /// The cell is part of the active screen selection.
        const SELECTED = 0x10;
        /// Colours bypass the pane palette.
        const NO_PALETTE = 0x20;
        /// Cell was cleared rather than written.
        const CLEARED = 0x40;
        /// Cell is an expanded tab; its data is the tab's width in spaces.
        const TAB = 0x80;
    }
}
impl CellFlags {
    /// Formats cell-state flags in capture-debug order, or `NONE` when empty.
    /// Port of `grid_cell_flags_string()`.
    pub fn names(self) -> String {
        flag_names(
            CELL_FLAG_NAMES
                .iter()
                .copied(),
            |flag| self.contains(flag),
        )
    }
}
/// One screen cell as the grid hands it out (tmux `struct grid_cell`): a
/// character with its attributes, flags, colours and hyperlink.
///
/// Cell equality is hand-written rather than derived: it ignores `CLEARED`
/// and the underline colour.
#[derive(Copy, Clone)]
pub struct Cell {
    /// Raw character bytes and display width, or the expanded spaces of a tab.
    pub character: Utf8Char,
    /// SGR and style attributes applied when drawing the character.
    pub attributes: CellAttributes,
    /// Grid storage and rendering markers, including padding and selection state.
    pub flags: CellFlags,
    /// Character colour before pane palette and default-colour resolution.
    pub foreground: Colour,
    /// Cell fill colour before pane palette and default-colour resolution.
    pub background: Colour,
    /// Colour used for underline strokes, independent of the foreground.
    pub underline_colour: Colour,
    /// Hyperlink identity in the screen's link store, or `None` for unlinked text.
    pub link: Option<LinkId>,
}
impl Cell {
    /// The all-zero cell, which C2Rust gave every uninitialised local
    /// (`struct grid_cell gc;`); callers fill it before use. Usable in `static`s,
    /// where [`Default`] is not.
    pub const ZEROED: Cell = Cell {
        character: Utf8Char::EMPTY,
        attributes: CellAttributes::empty(),
        flags: CellFlags::empty(),
        foreground: Colour::Basic(AnsiColour::Black),
        background: Colour::Basic(AnsiColour::Black),
        underline_colour: Colour::Basic(AnsiColour::Black),
        link: None,
    };

    /// Whether this cell has the same drawing state as `other`, excluding the character.
    /// Ignores `CLEARED` and underline colour. Port of `grid_cells_look_equal()`.
    pub fn looks_like(&self, other: &Cell) -> bool {
        self.foreground == other.foreground
            && self.background == other.background
            && self.attributes == other.attributes
            && self
                .flags
                .difference(CellFlags::CLEARED)
                == other
                    .flags
                    .difference(CellFlags::CLEARED)
            && self.link == other.link
    }

    /// Whether this is one plain printable byte, which a terminal can draw
    /// without redrawing the rest of its line.
    pub fn is_single_width_printable(&self) -> bool {
        let byte = self
            .character
            .first_byte();
        self.character
            .width()
            == 1
            && self
                .character
                .len()
                == 1
            && byte >= 0x20
            && byte != 0x7f
            && !self
                .flags
                .intersects(CellFlags::CLEARED | CellFlags::PADDING | CellFlags::TAB)
    }

    /// Overlays a border fill: replaces the character, merges attributes and flags,
    /// and replaces only non-default colours. The existing hyperlink is retained.
    pub fn apply_fill(&mut self, fill: &Cell) {
        self.character = fill.character;
        self.attributes
            .insert(fill.attributes);
        self.flags
            .insert(fill.flags);
        if fill.foreground != Colour::Default {
            self.foreground = fill.foreground;
        }
        if fill.background != Colour::Default {
            self.background = fill.background;
        }
        if fill.underline_colour != Colour::Default {
            self.underline_colour = fill.underline_colour;
        }
    }

    /// Makes this cell a tab `width` columns wide.
    /// Requires `width` to fit the character's inline byte capacity; clears padding
    /// but keeps other drawing state. Port of `grid_set_tab()`.
    pub fn set_tab(&mut self, width: u32) {
        self.flags
            .insert(CellFlags::TAB);
        self.flags
            .remove(CellFlags::PADDING);
        // A tab cell is `width` spaces, as many columns wide as it has bytes.
        self.character = Utf8Char::from_parts(
            &[b' '; Utf8Char::CAPACITY][..width as usize],
            u8::try_from(width).expect("tab width fits the cell capacity"),
        );
    }
}
impl fmt::Debug for Cell {
    /// Writes the character's raw bytes and drawing metadata without interpreting
    /// terminal control sequences; propagates the formatter's write errors.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Cell")
            .field(
                "character",
                &self
                    .character
                    .as_bytes(),
            )
            .field(
                "width",
                &self
                    .character
                    .width(),
            )
            .field("attributes", &self.attributes)
            .field("flags", &self.flags)
            .field("foreground", &self.foreground)
            .field("background", &self.background)
            .field("underline_colour", &self.underline_colour)
            .field("link", &self.link)
            .finish()
    }
}
/// Cell equality ignores `CLEARED` and the underline colour, matching tmux.
impl PartialEq for Cell {
    /// Compares drawing state and character bytes/width with tmux's exclusions.
    /// Port of `grid_cells_equal()`.
    fn eq(&self, other: &Self) -> bool {
        self.looks_like(other)
            && self
                .character
                .width()
                == other
                    .character
                    .width()
            && self
                .character
                .as_bytes()
                == other
                    .character
                    .as_bytes()
    }
}
impl Eq for Cell {}
impl Default for Cell {
    /// [`Cell::ZEROED`], the starting value of a cell that is filled before use.
    #[inline]
    fn default() -> Self {
        Self::ZEROED
    }
}
/// The cell a grid hands out for a column it does not store: a space in the
/// default colours.
pub const DEFAULT_CELL: Cell = Cell {
    character: Utf8Char::from_byte(b' '),
    attributes: CellAttributes::empty(),
    flags: CellFlags::empty(),
    foreground: Colour::Default,
    background: Colour::Default,
    underline_colour: Colour::Default,
    link: None,
};
/// [`DEFAULT_CELL`] as tmux's global `grid_default_cell`; nothing writes it.
pub static GRID_DEFAULT_CELL: Cell = DEFAULT_CELL;
/// The continuation column of a wide character.
pub const PADDING_CELL: Cell = Cell {
    character: Utf8Char::placeholder(b'!'),
    flags: CellFlags::PADDING,
    ..DEFAULT_CELL
};
/// A column cleared rather than written.
pub const CLEARED_CELL: Cell = Cell {
    flags: CellFlags::CLEARED,
    ..DEFAULT_CELL
};
/// The names `capture-pane -D` prints for a set of flags: those `set` in
/// `names`, comma separated, or `NONE`.
pub fn flag_names<Flag: Copy>(
    names: impl IntoIterator<Item = (Flag, &'static str)>,
    set: impl Fn(Flag) -> bool,
) -> String {
    let set_names: Vec<&str> = names
        .into_iter()
        .filter_map(|(flag, name)| set(flag).then_some(name))
        .collect();
    if set_names.is_empty() {
        "NONE".to_owned()
    } else {
        set_names.join(",")
    }
}
const CELL_FLAG_NAMES: [(CellFlags, &str); 8] = [
    (CellFlags::FOREGROUND_256, "FG256"),
    (CellFlags::BACKGROUND_256, "BG256"),
    (CellFlags::PADDING, "PADDING"),
    (CellFlags::EXTENDED, "EXTENDED"),
    (CellFlags::SELECTED, "SELECTED"),
    (CellFlags::CLEARED, "CLEARED"),
    (CellFlags::TAB, "TAB"),
    (CellFlags::NO_PALETTE, "NOPALETTE"),
];

#[cfg(test)]
mod tests {
    use soma_text::utf8::utf8_char::Utf8Char;

    use super::{Cell, CellFlags, GRID_DEFAULT_CELL};
    use crate::attributes::CellAttributes;
    use crate::colour::colour::Colour;

    #[test]
    fn default_fill_colours_do_not_replace_the_border_style() {
        let mut cell = GRID_DEFAULT_CELL;
        cell.foreground = Colour::Palette(3);
        cell.background = Colour::Palette(4);
        cell.underline_colour = Colour::Palette(5);
        let mut fill = GRID_DEFAULT_CELL;
        fill.character = Utf8Char::from_byte(b'.');
        cell.apply_fill(&fill);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"."
        );
        assert_eq!(cell.foreground, Colour::Palette(3));
        assert_eq!(cell.background, Colour::Palette(4));
        assert_eq!(cell.underline_colour, Colour::Palette(5));
    }

    #[test]
    fn flag_bits_match_tmux() {
        let tmux = [
            (CellFlags::FOREGROUND_256, 0x1),
            (CellFlags::BACKGROUND_256, 0x2),
            (CellFlags::PADDING, 0x4),
            (CellFlags::EXTENDED, 0x8),
            (CellFlags::SELECTED, 0x10),
            (CellFlags::NO_PALETTE, 0x20),
            (CellFlags::CLEARED, 0x40),
            (CellFlags::TAB, 0x80),
        ];
        for (flag, bits) in tmux {
            assert_eq!(flag.bits(), bits, "{flag:?}");
        }
    }

    /// The default cell is C's zero-filled `struct grid_cell`: no character,
    /// colour 0 everywhere, and not the grid's (space, default colour) cell.
    #[test]
    fn the_default_cell_is_the_zeroed_c_cell() {
        let cell = Cell::default();
        assert!(
            cell.character
                .is_empty()
        );
        assert_eq!(
            cell.character
                .width(),
            0
        );
        assert_eq!(cell.attributes, CellAttributes::empty());
        assert_eq!(cell.flags, CellFlags::empty());
        for colour in [cell.foreground, cell.background, cell.underline_colour] {
            assert_eq!(i32::from(colour), 0);
        }
        assert_eq!(cell.link, None);
    }
}
