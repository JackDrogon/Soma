use soma_kernel::cell::{Cell, CellFlags};
use soma_kernel::colour::colour::Colour;

/// One stored column (tmux `struct grid_cell_entry`): the whole cell in five
/// bytes or, when [`CellFlags::EXTENDED`] is set, the index of its
/// [`super::line::ExtendedCell`] in the line.
#[derive(Copy, Clone, Default)]
pub struct PackedCell {
    flags: CellFlags,
    /// tmux's union of the attribute, foreground, background and character
    /// bytes with the extended-cell index, kept as the same four bytes.
    payload: [u8; 4],
}
impl PackedCell {
    const ATTRIBUTES: usize = 0;
    const FOREGROUND: usize = 1;
    pub(super) const BACKGROUND: usize = 2;
    const CHARACTER: usize = 3;
    /// A cleared column: a space in default colours (tmux `grid_cleared_entry`).
    pub(super) const CLEARED: Self = Self {
        flags: CellFlags::CLEARED,
        payload: [0, 8, 8, b' '],
    };
    /// The stored flags, including the packing markers `EXTENDED`,
    /// `FOREGROUND_256` and `BACKGROUND_256`.
    #[inline]
    pub fn flags(&self) -> CellFlags {
        self.flags
    }

    /// Borrows packing markers while a line updates this stored column.
    pub(crate) fn flags_mut(&mut self) -> &mut CellFlags {
        &mut self.flags
    }

    /// Replaces packing markers after the line has assigned the payload representation.
    pub(crate) fn set_flags(&mut self, flags: CellFlags) {
        self.flags = flags;
    }

    /// Borrows the packed payload bytes for an in-place column update.
    pub(crate) fn payload_mut(&mut self) -> &mut [u8; 4] {
        &mut self.payload
    }

    /// Whether the payload names an extended slot rather than holding a packed cell's four bytes.
    #[inline]
    pub fn is_extended(&self) -> bool {
        self.flags
            .contains(CellFlags::EXTENDED)
    }
    /// The packed attribute byte, the low byte of [`crate::kernel::attributes::CellAttributes`].
    #[inline]
    pub fn attributes(&self) -> u8 {
        self.payload[Self::ATTRIBUTES]
    }
    /// The packed foreground byte (see [`packed_colour`]).
    #[inline]
    pub fn foreground(&self) -> u8 {
        self.payload[Self::FOREGROUND]
    }
    /// The packed background byte (see [`packed_colour`]).
    #[inline]
    pub fn background(&self) -> u8 {
        self.payload[Self::BACKGROUND]
    }
    /// The one-byte character; a reference so callers can point at it.
    #[inline]
    pub fn character(&self) -> &u8 {
        &self.payload[Self::CHARACTER]
    }

    /// Whether storing this cell requires an extended slot, retaining one already allocated.
    /// Port of `grid_need_extended_cell()`; does not mutate storage.
    pub(crate) fn needs_extended_cell(&self, cell: &Cell) -> bool {
        self.is_extended()
            || cell
                .attributes
                .bits()
                > 0xff
            || cell
                .character
                .len()
                > 1
            || cell
                .character
                .width()
                > 1
            || colour_needs_extended_cell(cell.foreground)
            || colour_needs_extended_cell(cell.background)
            || cell.underline_colour != Colour::Default
            || cell
                .link
                .is_some()
            || cell
                .flags
                .contains(CellFlags::TAB)
    }

    /// Stores a cell whose character and drawing state fit in the packed payload.
    /// Removes `CLEARED` and adds palette markers for the stored colour bytes.
    /// Port of `grid_store_cell()`.
    pub(crate) fn store(&mut self, cell: &Cell, character: u8) {
        self.flags = cell
            .flags
            .difference(CellFlags::CLEARED);
        let (foreground, is_palette) = packed_colour(cell.foreground);
        self.payload[Self::FOREGROUND] = foreground;
        if is_palette {
            self.flags
                .insert(CellFlags::FOREGROUND_256);
        }
        let (background, is_palette) = packed_colour(cell.background);
        self.payload[Self::BACKGROUND] = background;
        if is_palette {
            self.flags
                .insert(CellFlags::BACKGROUND_256);
        }
        self.payload[Self::ATTRIBUTES] = cell
            .attributes
            .bits() as u8;
        self.payload[Self::CHARACTER] = character;
    }

    /// Line-local extended-slot index; meaningful only when `EXTENDED` is set.
    #[inline]
    pub(super) fn extended_index(&self) -> usize {
        u32::from_ne_bytes(self.payload) as usize
    }
    /// Stores an allocated line-local index fitting `u32`; the caller sets the `EXTENDED` flag.
    #[inline]
    pub(super) fn set_extended_index(&mut self, index: usize) {
        self.payload = (index as u32).to_ne_bytes();
    }
}
/// Whether a colour is too wide for the one-byte colour of a packed cell.
/// tmux's -1 ([`Colour::Unset`]) has the RGB and theme flag bits set, so it is
/// kept whole in an extended entry like them.
pub(super) fn colour_needs_extended_cell(colour: Colour) -> bool {
    matches!(colour, Colour::Rgb(..) | Colour::Theme(_) | Colour::Unset)
}
/// A colour as a packed cell holds it: the low byte of its C encoding, and whether
/// that byte is a palette index (`FOREGROUND_256`/`BACKGROUND_256`). Only colours
/// that do not need an extended cell survive the round trip.
pub(super) fn packed_colour(colour: Colour) -> (u8, bool) {
    match colour {
        Colour::Palette(index) => (index, true),
        other => ((i32::from(other) & 0xff) as u8, false),
    }
}
/// Reads back a packed cell's colour byte (see [`packed_colour`]).
pub(super) fn unpacked_colour(byte: u8, is_palette: bool) -> Colour {
    if is_palette {
        return Colour::Palette(byte);
    }
    // Without the palette flag the byte is a basic, default or bright colour.
    Colour::try_from(i32::from(byte)).expect("packed cells hold only one-byte colours")
}
