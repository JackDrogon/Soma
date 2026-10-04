use crate::app::core::CoreState;
use crate::config::options::OptionView;
use crate::format::FormatTree;
use crate::platform::bytes::c_string_bytes;
use std::{ffi::CString, mem, rc::Rc};

use smallvec::{SmallVec, smallvec};

use crate::terminal::attributes::ATTRIBUTE_NAMES;
use crate::terminal::colour::{AnsiColour, Colour};
use crate::terminal::hyperlinks::{Hyperlinks, LinkId};
pub use crate::terminal::screen::Screen;
use crate::terminal::utf8::{Utf8Char, Utf8State, utf8_build_one};

#[path = "grid_view.rs"]
mod view;

bitflags::bitflags! {
    /// Character attributes of a cell (tmux `GRID_ATTR_*`), set by SGR sequences and styles.
    ///
    /// The bit values are tmux's; packed grid entries store them as raw integers.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    #[repr(transparent)]
    pub struct CellAttributes: u16 {
        const BRIGHT = 0x1;
        const DIM = 0x2;
        const UNDERSCORE = 0x4;
        const BLINK = 0x8;
        const REVERSE = 0x10;
        const HIDDEN = 0x20;
        const ITALICS = 0x40;
        /// Draw with the terminal's alternative character set.
        const CHARSET = 0x80;
        const STRIKETHROUGH = 0x100;
        const DOUBLE_UNDERSCORE = 0x200;
        const CURLY_UNDERSCORE = 0x400;
        const DOTTED_UNDERSCORE = 0x800;
        const DASHED_UNDERSCORE = 0x1000;
        const OVERLINE = 0x2000;
        /// Style-only marker (`noattr`): a selection style keeps only the
        /// source cell's `CHARSET` instead of merging all its attributes.
        const NO_ATTRIBUTES = 0x4000;
    }
}
impl CellAttributes {
    /// Every underline style; SGR 4 variants replace each other.
    pub const ALL_UNDERSCORES: Self = Self::UNDERSCORE
        .union(Self::DOUBLE_UNDERSCORE)
        .union(Self::CURLY_UNDERSCORE)
        .union(Self::DOTTED_UNDERSCORE)
        .union(Self::DASHED_UNDERSCORE);

    pub fn names(self) -> String {
        let names = ATTRIBUTE_NAMES
            .iter()
            .map(|&(_, attribute, name)| (attribute, name));
        flag_names(names, |attribute| self.contains(attribute))
    }
}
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
    pub fn names(self) -> String {
        flag_names(
            CELL_FLAG_NAMES
                .iter()
                .copied(),
            |flag| self.contains(flag),
        )
    }
}
bitflags::bitflags! {
    /// Controls how [`Grid::string_cells`] renders cells for capture and search.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    #[repr(transparent)]
    pub(crate) struct GridStringFlags: u8 {
        const WITH_SEQUENCES = 0x1;
        const ESCAPE_SEQUENCES = 0x2;
        const TRIM_SPACES = 0x4;
        const EMPTY_CELLS = 0x10;
    }
}
/// One screen cell as the grid hands it out (tmux `struct grid_cell`): a
/// character with its attributes, flags, colours and hyperlink.
///
/// Cell equality is hand-written rather than derived: it ignores `CLEARED`
/// and the underline colour.
#[derive(Copy, Clone)]
pub struct Cell {
    pub character: Utf8Char,
    pub attributes: CellAttributes,
    pub flags: CellFlags,
    pub foreground: Colour,
    pub background: Colour,
    pub underline_colour: Colour,
    pub link: Option<LinkId>,
}
impl std::fmt::Debug for Cell {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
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
impl Cell {
    /// Resets this to the default cell, then adds the colours and attributes of the named style option.
    pub(crate) fn apply_style(
        &mut self,
        options: OptionView<'_>,
        name: &[u8],
        formats: Option<&mut FormatTree>,
    ) {
        *self = GRID_DEFAULT_CELL;
        crate::terminal::style::style_add(self, options, name, formats);
    }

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

    /// Makes this cell a tab `width` columns wide.
    pub fn set_tab(&mut self, width: u32) {
        self.flags
            .insert(CellFlags::TAB);
        self.flags
            .remove(CellFlags::PADDING);
        // A tab cell is `width` spaces, as many columns wide as it has bytes.
        self.character =
            Utf8Char::from_parts(&[b' '; Utf8Char::CAPACITY][..width as usize], u8::try_from(width).unwrap());
    }

    /// Whether this is one plain printable byte, which a terminal can draw
    /// without redrawing the rest of its line.
    pub(crate) fn is_single_width_printable(&self) -> bool {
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
}
/// Cell equality ignores `CLEARED` and the underline colour, matching tmux.
impl PartialEq for Cell {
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
bitflags::bitflags! {
    /// Whether a grid keeps lines that scroll off the top (tmux `GRID_HISTORY`).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    #[repr(transparent)]
    pub struct GridFlags: u32 {
        /// Scroll lines into history.
        const HISTORY = 0x1;
    }
}
/// A pane's lines (tmux `struct grid`): `history_size` history lines, oldest
/// first, then the `height` visible ones.
#[derive(Clone)]
pub struct Grid {
    utf8: Rc<Utf8State>,
    flags: GridFlags,
    width: u32,
    height: u32,
    history_scrolled: u32,
    history_size: u32,
    history_limit: u32,
    scroll_added: u32,
    scroll_collected: u32,
    scroll_generation: u32,
    /// History first; lines beyond `history_size + height` stay allocated but empty after trimming.
    lines: Vec<Line>,
}
impl Grid {
    pub(crate) fn new(utf8: Rc<Utf8State>, width: u32, height: u32, history_limit: u32) -> Self {
        Self {
            utf8,
            width,
            height,
            flags: if history_limit != 0 {
                GridFlags::HISTORY
            } else {
                GridFlags::empty()
            },
            history_limit,
            lines: vec![Line::default(); height as usize],
            history_scrolled: 0,
            history_size: 0,
            scroll_added: 0,
            scroll_collected: 0,
            scroll_generation: 0,
        }
    }

    /// The role-local character registry shared by copied lines and drawing snapshots.
    pub(crate) fn utf8(&self) -> &Rc<Utf8State> {
        &self.utf8
    }

    pub(crate) fn width(&self) -> u32 {
        self.width
    }

    /// Visible rows; history lines sit above them.
    pub(crate) fn height(&self) -> u32 {
        self.height
    }

    pub(crate) fn history_size(&self) -> u32 {
        self.history_size
    }

    pub(crate) fn history_limit(&self) -> u32 {
        self.history_limit
    }

    /// History lines that arrived by scrolling the visible area, as opposed to clearing it.
    pub(crate) fn history_scrolled(&self) -> u32 {
        self.history_scrolled
    }

    pub(crate) fn scroll_added(&self) -> u32 {
        self.scroll_added
    }

    pub(crate) fn scroll_collected(&self) -> u32 {
        self.scroll_collected
    }

    pub(crate) fn scroll_generation(&self) -> u32 {
        self.scroll_generation
    }

    pub(crate) fn grid_flags(&self) -> GridFlags {
        self.flags
    }

    pub(crate) fn insert_grid_flags(&mut self, flags: GridFlags) {
        self.flags
            .insert(flags);
    }

    pub(crate) fn remove_grid_flags(&mut self, flags: GridFlags) {
        self.flags
            .remove(flags);
    }

    /// The `history-limit` change path; the caller collects the excess history afterwards.
    pub(crate) fn set_history_limit(&mut self, limit: u32) {
        self.history_limit = limit;
    }

    /// A screen resize sets the new width before reflowing its lines (C `screen_resize_cursor`).
    pub(crate) fn set_width(&mut self, width: u32) {
        self.width = width;
    }

    /// Copy mode installs the shape of the grid it mirrors after duplicating its lines.
    pub(crate) fn set_height(&mut self, height: u32) {
        self.height = height;
    }

    pub(crate) fn set_history_size(&mut self, history_size: u32) {
        self.history_size = history_size;
    }

    pub(crate) fn set_history_scrolled(&mut self, history_scrolled: u32) {
        self.history_scrolled = history_scrolled;
    }

    /// Blanks one visible cell while preserving its background colour.
    pub(crate) fn clear_cell_keeping_background(&mut self, x: u32, y: u32) {
        let mut cell = GRID_DEFAULT_CELL;
        cell.background = self
            .view_cell(x, y)
            .background;
        self.view_set_cell(x, y, &cell);
    }

    /// Line `y`, counting from the oldest history line.
    #[inline]
    pub fn line(&self, y: u32) -> &Line {
        &self.lines[y as usize]
    }
    #[inline]
    pub fn line_mut(&mut self, y: u32) -> &mut Line {
        &mut self.lines[y as usize]
    }

    /// tmux's consistency check, which only does anything in its debug builds.
    pub(crate) fn check_is_clear(&self) {}
}
/// One grid line (tmux `struct grid_line`): its stored cells, the extended
/// cells they refer to, and per-line state.
#[derive(Clone, Default)]
pub struct Line {
    /// One entry per stored column; the length is tmux's `cellsize`.
    cells: Vec<PackedCell>,
    /// Cells too wide for a [`PackedCell`], found by
    /// [`PackedCell::extended_index`]; the length is tmux's `extdsize`.
    extended: Vec<ExtendedCell>,
    /// Columns up to the last one written (tmux `cellused`).
    used: u16,
    time: u32,
    marks: Osc133Marks,
    flags: LineFlags,
}
impl Line {
    /// Per-line state, including wrapping and shell-integration markers.
    pub fn flags(&self) -> LineFlags {
        self.flags
    }
    /// Adds markers without discarding unrelated line state.
    pub fn insert_flags(&mut self, flags: LineFlags) {
        self.flags
            .insert(flags);
    }
    /// Removes only the requested markers, retaining all other line state.
    pub fn remove_flags(&mut self, flags: LineFlags) {
        self.flags
            .remove(flags);
    }
    /// The columns and exit status associated with shell-integration markers.
    pub fn marks(&self) -> Osc133Marks {
        self.marks
    }
    /// Restore shell-integration metadata after a line clear replaces its storage.
    pub(crate) fn restore_shell_marks(&mut self, flags: LineFlags, marks: Osc133Marks) {
        self.flags
            .insert(flags);
        self.marks = marks;
    }
    /// A new prompt clears the previous command's marks, but retains line flags.
    pub(crate) fn start_prompt(&mut self, column: u16) {
        self.marks = Osc133Marks {
            prompt_column: column,
            ..Osc133Marks::default()
        };
        self.flags
            .insert(LineFlags::START_PROMPT);
    }
    /// A continuation prompt changes its column without clearing other marks.
    pub(crate) fn mark_prompt(&mut self, column: u16, secondary: bool) {
        self.flags
            .insert(if secondary {
                LineFlags::SECOND_PROMPT
            } else {
                LineFlags::START_PROMPT
            });
        self.marks
            .prompt_column = column;
    }
    pub(crate) fn start_command(&mut self, column: u16) {
        self.flags
            .insert(LineFlags::START_COMMAND);
        self.marks
            .command_column = column;
    }
    pub(crate) fn start_output(&mut self, column: u16) {
        self.flags
            .insert(LineFlags::START_OUTPUT);
        self.marks
            .output_start_column = column;
    }
    pub(crate) fn end_output(&mut self, column: u16, status: u8) {
        self.flags
            .insert(LineFlags::END_OUTPUT);
        self.marks
            .output_end_column = column;
        self.marks
            .exit_status = status;
    }
    /// Columns up to the last one written (tmux `cellused`).
    #[inline]
    pub fn used_cell_count(&self) -> u32 {
        u32::from(self.used)
    }
    /// Columns stored, written or not (tmux `cellsize`).
    #[inline]
    pub fn stored_cell_count(&self) -> u32 {
        self.cells
            .len() as u32
    }
    /// Cells kept whole in extended storage (tmux `extdsize`).
    #[inline]
    pub fn extended_cell_count(&self) -> u32 {
        self.extended
            .len() as u32
    }
    /// The stored cell at column `x`, which must be below
    /// [`Self::stored_cell_count`].
    #[inline]
    pub fn packed_cell(&self, x: u32) -> &PackedCell {
        &self.cells[x as usize]
    }

    /// Whether column `x` already holds `cell`, using the packed-cell fast
    /// path so the terminal can skip drawing it again.
    pub(crate) fn holds_cell(&self, x: u32, cell: &Cell) -> bool {
        if x >= self.stored_cell_count() {
            return cell == &GRID_DEFAULT_CELL;
        }
        let stored = self.packed_cell(x);
        // The packed entry holds the low byte of the C colour encoding.
        stored
            .flags()
            .bits()
            & CellFlags::EXTENDED.bits()
            == 0
            && cell
                .flags
                .bits()
                == stored
                    .flags()
                    .bits()
            && cell
                .attributes
                .bits()
                == stored.attributes() as u16
            && i32::from(cell.foreground) == stored.foreground() as i32
            && i32::from(cell.background) == stored.background() as i32
            && cell
                .character
                .width()
                == 1
            && cell
                .character
                .len()
                == 1
            && *stored.character()
                == cell
                    .character
                    .first_byte()
    }
    /// The character of an extended `cell` as a `PackedUtf8Char`, or its width for a
    /// tab cell.
    #[inline]
    pub fn extended_character(&self, cell: &PackedCell) -> PackedUtf8Char {
        self.extended[cell.extended_index()].character
    }
    /// Keeps only the first `count` columns, all counted as used, as reflow
    /// does when it moves the rest of a line elsewhere.
    fn truncate_to_used(&mut self, count: u32) {
        self.used = truncated_used_count(count);
        self.cells
            .truncate(usize::from(self.used));
    }
}
/// tmux's cellused is a u16 and discards the high bits.
fn truncated_used_count(count: u32) -> u16 {
    count as u16
}
/// Bytes per line that the `history_bytes` and `history_all_bytes` formats
/// count: tmux's `sizeof(struct grid_line)` on the baseline platform, kept so
/// the formats print what tmux prints whatever [`Line`] occupies.
pub const HISTORY_LINE_BYTES: usize = 40;
/// Bytes per stored cell for the same formats: tmux's packed
/// `sizeof(struct grid_cell_entry)`.
pub const HISTORY_CELL_BYTES: usize = 5;
/// Bytes per extended cell for the same formats: tmux's packed
/// `sizeof(struct grid_extd_entry)`.
pub const HISTORY_EXTENDED_CELL_BYTES: usize = 23;
bitflags::bitflags! {
    /// Per-line state (tmux `GRID_LINE_*`).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    #[repr(transparent)]
    pub struct LineFlags: u16 {
        /// The line continues onto the next.
        const WRAPPED = 0x1;
        /// A cell on the line is stored in extended entries.
        const EXTENDED = 0x2;
        /// Emptied by reflow; skipped when joining lines.
        const DEAD = 0x4;
        const START_PROMPT = 0x8;
        const SECOND_PROMPT = 0x10;
        const START_COMMAND = 0x20;
        const START_OUTPUT = 0x40;
        const END_OUTPUT = 0x80;
        /// A cell on the line has a hyperlink.
        const HYPERLINK = 0x100;
    }
}
impl LineFlags {
    /// Shell-integration marks (tmux `GRID_LINE_OSC133_FLAGS`).
    pub const OSC133: Self = Self::START_PROMPT
        .union(Self::SECOND_PROMPT)
        .union(Self::START_COMMAND)
        .union(Self::START_OUTPUT)
        .union(Self::END_OUTPUT);

    pub fn names(self) -> String {
        flag_names(
            LINE_FLAG_NAMES
                .iter()
                .copied(),
            |flag| self.contains(flag),
        )
    }
}
/// A line's OSC 133 shell-integration marks: the columns where the prompt,
/// command and output start and end, and the command's exit status.
#[derive(Copy, Clone, Default)]
pub struct Osc133Marks {
    pub prompt_column: u16,
    pub command_column: u16,
    pub output_start_column: u16,
    pub output_end_column: u16,
    pub exit_status: u8,
}
/// A cell kept whole because it does not fit a [`PackedCell`] (tmux
/// `struct grid_extd_entry`).
#[derive(Copy, Clone, Default)]
struct ExtendedCell {
    /// The character as a `PackedUtf8Char`, or the width of a tab cell.
    character: PackedUtf8Char,
    attributes: CellAttributes,
    flags: CellFlags,
    foreground: Colour,
    background: Colour,
    underline_colour: Colour,
    link: Option<LinkId>,
}
pub type PackedUtf8Char = u32;
/// One stored column (tmux `struct grid_cell_entry`): the whole cell in five
/// bytes or, when [`CellFlags::EXTENDED`] is set, the index of its
/// [`ExtendedCell`] in the line.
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
    const BACKGROUND: usize = 2;
    const CHARACTER: usize = 3;
    /// A cleared column: a space in default colours (tmux `grid_cleared_entry`).
    const CLEARED: Self = Self {
        flags: CellFlags::CLEARED,
        payload: [0, 8, 8, b' '],
    };
    /// The stored flags, including the packing markers `EXTENDED`,
    /// `FOREGROUND_256` and `BACKGROUND_256`.
    #[inline]
    pub fn flags(&self) -> CellFlags {
        self.flags
    }
    #[inline]
    pub fn is_extended(&self) -> bool {
        self.flags
            .contains(CellFlags::EXTENDED)
    }
    /// The packed attribute byte, the low byte of [`CellAttributes`].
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
    #[inline]
    fn extended_index(&self) -> usize {
        u32::from_ne_bytes(self.payload) as usize
    }
    #[inline]
    fn set_extended_index(&mut self, index: usize) {
        self.payload = (index as u32).to_ne_bytes();
    }

    /// Stores a cell whose character and drawing state fit in the packed payload.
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

    /// Whether storing this cell requires an extended slot, retaining one already allocated.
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
}
/// The cell a grid hands out for a column it does not store: a space in the
/// default colours.
const DEFAULT_CELL: Cell = Cell {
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
const PADDING_CELL: Cell = Cell {
    character: Utf8Char::placeholder(b'!'),
    flags: CellFlags::PADDING,
    ..DEFAULT_CELL
};
/// A column cleared rather than written.
const CLEARED_CELL: Cell = Cell {
    flags: CellFlags::CLEARED,
    ..DEFAULT_CELL
};
/// Whether a colour is too wide for the one-byte colour of a packed cell.
/// tmux's -1 ([`Colour::Unset`]) has the RGB and theme flag bits set, so it is
/// kept whole in an extended entry like them.
fn colour_needs_extended_cell(colour: Colour) -> bool {
    matches!(colour, Colour::Rgb(..) | Colour::Theme(_) | Colour::Unset)
}
/// A colour as a packed cell holds it: the low byte of its C encoding, and whether
/// that byte is a palette index (`FOREGROUND_256`/`BACKGROUND_256`). Only colours
/// that do not need an extended cell survive the round trip.
fn packed_colour(colour: Colour) -> (u8, bool) {
    match colour {
        Colour::Palette(index) => (index, true),
        other => ((i32::from(other) & 0xff) as u8, false),
    }
}
/// Reads back a packed cell's colour byte (see [`packed_colour`]).
fn unpacked_colour(byte: u8, is_palette: bool) -> Colour {
    if is_palette {
        return Colour::Palette(byte);
    }
    // Without the palette flag the byte is a basic, default or bright colour.
    Colour::try_from(i32::from(byte)).expect("packed cells hold only one-byte colours")
}
impl Line {
    /// Gives column `x` a new extended cell for the caller to fill.
    fn new_extended_cell(&mut self, x: usize, flags: CellFlags) {
        self.extended
            .push(ExtendedCell::default());
        let entry = &mut self.cells[x];
        entry.set_extended_index(
            self.extended
                .len()
                - 1,
        );
        entry.flags = flags.union(CellFlags::EXTENDED);
    }
    /// Stores `cell` whole in the extended cell of column `x`, which gets one
    /// if it has none, and returns it for the caller to adjust.
    fn store_extended_cell(&mut self, utf8: &Utf8State, x: usize, cell: &Cell) -> &mut ExtendedCell {
        let flags = cell
            .flags
            .difference(CellFlags::CLEARED);
        let link = cell.link;
        if !self.cells[x].is_extended() {
            self.new_extended_cell(x, flags);
        } else if self.cells[x].extended_index()
            >= self
                .extended
                .len()
        {
            crate::fatalx!("offset too big");
        }
        self.flags
            .insert(LineFlags::EXTENDED);
        if link.is_some() {
            self.flags
                .insert(LineFlags::HYPERLINK);
        }
        let character = if cell
            .flags
            .contains(CellFlags::TAB)
        {
            PackedUtf8Char::from(
                cell.character
                    .width(),
            )
        } else {
            utf8.pack_or_blank(&cell.character)
                .1
        };
        let index = self.cells[x].extended_index();
        let extended = &mut self.extended[index];
        *extended = ExtendedCell {
            character,
            attributes: cell.attributes,
            flags,
            foreground: cell.foreground,
            background: cell.background,
            underline_colour: cell.underline_colour,
            link,
        };
        extended
    }
    /// Clears column `x` to a space in `background`. The column keeps its
    /// extended cell for reuse unless it was `moved`: then another column now
    /// refers to that cell.
    fn clear_cell(&mut self, utf8: &Utf8State, x: usize, background: Colour, moved: bool) {
        let old_index = self.cells[x].extended_index();
        let had_extended = self.cells[x].is_extended();
        self.cells[x] = PackedCell::CLEARED;
        if !moved
            && had_extended
            && old_index
                < self
                    .extended
                    .len()
        {
            self.cells[x]
                .flags
                .insert(CellFlags::EXTENDED);
            self.cells[x].set_extended_index(old_index);
            let extended = self.store_extended_cell(utf8, x, &CLEARED_CELL);
            if background != Colour::Default {
                extended.background = background;
            }
        } else if background != Colour::Default {
            if colour_needs_extended_cell(background) {
                self.new_extended_cell(x, self.cells[x].flags);
                self.store_extended_cell(utf8, x, &CLEARED_CELL)
                    .background = background;
            } else {
                let (byte, is_palette) = packed_colour(background);
                let entry = &mut self.cells[x];
                if is_palette {
                    entry
                        .flags
                        .insert(CellFlags::BACKGROUND_256);
                }
                entry.payload[PackedCell::BACKGROUND] = byte;
            }
        }
    }
    /// Counts columns up to `end` as used.
    fn extend_used(&mut self, end: u32) {
        if end > self.used_cell_count() {
            self.used = truncated_used_count(end);
        }
    }
    /// The cell at column `x`: the default cell past the stored columns.
    pub(crate) fn cell_at(&self, utf8: &Utf8State, x: u32) -> Cell {
        if x >= self.stored_cell_count() {
            return DEFAULT_CELL;
        }
        let entry = self.cells[x as usize];
        if !entry.is_extended() {
            let flags = entry.flags();
            return Cell {
                character: Utf8Char::from_byte(*entry.character()),
                attributes: CellAttributes::from_bits_retain(u16::from(entry.attributes())),
                flags: flags.difference(CellFlags::FOREGROUND_256 | CellFlags::BACKGROUND_256),
                foreground: unpacked_colour(entry.foreground(), flags.contains(CellFlags::FOREGROUND_256)),
                background: unpacked_colour(entry.background(), flags.contains(CellFlags::BACKGROUND_256)),
                underline_colour: Colour::Default,
                link: None,
            };
        }
        let Some(extended) = self
            .extended
            .get(entry.extended_index())
        else {
            return DEFAULT_CELL;
        };
        let mut cell = Cell {
            character: Utf8Char::EMPTY,
            attributes: extended.attributes,
            flags: extended.flags,
            foreground: extended.foreground,
            background: extended.background,
            underline_colour: extended.underline_colour,
            link: extended.link,
        };
        if cell
            .flags
            .contains(CellFlags::TAB)
        {
            cell.set_tab(extended.character);
        } else {
            cell.character = utf8.unpack(extended.character);
        }
        cell
    }
    /// Stamps the line with the current time: seconds since the server
    /// started, plus one so that zero can mean no time.
    fn set_time(&mut self, core: &CoreState) {
        let (now, started) = (
            core.server_state()
                .current_time(),
            core.start_time()
                .as_second(),
        );
        self.time = if now == 0 { 0 } else { (now - started + 1) as u32 };
    }

    /// When this line was last written to the bottom of history, or zero if it
    /// never was.
    pub(crate) fn time_seconds(&self, core: &CoreState) -> i64 {
        if self.time == 0 {
            return 0;
        }
        let started = core
            .start_time()
            .as_second();
        started + i64::from(self.time) - 1
    }
}
impl Line {
    /// Drops unreferenced extended cells before this line enters history, keeping column order.
    fn compact_extended_cells(&mut self) {
        if self
            .extended
            .is_empty()
        {
            return;
        }
        let mut compacted = Vec::new();
        for entry in &mut self.cells {
            if entry.is_extended() {
                compacted.push(self.extended[entry.extended_index()]);
                entry.set_extended_index(compacted.len() - 1);
            }
        }
        self.extended = compacted;
    }
}
impl Grid {
    /// The grid row holding visible screen row `y`.
    fn view_row(&self, y: u32) -> u32 {
        // A cursor row from screen_write can be UINT_MAX; C adds history modulo u32.
        self.history_size
            .wrapping_add(y)
    }

    /// Whether line `y` is in use; tmux logs `caller` for one that is not.
    fn has_line(&self, caller: &str, y: u32) -> bool {
        if y >= self.history_size + self.height {
            crate::log_debug!("{caller}: y out of range: {y}");
            return false;
        }
        true
    }
    /// Line `y`, or `None` when it is not in use.
    pub(crate) fn peek_line(&self, y: u32) -> Option<&Line> {
        self.has_line("grid_peek_line", y)
            .then(|| self.line(y))
    }
    /// Sets the number of lines stored; lines it adds are empty.
    pub(crate) fn set_line_count(&mut self, count: u32) {
        self.lines
            .resize_with(count as usize, Line::default);
    }
    /// Makes line `y` store at least `width` columns, clearing the new ones to
    /// `background`. As in tmux, growth is rounded up to a quarter, half or
    /// all of the grid width so that a line written a column at a time is not
    /// reallocated for every column.
    fn expand_line(&mut self, y: u32, width: u32, background: Colour) {
        let stored = self
            .line(y)
            .stored_cell_count();
        if width <= stored {
            return;
        }
        let width = if width < self.width / 4 {
            self.width / 4
        } else if width < self.width / 2 {
            self.width / 2
        } else {
            width.max(self.width)
        };
        let line = &mut self.lines[y as usize];
        line.cells
            .resize(width as usize, PackedCell::default());
        for x in stored..width {
            line.clear_cell(&self.utf8, x as usize, background, false);
        }
    }
    /// Empties line `y`, filling it with `background` unless that is the
    /// default.
    pub(crate) fn empty_line(&mut self, y: u32, background: Colour) {
        *self.line_mut(y) = Line::default();
        if !background.is_default_or_terminal() {
            self.expand_line(y, self.width, background);
        }
    }
    /// The cell at column `x` of line `y`: the default cell for a line out of
    /// range or a column past the stored ones.
    pub(crate) fn cell(&self, x: u32, y: u32) -> Cell {
        if !self.has_line("grid_get_cell", y) {
            return DEFAULT_CELL;
        }
        self.line(y)
            .cell_at(&self.utf8, x)
    }
    pub(crate) fn set_cell(&mut self, x: u32, y: u32, cell: &Cell) {
        if !self.has_line("grid_set_cell", y) {
            return;
        }
        let end = x + 1;
        self.expand_line(y, end, Colour::Default);
        let line = &mut self.lines[y as usize];
        line.extend_used(end);
        let column = x as usize;
        if line.cells[column].needs_extended_cell(cell) {
            line.store_extended_cell(&self.utf8, column, cell);
        } else {
            line.cells[column].store(
                cell,
                cell.character
                    .first_byte(),
            );
        }
    }
    pub(crate) fn set_padding(&mut self, x: u32, y: u32, background: Colour) {
        let padding = Cell {
            background,
            ..PADDING_CELL
        };
        self.set_cell(x, y, &padding);
    }
    /// Frees the `count` oldest lines and moves the others up, leaving
    /// `count` empty lines at the end of the `hsize + sy` in use; the counters
    /// are the caller's.
    pub(crate) fn trim_history(&mut self, count: u32) {
        let in_use = (self.history_size + self.height) as usize;
        let lines = &mut self.lines[..in_use];
        lines[..count as usize].fill_with(Line::default);
        lines.rotate_left(count as usize);
    }
    pub(crate) fn collect_history(&mut self, all: bool) {
        if self.history_size == 0 || self.history_size < self.history_limit {
            return;
        }
        let count = if all {
            self.history_size - self.history_limit
        } else {
            self.history_limit / 10
        };
        let count = count.clamp(1, self.history_size);
        self.trim_history(count);
        self.history_size -= count;
        // Wraps like C: copy mode diffs this counter with wrapping subtraction.
        self.scroll_collected = self
            .scroll_collected
            .wrapping_add(count);
        self.history_scrolled = self
            .history_scrolled
            .min(self.history_size);
    }
    /// Removes the `count` newest history lines, the last ones in use.
    pub(crate) fn remove_history(&mut self, count: u32) {
        if count > self.history_size {
            return;
        }
        let start = self.history_size + self.height - count;
        for y in start..start + count {
            *self.line_mut(y) = Line::default();
        }
        self.history_size -= count;
    }
    /// Removes every history line and resets the scroll generation.
    pub(crate) fn clear_history(&mut self) {
        self.trim_history(self.history_size);
        self.history_scrolled = 0;
        self.history_size = 0;
        // Wraps like C: the generation is a sequence number.
        self.scroll_generation = self
            .scroll_generation
            .wrapping_add(1);
        self.set_line_count(self.height);
    }
    pub(crate) fn clear_lines(&mut self, first: u32, count: u32, background: Colour) {
        if count == 0 || self.height == 0 && self.history_size == 0 {
            return;
        }
        // C validates the wrapped last row even when its forward loop is empty;
        // in that case it still unmarks the line immediately before `first`.
        // Wraps like C: a wrapped last row still undergoes validation before the empty forward loop.
        let end = first.wrapping_add(count);
        let Some(last) = end.checked_sub(1) else {
            return;
        };
        if !self.has_line("grid_clear_lines", first) || !self.has_line("grid_clear_lines", last) {
            return;
        }
        for y in first..end {
            self.empty_line(y, background);
        }
        if first != 0 {
            self.line_mut(first - 1)
                .remove_flags(LineFlags::WRAPPED);
        }
    }
    /// Moves `count` columns of line `y` from `source` to `destination`,
    /// clearing the columns left behind to `background`.
    pub(crate) fn move_cells(&mut self, destination: u32, source: u32, y: u32, count: u32, background: Colour) {
        if count == 0 || source == destination {
            return;
        }
        if !self.has_line("grid_move_cells", y) {
            return;
        }
        let (Some(source_end), Some(destination_end)) =
            (source.checked_add(count), destination.checked_add(count))
        else {
            return;
        };
        self.expand_line(y, source_end, Colour::Default);
        self.expand_line(y, destination_end, Colour::Default);
        let line = &mut self.lines[y as usize];
        line.cells
            .copy_within(source as usize..source_end as usize, destination as usize);
        line.extend_used(destination_end);
        let moved_to = destination..destination_end;
        for x in source..source_end {
            if !moved_to.contains(&x) {
                line.clear_cell(&self.utf8, x as usize, background, true);
            }
        }
    }
}
impl Grid {
    /// Whether both grids have the same size and the same visible cells.
    pub(crate) fn has_same_cells(&self, other: &Self) -> bool {
        if self.width != other.width || self.height != other.height {
            return false;
        }
        for y in 0..self.height {
            let stored = self
                .line(y)
                .stored_cell_count();
            if stored
                != other
                    .line(y)
                    .stored_cell_count()
            {
                return false;
            }
            for x in 0..stored {
                if self.cell(x, y) != other.cell(x, y) {
                    return false;
                }
            }
        }
        true
    }

    /// Moves the top visible line into history, adding an empty line of `background` at the bottom.
    pub(crate) fn scroll_history(&mut self, core: &CoreState, background: Colour) {
        let new_line = self.history_size + self.height;
        self.set_line_count(new_line + 1);
        self.empty_line(new_line, background);
        self.history_scrolled += 1;
        let history = self.history_size;
        let history_line = self.line_mut(history);
        history_line.compact_extended_cells();
        history_line.set_time(core);
        self.history_size += 1;
        // Wraps like C: copy mode diffs this counter with wrapping subtraction.
        self.scroll_added = self
            .scroll_added
            .wrapping_add(1);
    }

    /// Moves the top line of `upper..=lower` into history and the rest of the region up.
    pub(crate) fn scroll_history_region(
        &mut self,
        core: &CoreState,
        upper: u32,
        lower: u32,
        background: Colour,
    ) {
        let new_line = self.history_size + self.height;
        self.set_line_count(new_line + 1);
        let history = self.history_size as usize;
        let lines = &mut self.lines;
        // Open a history slot at `hsize` by moving the visible lines down one; the
        // new last line comes round into the slot.
        lines[history..=new_line as usize].rotate_right(1);
        let (upper, lower) = (upper + 1, lower + 1);
        // The region's top line becomes history and the rest of the region moves up,
        // leaving its bottom line to be emptied.
        let history_line = mem::take(&mut lines[upper as usize]);
        lines[upper as usize..=lower as usize].rotate_left(1);
        lines[history] = history_line;
        lines[history].set_time(core);
        self.empty_line(lower, background);
        self.history_scrolled += 1;
        self.history_size += 1;
        // Wraps like C: copy mode diffs this counter with wrapping subtraction.
        self.scroll_added = self
            .scroll_added
            .wrapping_add(1);
    }
    /// Writes the one-column characters of `text` from (`x`, `y`) in `cell`'s style.
    pub(crate) fn set_cells(&mut self, x: u32, y: u32, cell: &Cell, text: &[u8]) {
        if !self.has_line("grid_set_cells", y) {
            return;
        }
        // C truncates size_t to u_int for its end coordinate.
        let Some(end) = u32::try_from(text.len())
            .ok()
            .and_then(|length| x.checked_add(length))
        else {
            return;
        };
        self.expand_line(y, end, Colour::Default);
        let line = &mut self.lines[y as usize];
        line.extend_used(end);
        for (x, &byte) in (x as usize..).zip(text) {
            if line.cells[x].needs_extended_cell(cell) {
                line.store_extended_cell(&self.utf8, x, cell)
                    .character = utf8_build_one(byte);
            } else {
                line.cells[x].store(cell, byte);
            }
        }
    }

    /// Clears the `width` by `height` area at (`x`, `y`) to `background`.
    pub(crate) fn clear(&mut self, x: u32, y: u32, width: u32, height: u32, background: Colour) {
        if width == 0 || height == 0 {
            return;
        }
        if x == 0 && width == self.width {
            self.clear_lines(y, height, background);
            return;
        }
        let Some(end) = y.checked_add(height) else {
            return;
        };
        if !self.has_line("grid_clear", y) || !self.has_line("grid_clear", end - 1) {
            return;
        }
        for y in y..end {
            let stored = self
                .line(y)
                .stored_cell_count()
                .min(self.width);
            let mut count = width;
            // Columns past the stored ones already read as the default background.
            if background.is_default_or_terminal() {
                if x > stored {
                    continue;
                }
                let Some(requested_end) = x.checked_add(width) else {
                    // C's wrapped end is before `px`, so its clear loop is empty.
                    continue;
                };
                if requested_end > stored {
                    count = stored - x;
                }
            }
            let Some(clear_end) = x.checked_add(count) else {
                continue;
            };
            self.expand_line(y, clear_end, Colour::Default);
            let line = &mut self.lines[y as usize];
            for x in x..clear_end {
                line.clear_cell(&self.utf8, x as usize, background, false);
            }
        }
    }
    /// Moves `ny` lines from `py` to `dy`; source lines not overwritten are emptied to `bg`.
    pub(crate) fn move_lines(&mut self, dy: u32, py: u32, ny: u32, bg: Colour) {
        if ny == 0 || py == dy {
            return;
        }
        let (Some(source_end), Some(destination_end)) = (py.checked_add(ny), dy.checked_add(ny)) else {
            return;
        };
        for y in [py, source_end - 1, dy, destination_end - 1] {
            if !self.has_line("grid_move_lines", y) {
                return;
            }
        }
        let moved_to = dy..destination_end;
        if dy != 0 {
            self.line_mut(dy - 1)
                .remove_flags(LineFlags::WRAPPED);
        }
        // Move each line in `memmove` order (forwards when moving up), so a source
        // is taken before an overlapping move overwrites it; sources outside the
        // destination are left empty for the loop below.
        let lines = &mut self.lines;
        let (destination, source, count) = (dy as usize, py as usize, ny as usize);
        if destination < source {
            for i in 0..count {
                lines[destination + i] = mem::take(&mut lines[source + i]);
            }
        } else {
            for i in (0..count).rev() {
                lines[destination + i] = mem::take(&mut lines[source + i]);
            }
        }
        for y in py..source_end {
            if !moved_to.contains(&y) {
                self.empty_line(y, bg);
            }
        }
        if py != 0 && !moved_to.contains(&py) {
            self.line_mut(py - 1)
                .remove_flags(LineFlags::WRAPPED);
        }
    }
}
/// SGR parameters for one colour of a cell; at most five (`38;2;r;g;b`).
type SgrParameters = SmallVec<[i32; 5]>;
/// The SGR parameters selecting `colour` as the foreground (`base` 30) or the
/// background (`base` 40).
fn colour_sgr_parameters(colour: Colour, base: i32) -> SgrParameters {
    match colour {
        Colour::Theme(theme) => smallvec![
            base + theme
                .terminal_colour()
                .index() as i32
        ],
        Colour::Palette(index) => smallvec![base + 8, 5, index.into()],
        Colour::Rgb(red, green, blue) => {
            smallvec![base + 8, 2, red.into(), green.into(), blue.into()]
        }
        Colour::Basic(ansi) => smallvec![base + i32::from(ansi.index())],
        // tmux tests the theme flag first, which -1 has set; its index past the
        // theme table then falls back to the default colour.
        Colour::Default | Colour::Unset => smallvec![base + 9],
        Colour::Bright(ansi) => smallvec![base + 60 + i32::from(ansi.index())],
        Colour::Terminal => SmallVec::new(),
    }
}
/// The SGR parameters selecting `colour` as the underline colour; nothing for
/// the default or a basic colour.
fn underline_sgr_parameters(colour: Colour) -> SgrParameters {
    match colour {
        // As for the foreground: tmux prints -1 as the default underline colour.
        Colour::Unset => smallvec![59],
        Colour::Theme(theme) => smallvec![
            58,
            5,
            theme
                .terminal_colour()
                .index() as i32
        ],
        Colour::Palette(index) => smallvec![58, 5, index.into()],
        Colour::Rgb(red, green, blue) => smallvec![58, 2, red.into(), green.into(), blue.into()],
        Colour::Default | Colour::Terminal | Colour::Basic(_) | Colour::Bright(_) => SmallVec::new(),
    }
}
/// tmux assembles each cell's escape sequences in a buffer of this size: a
/// hyperlink must fit it and anything longer is cut short.
const CODE_BUFFER_SIZE: usize = 8192;
/// The attributes `capture-pane -e` prints and their SGR parameters, in
/// tmux's order.
const SGR_ATTRIBUTES: [(CellAttributes, i32); 13] = [
    (CellAttributes::BRIGHT, 1),
    (CellAttributes::DIM, 2),
    (CellAttributes::ITALICS, 3),
    (CellAttributes::UNDERSCORE, 4),
    (CellAttributes::BLINK, 5),
    (CellAttributes::REVERSE, 7),
    (CellAttributes::HIDDEN, 8),
    (CellAttributes::STRIKETHROUGH, 9),
    (CellAttributes::DOUBLE_UNDERSCORE, 42),
    (CellAttributes::CURLY_UNDERSCORE, 43),
    (CellAttributes::DOTTED_UNDERSCORE, 44),
    (CellAttributes::DASHED_UNDERSCORE, 45),
    (CellAttributes::OVERLINE, 53),
];
/// The control sequence introducer, spelled out for `capture-pane -C`.
fn csi(escape: bool) -> &'static [u8] {
    if escape { b"\\033[" } else { b"\x1b[" }
}
fn push_decimal(code: &mut Vec<u8>, number: i32) {
    code.extend_from_slice(
        number
            .to_string()
            .as_bytes(),
    );
}
/// Appends the SGR sequence for colour parameters `new`, unless the terminal
/// already has them: `old` is unchanged, or an attribute reset (`reset`)
/// has just restored the default colour.
fn push_colour_code(code: &mut Vec<u8>, reset: bool, new: &[i32], old: &[i32], escape: bool) {
    let Some(&first) = new.first() else {
        return;
    };
    if (!reset && new == old) || (reset && (first == 49 || first == 39)) {
        return;
    }
    code.extend_from_slice(csi(escape));
    for (i, &parameter) in new
        .iter()
        .enumerate()
    {
        if i != 0 {
            code.push(b';');
        }
        push_decimal(code, parameter);
    }
    code.push(b'm');
}
/// Appends an OSC 8 hyperlink to `uri`, or the end of one when `uri` is
/// empty. Returns false, appending nothing, for a link too long for tmux's
/// code buffer.
fn push_hyperlink(code: &mut Vec<u8>, id: &[u8], uri: &[u8], escape: bool) -> bool {
    if uri.len() + id.len() + 17 >= CODE_BUFFER_SIZE {
        return false;
    }
    code.extend_from_slice(if escape { b"\\033]8;" } else { b"\x1b]8;" });
    if !id.is_empty() {
        code.extend_from_slice(b"id=");
        code.extend_from_slice(id);
    }
    code.push(b';');
    code.extend_from_slice(uri);
    code.extend_from_slice(if escape { b"\\033\\\\" } else { b"\x1b\\" });
    true
}
/// The escape sequences taking the terminal from cell `last` to `cell`:
/// attributes, colours, the line-drawing charset and, when `screen` has
/// hyperlinks, the link. `has_link` tracks whether a link is open.
fn escape_sequences_between(
    last: &Cell,
    cell: &Cell,
    escape: bool,
    screen: Option<&Screen>,
    has_link: &mut bool,
) -> Vec<u8> {
    let attributes = cell.attributes;
    let mut last_attributes = last.attributes;

    // Step 1: attribute parameters. Removing any attribute, or the underline
    // colour, needs a reset (0), after which every attribute is set afresh.
    let mut parameters: Vec<i32> = Vec::new();
    let attribute_removed = SGR_ATTRIBUTES
        .iter()
        .any(|&(mask, _)| !attributes.contains(mask) && last_attributes.contains(mask));
    let underline_colour_removed =
        last.underline_colour != Colour::Default && cell.underline_colour == Colour::Default;
    if attribute_removed || underline_colour_removed {
        parameters.push(0);
        last_attributes &= CellAttributes::CHARSET;
    }
    for &(mask, parameter) in &SGR_ATTRIBUTES {
        if attributes.contains(mask) && !last_attributes.contains(mask) {
            parameters.push(parameter);
        }
    }
    let mut code = Vec::new();
    if !parameters.is_empty() {
        code.extend_from_slice(csi(escape));
        for (i, &parameter) in parameters
            .iter()
            .enumerate()
        {
            if i != 0 {
                code.push(b';');
            }
            // tmux writes two-digit parameters as sub-parameters: 42 is `4:2`.
            if parameter < 10 {
                push_decimal(&mut code, parameter);
            } else {
                push_decimal(&mut code, parameter / 10);
                code.push(b':');
                push_decimal(&mut code, parameter % 10);
            }
        }
        code.push(b'm');
    }

    // Step 2: colours, each only when it changed.
    let reset = parameters.first() == Some(&0);
    push_colour_code(
        &mut code,
        reset,
        &colour_sgr_parameters(cell.foreground, 30),
        &colour_sgr_parameters(last.foreground, 30),
        escape,
    );
    push_colour_code(
        &mut code,
        reset,
        &colour_sgr_parameters(cell.background, 40),
        &colour_sgr_parameters(last.background, 40),
        escape,
    );
    push_colour_code(
        &mut code,
        reset,
        &underline_sgr_parameters(cell.underline_colour),
        &underline_sgr_parameters(last.underline_colour),
        escape,
    );

    // Step 3: shift in or out of the line-drawing charset.
    let charset = attributes.contains(CellAttributes::CHARSET);
    let last_charset = last_attributes.contains(CellAttributes::CHARSET);
    if charset && !last_charset {
        code.extend_from_slice(if escape { b"\\016" } else { b"\x0e" });
    }
    if !charset && last_charset {
        code.extend_from_slice(if escape { b"\\017" } else { b"\x0f" });
    }

    // Step 4: open, switch or close the hyperlink.
    if let Some(screen) = screen
        && let Some(hyperlinks) = screen.hyperlinks()
        && last.link != cell.link
    {
        if let Some(hyperlink) = cell
            .link
            .and_then(|link| hyperlinks.get(link))
        {
            *has_link = push_hyperlink(&mut code, hyperlink.internal_id(), hyperlink.uri(), escape);
        } else if *has_link {
            push_hyperlink(&mut code, b"", b"", escape);
            *has_link = false;
        }
    }
    code.truncate(CODE_BUFFER_SIZE - 1);
    code
}
impl Grid {
    /// The text of `count` columns of line `y` from `x`.
    ///
    /// With [`GridStringFlags::WITH_SEQUENCES`] and a `last_cell`, each cell is
    /// preceded by the escape sequences that change the terminal from the
    /// previous cell. The caller keeps `last_cell` across lines.
    pub(crate) fn string_cells(
        &self,
        x: u32,
        y: u32,
        count: u32,
        mut last_cell: Option<&mut Cell>,
        flags: GridStringFlags,
        screen: Option<&Screen>,
    ) -> Vec<u8> {
        let with_sequences = last_cell.is_some() && flags.contains(GridStringFlags::WITH_SEQUENCES);
        let escape = flags.contains(GridStringFlags::ESCAPE_SEQUENCES);

        if !self.has_line("grid_peek_line", y) {
            return Vec::new();
        }
        let line = self.line(y);
        let end = if flags.contains(GridStringFlags::EMPTY_CELLS) {
            line.stored_cell_count()
        } else {
            line.used_cell_count()
        };
        let mut text = Vec::new();
        let mut code = Vec::new();
        let mut has_link = false;
        for column in x..(x + count).min(end) {
            let cell = self.cell(column, y);
            if cell
                .flags
                .contains(CellFlags::PADDING)
            {
                continue;
            }
            if with_sequences {
                let previous = last_cell
                    .as_deref_mut()
                    .expect("sequence state checked above");
                code = escape_sequences_between(previous, &cell, escape, screen, &mut has_link);
                text.extend_from_slice(&code);
                *previous = cell;
            }
            let character = cell
                .character
                .as_bytes();
            let data: &[u8] = if cell
                .flags
                .contains(CellFlags::TAB)
            {
                b"\t"
            } else if escape && character == b"\\" {
                b"\\\\"
            } else {
                character
            };
            text.extend_from_slice(data);
        }
        if has_link {
            // tmux ends the link by appending to the last cell's code, so that
            // code is written a second time.
            push_hyperlink(&mut code, b"", b"", escape);
            code.truncate(CODE_BUFFER_SIZE - 1);
            text.extend_from_slice(&code);
        }
        if flags.contains(GridStringFlags::TRIM_SPACES) {
            while text.last() == Some(&b' ') {
                text.pop();
            }
        }
        text
    }

    /// Copies `count` lines from `source_y` of `source` over those from
    /// `destination_y`, fewer if either grid ends first.
    pub(crate) fn duplicate_lines(&mut self, destination_y: u32, source: &Grid, source_y: u32, count: u32) {
        debug_assert!(Rc::ptr_eq(&self.utf8, &source.utf8), "copied lines must share their UTF-8 registry");
        let target_end = self.history_size + self.height;
        let source_end = source.history_size + source.height;
        let mut count = count;
        if destination_y + count > target_end {
            count = target_end - destination_y;
        }
        if source_y + count > source_end {
            count = source_end - source_y;
        }
        for offset in 0..count {
            let copy = source
                .line(source_y + offset)
                .clone();
            *self.line_mut(destination_y + offset) = copy;
        }
    }
}
/// Marks a source slot so the remaining reflow scan does not revisit its moved cells.
fn retire_reflow_line(line: &mut Line) {
    *line = Line {
        flags: LineFlags::DEAD,
        ..Line::default()
    };
}
impl Grid {
    /// Appends `count` empty lines to a reflow target and returns the index
    /// of the first.
    fn reflow_add(&mut self, count: u32) -> u32 {
        let first = self.height;
        self.height = first + count;
        self.set_line_count(self.height);
        first
    }
    /// Moves `line` to a new last line of a reflow target, leaving it dead,
    /// and returns the new line's index.
    fn reflow_move(&mut self, line: &mut Line) -> u32 {
        let to = self.reflow_add(1);
        *self.line_mut(to) = mem::take(line);
        retire_reflow_line(line);
        to
    }
}
/// Joins the wrapped run after `source_y` onto the target's last line up to `target_width`.
/// The source line is moved first unless splitting has already moved it.
fn join_wrapped_lines(
    target: &mut Grid,
    source: &mut Grid,
    target_width: u32,
    source_y: u32,
    mut width: u32,
    already_moved: bool,
) {
    let target_y = if already_moved {
        target.height - 1
    } else {
        target.reflow_move(source.line_mut(source_y))
    };
    let mut target_x = target
        .line(target_y)
        .used_cell_count();

    // Copy following lines while they fit; retain the last source row and its first uncopied column.
    let source_end = source.history_size + source.height;
    let mut lines = 0;
    let mut wrapped = true;
    let mut last_source = None;
    let mut source_x = 0;
    while source_y + 1 + lines != source_end {
        let y = source_y + 1 + lines;
        let line = source.line(y);
        if !line
            .flags()
            .contains(LineFlags::WRAPPED)
        {
            wrapped = false;
        }
        let used = line.used_cell_count();
        if used == 0 {
            if !wrapped {
                break;
            }
            lines += 1;
            continue;
        }
        let cell = line.cell_at(&source.utf8, 0);
        let columns = u32::from(
            cell.character
                .width(),
        );
        if width + columns > target_width {
            break;
        }
        width += columns;
        target.set_cell(target_x, target_y, &cell);
        target_x += 1;
        last_source = Some(y);
        source_x = 1;
        while source_x < used {
            let cell = line.cell_at(&source.utf8, source_x);
            let columns = u32::from(
                cell.character
                    .width(),
            );
            if width + columns > target_width {
                break;
            }
            width += columns;
            target.set_cell(target_x, target_y, &cell);
            target_x += 1;
            source_x += 1;
        }
        lines += 1;
        if !wrapped || source_x != used || width == target_width {
            break;
        }
    }
    let Some(last_source) = last_source else {
        return;
    };

    // Keep the uncopied suffix at the source row's start and retire the emptied rows.
    let left = source
        .line(last_source)
        .used_cell_count()
        - source_x;
    if left != 0 {
        source.move_cells(0, source_x, source_y + lines, left, Colour::Default);
        source
            .line_mut(last_source)
            .truncate_to_used(left);
        lines -= 1;
    } else if !wrapped {
        target
            .line_mut(target_y)
            .remove_flags(LineFlags::WRAPPED);
    }
    for y in source_y + 1..source_y + 1 + lines {
        retire_reflow_line(source.line_mut(y));
    }
    if source.history_scrolled > target_y + lines {
        source.history_scrolled -= lines;
    } else if source.history_scrolled > target_y {
        source.history_scrolled = target_y;
    }
}
/// Splits a source line at `split_column`, then fills target rows up to `target_width`.
fn split_reflow_line(target: &mut Grid, source: &mut Grid, target_width: u32, source_y: u32, split_column: u32) {
    let line = source.line(source_y);
    let used = line.used_cell_count();
    let flags = line.flags();
    let lines = if !flags.contains(LineFlags::EXTENDED) {
        1 + (used - 1) / target_width
    } else {
        let mut lines = 2;
        let mut width = 0;
        for x in split_column..used {
            let columns = u32::from(
                line.cell_at(&source.utf8, x)
                    .character
                    .width(),
            );
            if width + columns > target_width {
                lines += 1;
                width = 0;
            }
            width += columns;
        }
        lines
    };

    // The cells past `split_column` go onto the lines after the first, which receives
    // the source line itself below.
    let mut target_y = target.height + 1;
    let first = target.reflow_add(lines);
    let mut width = 0;
    let mut target_x = 0;
    for x in split_column..used {
        let cell = line.cell_at(&source.utf8, x);
        let columns = u32::from(
            cell.character
                .width(),
        );
        if width + columns > target_width {
            target
                .line_mut(target_y)
                .insert_flags(LineFlags::WRAPPED);
            target_y += 1;
            width = 0;
            target_x = 0;
        }
        width += columns;
        target.set_cell(target_x, target_y, &cell);
        target_x += 1;
    }
    if flags.contains(LineFlags::WRAPPED) {
        target
            .line_mut(target_y)
            .insert_flags(LineFlags::WRAPPED);
    }
    let line = source.line_mut(source_y);
    line.truncate_to_used(split_column);
    line.insert_flags(LineFlags::WRAPPED);
    *target.line_mut(first) = mem::take(line);
    retire_reflow_line(line);
    if source_y <= source.history_scrolled {
        source.history_scrolled += lines - 1;
    }
    if width < target_width && flags.contains(LineFlags::WRAPPED) {
        join_wrapped_lines(target, source, target_width, source_y, width, true);
    }
}
impl Grid {
    /// Rewraps every line to width `sx`: wider lines are split and wrapped lines
    /// joined, and history grows or shrinks to keep the visible lines last.
    pub(crate) fn reflow(&mut self, sx: u32) {
        let mut target = Grid::new(Rc::clone(&self.utf8), self.width, 0, 0);
        for yy in 0..self.history_size + self.height {
            let line = self.line(yy);
            let flags = line.flags();
            if flags.contains(LineFlags::DEAD) {
                continue;
            }
            // The line's width and the column at which it no longer fits `sx`.
            let (width, at) = if !flags.contains(LineFlags::EXTENDED) {
                let width = line.used_cell_count();
                (width, width.min(sx))
            } else {
                let mut width = 0;
                let mut at = 0;
                for x in 0..line.used_cell_count() {
                    let columns = u32::from(
                        line.cell_at(&self.utf8, x)
                            .character
                            .width(),
                    );
                    if at == 0 && width + columns > sx {
                        at = x;
                    }
                    width += columns;
                }
                (width, at)
            };
            if width > sx {
                split_reflow_line(&mut target, self, sx, yy, at);
            } else if width < sx && flags.contains(LineFlags::WRAPPED) {
                join_wrapped_lines(&mut target, self, sx, yy, width, false);
            } else {
                target.reflow_move(self.line_mut(yy));
            }
        }
        if target.height < self.height {
            target.reflow_add(self.height - target.height);
        }
        self.history_size = target.height - self.height;
        self.history_scrolled = self
            .history_scrolled
            .min(self.history_size);
        // Every source line has been moved into the target or marked dead.
        self.lines = mem::take(&mut target.lines);
        // Wraps like C: the generation is a sequence number.
        self.scroll_generation = self
            .scroll_generation
            .wrapping_add(1);
    }
}
impl Grid {
    /// Converts `(x, y)` to a position counted in unwrapped lines. The first
    /// result is `None` past the end of the line's text.
    pub(crate) fn wrap_position(&self, x: u32, y: u32) -> (Option<u32>, u32) {
        let mut unwrapped_x = 0;
        let mut unwrapped_y = 0;
        for row in 0..y {
            let line = self.line(row);
            if line
                .flags()
                .contains(LineFlags::WRAPPED)
            {
                unwrapped_x += line.used_cell_count();
            } else {
                unwrapped_x = 0;
                unwrapped_y += 1;
            }
        }
        let unwrapped_x = if x
            >= self
                .line(y)
                .used_cell_count()
        {
            None
        } else {
            Some(unwrapped_x + x)
        };
        (unwrapped_x, unwrapped_y)
    }

    /// The reverse of [`Self::wrap_position`].
    pub(crate) fn unwrap_position(&self, unwrapped_x: Option<u32>, unwrapped_y: u32) -> (u32, u32) {
        let is_wrapped = |y: u32| {
            self.line(y)
                .flags()
                .contains(LineFlags::WRAPPED)
        };
        let last = self.history_size + self.height - 1;
        let mut y = 0;
        let mut current_unwrapped_y = 0;
        while y < last && current_unwrapped_y != unwrapped_y {
            if !is_wrapped(y) {
                current_unwrapped_y += 1;
            }
            y += 1;
        }
        let x = match unwrapped_x {
            None => {
                while y < last && is_wrapped(y) {
                    y += 1;
                }
                self.line(y)
                    .used_cell_count()
            }
            Some(mut x) => {
                while is_wrapped(y) {
                    let used = self
                        .line(y)
                        .used_cell_count();
                    if x < used {
                        break;
                    }
                    x -= used;
                    y += 1;
                }
                x
            }
        };
        (x, y)
    }
}
fn is_word_separator(utf8: &Utf8State, word_separators: &[u8], cell: &Cell) -> bool {
    let listed = utf8.contains(word_separators, &cell.character);
    listed
        || cell
            .flags
            .contains(CellFlags::TAB)
        || cell
            .character
            .len()
            == 1
            && cell
                .character
                .first_byte()
                == b' '
}

/// The scratch array the two grid walks below filled cell by cell, and the walk
/// `utf8_tocstr` then made over it.
///
/// C kept whole `Utf8Char` cells and only turned them into bytes at the end,
/// where that second walk stopped at the first cell whose `size` was 0: the
/// terminator slot written past the last cell, but equally a collected cell
/// that carries no bytes of its own. Appending each cell's bytes as it arrives
/// keeps that rule at the step which decides it, and leaves one buffer where C
/// grew two.
#[derive(Default)]
struct GridCells {
    bytes: Vec<u8>,
    /// Cells collected, not bytes: C produced a value as soon as one cell had
    /// been appended, including a cell that contributed nothing.
    collected: usize,
    /// Set by the first zero-size cell, which ends `utf8_tocstr`'s walk. Later
    /// cells are still collected, but none of their bytes are visible.
    ended: bool,
}

impl GridCells {
    /// Appends one cell without allocating a second scratch array of cells.
    fn push(&mut self, data: &Utf8Char) {
        self.collected += 1;
        if self.ended {
            return;
        }
        if data.is_empty() {
            self.ended = true;
            return;
        }

        self.bytes
            .extend_from_slice(data.as_bytes());
    }

    /// The collected value, or nothing when the walk reached no cell at all.
    /// That is how C told a missing word or line from an empty one, so a walk
    /// that collected only zero-size cells still has a value.
    ///
    /// The owned bytes are cut at the first NUL the way a C string reader stops.
    fn into_value(mut self) -> Option<CString> {
        if self.collected == 0 {
            return None;
        }
        let visible = c_string_bytes(&self.bytes).len();
        self.bytes
            .truncate(visible);
        Some(CString::new(self.bytes).expect("the value was cut at the first NUL"))
    }
}

impl Grid {
    /// The word at given coordinates: the cells around them that no word separator
    /// interrupts, following a wrapped line in either direction.
    pub(crate) fn word_at(&self, word_separators: &[u8], mut x: u32, mut y: u32) -> Option<CString> {
        let utf8 = self.utf8();
        // Step 1: walk back to the separator in front of the word. Reaching the
        // start of the text instead leaves `found` unset, so the collecting walk
        // starts on the current cell rather than after it.
        let mut found = false;
        loop {
            let cell = self.cell(x, y);
            if !cell
                .flags
                .contains(CellFlags::PADDING)
                && is_word_separator(utf8, word_separators, &cell)
            {
                found = true;
                break;
            }
            if x == 0 {
                if y == 0 {
                    break;
                }
                let line = self.line(y - 1);
                if !line
                    .flags()
                    .contains(LineFlags::WRAPPED)
                {
                    break;
                }
                y -= 1;
                x = self.line_length(y);
                if x == 0 {
                    break;
                }
            }
            x -= 1;
        }

        // Step 2: collect forward until the next separator or the end of the
        // wrapped line. Padding cells belong to the character before them, so they
        // are stepped over rather than collected.
        let mut cells = GridCells::default();
        loop {
            if found {
                let end = self.line_length(y);
                if end == 0 || x == end - 1 {
                    if y == self.history_size() + self.height() - 1 {
                        break;
                    }
                    let line = self.line(y);
                    if !line
                        .flags()
                        .contains(LineFlags::WRAPPED)
                    {
                        break;
                    }
                    y += 1;
                    x = 0;
                } else {
                    x += 1;
                }
            }
            found = true;

            let cell = self.cell(x, y);
            if cell
                .flags
                .contains(CellFlags::PADDING)
            {
                continue;
            }
            if is_word_separator(utf8, word_separators, &cell) {
                break;
            }
            cells.push(&cell.character);
        }
        cells.into_value()
    }

    /// The line at the given coordinate, up to its last used cell.
    pub(crate) fn line_text(&self, y: u32) -> Option<CString> {
        let mut cells = GridCells::default();
        for x in 0..self.line_length(y) {
            let cell = self.cell(x, y);
            if cell
                .flags
                .contains(CellFlags::PADDING)
            {
                continue;
            }
            if cell
                .flags
                .contains(CellFlags::TAB)
            {
                // A tab reads back as the tab itself, not as the spacing the
                // cell holds.
                cells.push(&Utf8Char::from_byte(b'\t'));
            } else {
                cells.push(&cell.character);
            }
        }
        cells.into_value()
    }

    /// The hyperlink at given coordinates, or nothing when the cell carries none.
    pub(crate) fn hyperlink_uri(&self, mut x: u32, y: u32, links: &Hyperlinks) -> Option<CString> {
        // A padding cell continues the character to its left, which is the cell
        // that carries the link.
        let cell = loop {
            let cell = self.cell(x, y);
            if !cell
                .flags
                .contains(CellFlags::PADDING)
            {
                break cell;
            }
            if x == 0 {
                return None;
            }
            x -= 1;
        };

        let hyperlink = links.get(cell.link?)?;
        Some(CString::new(hyperlink.uri()).expect("a stored hyperlink contains no NUL"))
    }

    /// Columns up to the last non-space character of line `y`, at most the grid width.
    pub(crate) fn line_length(&self, y: u32) -> u32 {
        let mut length = self
            .line(y)
            .stored_cell_count()
            .min(self.width);
        while length > 0 {
            let cell = self.cell(length - 1, y);
            if cell
                .flags
                .contains(CellFlags::PADDING)
                || cell
                    .character
                    .as_bytes()
                    != b" "
            {
                break;
            }
            length -= 1;
        }
        length
    }

    /// Last column starting a character on line `y`, before its trailing spaces.
    pub(crate) fn line_limit(&self, y: u32) -> u32 {
        let length = self.line_length(y);
        if length == 0 {
            return 0;
        }
        let mut x = length - 1;
        while x > 0
            && self
                .cell(x, y)
                .flags
                .contains(CellFlags::PADDING)
        {
            x -= 1;
        }
        x
    }

    /// Width of the character at (`x`, `y`) when it is in `set`, otherwise zero.
    pub(crate) fn in_set(&self, x: u32, y: u32, set: &[u8]) -> u32 {
        let has_tab = set.contains(&b'\t');
        let has_space = set.contains(&b' ');
        let cell = self.cell(x, y);
        if cell
            .flags
            .contains(CellFlags::PADDING)
        {
            if (!has_tab && !has_space) || x == 0 {
                return 0;
            }
            let mut start_x = x;
            let start = loop {
                start_x -= 1;
                let start = self.cell(start_x, y);
                if !(start_x > 0
                    && start
                        .flags
                        .contains(CellFlags::PADDING))
                {
                    break start;
                }
            };
            let starts_with_whitespace = start
                .character
                .has_whitespace();
            if ((has_tab || has_space)
                && start
                    .flags
                    .contains(CellFlags::TAB))
                || (has_space && starts_with_whitespace)
            {
                return u32::from(
                    start
                        .character
                        .width(),
                ) - (x - start_x);
            }
            return 0;
        }
        if (has_tab || has_space)
            && cell
                .flags
                .contains(CellFlags::TAB)
        {
            return cell
                .character
                .width()
                .into();
        }
        if has_space
            && cell
                .character
                .has_whitespace()
        {
            return cell
                .character
                .width()
                .max(1)
                .into();
        }
        let utf8 = &self.utf8;
        u32::from(utf8.contains(set, &cell.character))
    }
}

/// The names `capture-pane -D` prints for a set of flags: those `set` in
/// `names`, comma separated, or `NONE`.
fn flag_names<Flag: Copy>(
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
const LINE_FLAG_NAMES: [(LineFlags, &str); 9] = [
    (LineFlags::WRAPPED, "WRAPPED"),
    (LineFlags::EXTENDED, "EXTENDED"),
    (LineFlags::DEAD, "DEAD"),
    (LineFlags::START_PROMPT, "START_PROMPT"),
    (LineFlags::SECOND_PROMPT, "SECOND_PROMPT"),
    (LineFlags::START_COMMAND, "START_COMMAND"),
    (LineFlags::START_OUTPUT, "START_OUTPUT"),
    (LineFlags::END_OUTPUT, "END_OUTPUT"),
    (LineFlags::HYPERLINK, "HYPERLINK"),
];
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
pub(crate) mod test_support {
    use super::Grid;
    use std::rc::Rc;

    /// Creates an isolated grid through the production constructor without a role root.
    pub(crate) fn standalone_grid(width: u32, height: u32, history_limit: u32) -> Grid {
        Grid::new(Rc::default(), width, height, history_limit)
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::standalone_grid;
    use super::*;

    mod isolated_construction {
        use super::*;

        /// Given dimensions and history limits, when constructed, then storage starts empty
        /// and character registries are isolated.
        #[test]
        fn dimensions_history_policy_and_character_registries_are_independent() {
            for (width, height, history_limit) in [(0, 0, 0), (4, 2, 0), (8, 3, 20)] {
                // Given / When
                let grid = standalone_grid(width, height, history_limit);
                let other = standalone_grid(width, height, history_limit);

                // Then
                assert_eq!((grid.width(), grid.height(), grid.history_limit()), (width, height, history_limit));
                assert_eq!((grid.history_size(), grid.history_scrolled()), (0, 0));
                assert_eq!(
                    grid.grid_flags()
                        .contains(GridFlags::HISTORY),
                    history_limit != 0
                );
                assert!(!Rc::ptr_eq(grid.utf8(), other.utf8()));
                for row in 0..height {
                    assert_eq!(
                        grid.line(row)
                            .stored_cell_count(),
                        0
                    );
                    assert_eq!(
                        grid.line(row)
                            .used_cell_count(),
                        0
                    );
                }
            }
        }
    }

    mod text {
        use super::*;
        use crate::app::core::{CoreOwner, test_support::test_core};
        use crate::app::server::tests::message::global_options_guard;
        use crate::config::options::OptionDef;
        use crate::format::format_grid_word;
        use std::sync::MutexGuard;

        /// Owns the grid and the role options read by the word producer.
        struct GridFixture {
            grid: Grid,
            _options: MutexGuard<'static, ()>,
            core: CoreOwner,
        }

        impl GridFixture {
            fn core(&self) -> &CoreState {
                &self.core
            }

            fn new(width: u32, height: u32) -> Self {
                let guard = global_options_guard();
                let core = test_core();
                let options = core.global_session_options();
                let definition = OptionDef::find(b"word-separators").expect("word-separators is a known option");
                options
                    .borrow_mut()
                    .set_default(&core, definition);
                Self {
                    grid: standalone_grid(width, height, 0),
                    _options: guard,
                    core,
                }
            }

            fn write(&mut self, x: u32, y: u32, text: &[u8]) {
                for (offset, byte) in text
                    .iter()
                    .enumerate()
                {
                    self.put(x + offset as u32, y, &[*byte], 1, CellFlags::empty());
                }
            }

            fn put(&mut self, x: u32, y: u32, bytes: &[u8], width: u8, flags: CellFlags) {
                let mut cell = GRID_DEFAULT_CELL;
                cell.character = Utf8Char::from_parts(bytes, width);
                cell.flags
                    .insert(flags);
                self.grid
                    .set_cell(x, y, &cell);
            }

            fn wrap(&mut self, y: u32) {
                self.grid
                    .line_mut(y)
                    .insert_flags(LineFlags::WRAPPED);
            }

            fn word(&self, x: u32, y: u32) -> Option<Vec<u8>> {
                format_grid_word(&self.core, &self.grid, x, y).map(|value| value.into_bytes())
            }

            fn line(&self, y: u32) -> Option<Vec<u8>> {
                self.grid
                    .line_text(y)
                    .map(|value| value.into_bytes())
            }
        }

        mod text_rules {
            use super::*;

            /// Given a separator at a wrapped row end, when read, then the following row starts the word.
            #[test]
            fn a_separator_at_a_wrapped_boundary_reads_the_next_word() {
                let mut fixture = GridFixture::new(4, 2);
                fixture.write(0, 0, b"abc-");
                fixture.wrap(0);
                fixture.write(0, 1, b"de");

                let word = fixture
                    .grid
                    .word_at(b"-", 3, 0)
                    .unwrap();

                assert_eq!(word.as_bytes(), b"de");
            }

            /// Given only padding cells, when a line is read, then no character was collected.
            #[test]
            fn a_padding_only_line_has_no_value() {
                let mut fixture = GridFixture::new(4, 1);
                for x in 0..4 {
                    fixture
                        .grid
                        .set_padding(x, 0, Colour::Default);
                }

                let line = fixture
                    .grid
                    .line_text(0);

                assert!(line.is_none());
            }

            /// Given several padding columns, when read, then the linked character to their left supplies the URI.
            #[test]
            fn a_hyperlink_is_read_through_all_padding_columns() {
                with_linked_cell(|fixture, screen| {
                    for x in 1..4 {
                        fixture
                            .grid
                            .set_padding(x, 0, Colour::Default);
                    }

                    let uri = fixture
                        .grid
                        .hyperlink_uri(
                            3,
                            0,
                            screen
                                .hyperlinks()
                                .unwrap(),
                        );

                    assert_eq!(uri.as_deref(), Some(c"https://example.invalid/"));
                });
            }

            /// Given custom separators and raw bytes, when read, then word and line extraction keep distinct rules.
            #[test]
            fn custom_word_separators_do_not_change_line_bytes() {
                // Given
                let mut fixture = GridFixture::new(8, 1);
                fixture.write(0, 0, b"a\xff-b");

                // When
                let word = fixture
                    .grid
                    .word_at(b"-", 1, 0)
                    .unwrap();
                let line = fixture
                    .grid
                    .line_text(0)
                    .unwrap();

                // Then
                assert_eq!(word.as_bytes(), b"a\xff");
                assert_eq!(line.as_bytes(), b"a\xff-b");
            }

            /// Given padding in the first column, when looking for a link, then no preceding character is read.
            #[test]
            fn leading_padding_has_no_hyperlink() {
                // Given
                let mut fixture = GridFixture::new(4, 1);
                fixture
                    .grid
                    .set_padding(0, 0, Colour::Default);
                let mut screen = Screen::default();
                screen.set_hyperlinks(Some(Hyperlinks::for_core(fixture.core())));

                // When / Then
                assert!(
                    fixture
                        .grid
                        .hyperlink_uri(
                            0,
                            0,
                            screen
                                .hyperlinks()
                                .unwrap()
                        )
                        .is_none()
                );
            }
        }

        mod history_boundary {
            use super::*;

            /// Given a word spanning history and the last visible row, when read, then wrapping stops at the grid end.
            #[test]
            fn wrapped_words_include_history_without_reading_past_the_last_row() {
                // Given
                let fixture = GridFixture::new(4, 2);
                let mut grid = standalone_grid(4, 2, 8);
                let mut cell = GRID_DEFAULT_CELL;
                cell.character = Utf8Char::from_byte(b'a');
                grid.set_cell(0, 0, &cell);
                grid.line_mut(0)
                    .insert_flags(LineFlags::WRAPPED);
                grid.scroll_history(fixture.core(), Colour::Default);
                cell.character = Utf8Char::from_byte(b'b');
                grid.set_cell(0, 1, &cell);
                grid.line_mut(1)
                    .insert_flags(LineFlags::WRAPPED);
                cell.character = Utf8Char::from_byte(b'c');
                grid.set_cell(0, 2, &cell);
                grid.line_mut(2)
                    .insert_flags(LineFlags::WRAPPED);

                // When / Then
                assert_eq!(
                    format_grid_word(fixture.core(), &grid, 0, 2)
                        .unwrap()
                        .as_bytes(),
                    b"abc"
                );
            }
        }

        #[test]
        fn a_word_is_the_run_of_cells_around_the_coordinate() {
            let mut grid = GridFixture::new(20, 2);
            grid.write(0, 0, b"one two three");
            assert_eq!(grid.word(5, 0), Some(b"two".to_vec()));
            assert_eq!(grid.word(0, 0), Some(b"one".to_vec()));
        }

        #[test]
        fn a_word_stops_at_a_separator() {
            let mut grid = GridFixture::new(20, 2);
            grid.write(0, 0, b"ab-cd ef");
            assert_eq!(grid.word(1, 0), Some(b"ab".to_vec()));
            assert_eq!(grid.word(4, 0), Some(b"cd".to_vec()));
        }

        #[test]
        fn a_coordinate_on_a_separator_reads_the_word_after_it() {
            let mut grid = GridFixture::new(20, 2);
            grid.write(0, 0, b"ab-cd");
            assert_eq!(grid.word(2, 0), Some(b"cd".to_vec()));
        }

        #[test]
        fn a_word_on_an_empty_grid_has_no_value() {
            let grid = GridFixture::new(20, 2);
            assert_eq!(grid.word(0, 0), None);
        }

        #[test]
        fn a_word_keeps_wide_and_combining_bytes_once() {
            let mut grid = GridFixture::new(20, 2);
            grid.put(0, 0, "你".as_bytes(), 2, CellFlags::empty());
            grid.grid
                .set_padding(1, 0, Colour::Default);
            grid.put(2, 0, "e\u{301}".as_bytes(), 1, CellFlags::empty());
            assert_eq!(
                grid.word(0, 0),
                Some(
                    "你e\u{301}"
                        .as_bytes()
                        .to_vec()
                )
            );
            assert_eq!(
                grid.word(1, 0),
                Some(
                    "你e\u{301}"
                        .as_bytes()
                        .to_vec()
                )
            );
        }

        #[test]
        fn a_word_follows_a_wrapped_line() {
            let mut grid = GridFixture::new(4, 3);
            grid.write(0, 0, b"abcd");
            grid.wrap(0);
            grid.write(0, 1, b"ef g");
            assert_eq!(grid.word(2, 0), Some(b"abcdef".to_vec()));
            assert_eq!(grid.word(0, 1), Some(b"abcdef".to_vec()));
        }

        #[test]
        fn a_word_does_not_cross_an_unwrapped_line() {
            let mut grid = GridFixture::new(4, 3);
            grid.write(0, 0, b"abcd");
            grid.write(0, 1, b"ef");
            assert_eq!(grid.word(0, 1), Some(b"ef".to_vec()));
        }

        #[test]
        fn a_line_is_read_up_to_its_last_used_cell() {
            let mut grid = GridFixture::new(20, 2);
            grid.write(0, 0, b"a b c");
            assert_eq!(grid.line(0), Some(b"a b c".to_vec()));
        }

        #[test]
        fn an_empty_line_has_no_value() {
            let grid = GridFixture::new(20, 2);
            assert_eq!(grid.line(0), None);
        }

        #[test]
        fn a_line_skips_padding_cells() {
            let mut grid = GridFixture::new(20, 2);
            grid.put(0, 0, "你".as_bytes(), 2, CellFlags::empty());
            grid.grid
                .set_padding(1, 0, Colour::Default);
            grid.put(2, 0, b"x", 1, CellFlags::empty());
            assert_eq!(
                grid.line(0),
                Some(
                    "你x"
                        .as_bytes()
                        .to_vec()
                )
            );
        }

        #[test]
        fn a_line_reads_a_tab_cell_as_one_tab() {
            let mut grid = GridFixture::new(20, 2);
            grid.write(0, 0, b"a");
            let mut cell = GRID_DEFAULT_CELL;
            cell.set_tab(4);
            grid.grid
                .set_cell(1, 0, &cell);
            // The columns a tab covers are its padding, as they are on a screen.
            for x in 2..5 {
                grid.grid
                    .set_padding(x, 0, Colour::Default);
            }
            grid.write(5, 0, b"b");
            assert_eq!(grid.line(0), Some(b"a\tb".to_vec()));
        }

        #[test]
        fn a_zero_size_cell_ends_the_value_without_removing_it() {
            let mut grid = GridFixture::new(20, 2);
            grid.write(0, 0, b"ab");
            grid.put(2, 0, b"", 2, CellFlags::empty());
            grid.write(3, 0, b"cd");
            assert_eq!(grid.line(0), Some(b"ab".to_vec()));
            assert_eq!(grid.word(0, 0), Some(b"ab".to_vec()));
        }

        #[test]
        fn a_leading_zero_size_cell_leaves_an_empty_value_rather_than_none() {
            let mut grid = GridFixture::new(20, 2);
            grid.put(0, 0, b"", 2, CellFlags::empty());
            grid.write(1, 0, b"cd");
            assert_eq!(grid.line(0), Some(Vec::new()));
            assert_eq!(grid.word(0, 0), Some(Vec::new()));
        }

        #[test]
        fn a_nul_byte_cell_ends_what_a_reader_sees() {
            let mut grid = GridFixture::new(20, 2);
            grid.write(0, 0, b"ab");
            grid.put(2, 0, b"\0", 1, CellFlags::empty());
            grid.write(3, 0, b"cd");
            assert_eq!(grid.line(0), Some(b"ab".to_vec()));
            assert_eq!(grid.word(0, 0), Some(b"ab".to_vec()));
        }

        fn with_linked_cell(body: impl FnOnce(&mut GridFixture, &Screen)) {
            let mut grid = GridFixture::new(20, 2);
            let mut screen = Screen::default();
            screen.set_hyperlinks(Some(Hyperlinks::for_core(grid.core())));
            let inner = screen
                .hyperlinks()
                .expect("the screen has a hyperlink registry")
                .put(b"https://example.invalid/", Some(b"id"));
            let mut cell = GRID_DEFAULT_CELL;
            cell.character
                .set_bytes(b"a");
            cell.link = inner;
            grid.grid
                .set_cell(0, 0, &cell);
            body(&mut grid, &screen);
        }

        #[test]
        fn a_hyperlink_is_read_from_the_cell_that_carries_it() {
            with_linked_cell(|grid, screen| {
                let uri = grid
                    .grid
                    .hyperlink_uri(
                        0,
                        0,
                        screen
                            .hyperlinks()
                            .unwrap(),
                    );
                assert_eq!(uri.as_deref(), Some(c"https://example.invalid/"));
            });
        }

        #[test]
        fn a_hyperlink_is_read_through_padding() {
            with_linked_cell(|grid, screen| {
                grid.grid
                    .set_padding(1, 0, Colour::Default);
                let uri = grid
                    .grid
                    .hyperlink_uri(
                        1,
                        0,
                        screen
                            .hyperlinks()
                            .unwrap(),
                    );
                assert_eq!(uri.as_deref(), Some(c"https://example.invalid/"));
            });
        }

        #[test]
        fn a_cell_without_a_link_has_no_hyperlink() {
            with_linked_cell(|grid, screen| {
                let uri = grid
                    .grid
                    .hyperlink_uri(
                        5,
                        0,
                        screen
                            .hyperlinks()
                            .unwrap(),
                    );
                assert!(uri.is_none(), "an unlinked cell produced a hyperlink");
            });
        }

        #[test]
        fn a_screen_without_hyperlinks_has_no_hyperlink() {
            let mut grid = GridFixture::new(20, 2);
            grid.write(0, 0, b"a");
            let screen = Screen::default();
            let uri = screen
                .hyperlinks()
                .and_then(|links| {
                    grid.grid
                        .hyperlink_uri(0, 0, links)
                });
            assert!(uri.is_none(), "a screen with no links produced one");
        }

        mod value_growth {
            use super::*;

            /// Given spare capacity and an embedded NUL, when terminated, then hidden bytes are discarded.
            #[test]
            fn terminated_values_ignore_spare_capacity_and_hidden_bytes() {
                // Given
                let mut cells = GridCells {
                    bytes: Vec::with_capacity(4096),
                    ..GridCells::default()
                };
                cells.push(&Utf8Char::from_parts(b"\xffvisible\0hidden", 1));
                // When
                let value = cells
                    .into_value()
                    .unwrap();
                // Then
                assert_eq!(value.as_bytes_with_nul(), b"\xffvisible\0");
                let mut cells = GridCells::default();
                cells.push(&Utf8Char::EMPTY);
                assert_eq!(
                    cells
                        .into_value()
                        .unwrap()
                        .as_bytes_with_nul(),
                    b"\0"
                );
            }

            const LINE_CELLS: usize = 2049;
            const URI_LEN: usize = 997;

            fn line_bytes() -> Vec<u8> {
                let mut bytes = vec![b'a'; LINE_CELLS - 1];
                bytes.push(0xff);
                bytes
            }

            /// Given a long raw line, when collected, then growth and termination preserve its visible bytes.
            #[test]
            fn long_lines_keep_raw_bytes_and_termination() {
                // Given
                let mut grid = GridFixture::new(LINE_CELLS as u32, 1);
                for (x, byte) in line_bytes()
                    .into_iter()
                    .enumerate()
                {
                    grid.put(x as u32, 0, &[byte], 1, CellFlags::empty());
                }
                // When
                let bytes = grid
                    .grid
                    .line_text(0)
                    .expect("a line of cells has a value")
                    .into_bytes();
                // Then
                assert_eq!(bytes, line_bytes(), "the line producer dropped raw bytes");
                assert_size_zero_sentinel_and_first_nul();
            }

            /// Given a long stored URI, when read from its cell, then the complete hyperlink is copied.
            #[test]
            fn long_hyperlinks_keep_the_complete_uri() {
                // Given
                let mut grid = GridFixture::new(4, 1);
                let mut screen = Screen::default();
                let uri = vec![b'h'; URI_LEN];
                screen.set_hyperlinks(Some(Hyperlinks::for_core(grid.core())));
                let inner = screen
                    .hyperlinks()
                    .expect("the screen has a hyperlink registry")
                    .put(&uri, Some(b"id"));
                assert!(inner.is_some(), "the hyperlink registry rejected the URI");
                let mut cell = GRID_DEFAULT_CELL;
                cell.character
                    .set_bytes(b"a");
                cell.link = inner;
                grid.grid
                    .set_cell(0, 0, &cell);
                // When
                let bytes = grid
                    .grid
                    .hyperlink_uri(
                        0,
                        0,
                        screen
                            .hyperlinks()
                            .unwrap(),
                    )
                    .expect("the linked cell has a hyperlink")
                    .into_bytes();
                // Then
                assert_eq!(bytes, vec![b'h'; URI_LEN], "the hyperlink copy dropped bytes");
            }

            fn assert_size_zero_sentinel_and_first_nul() {
                let mut grid = standalone_grid(8, 1, 0);
                let mut cell = GRID_DEFAULT_CELL;
                cell.character = Utf8Char::from_parts(b"", 2);
                grid.set_cell(0, 0, &cell);
                cell.character = Utf8Char::from_parts(b"c", 1);
                grid.set_cell(1, 0, &cell);
                let leading = grid.line_text(0);
                assert_eq!(
                    leading.map(|value| value.into_bytes()),
                    Some(Vec::new()),
                    "a leading zero-size cell removed the value"
                );
                let mut grid = standalone_grid(8, 1, 0);
                for (x, bytes) in [b"a", b"b", b"\0", b"d"]
                    .iter()
                    .enumerate()
                {
                    cell.character = Utf8Char::from_parts(*bytes, 1);
                    grid.set_cell(x as u32, 0, &cell);
                }
                let cut = grid.line_text(0);
                assert_eq!(
                    cut.map(|value| value.into_bytes()),
                    Some(b"ab".to_vec()),
                    "an embedded NUL did not end what a reader sees"
                );
            }
        }
    }

    mod packed_storage {
        use super::*;

        /// Given packed and extended cells, when overwritten and moved, then all their attributes survive.
        #[test]
        fn extended_overwrites_and_line_moves_preserve_cells() {
            // Given
            let mut grid = standalone_grid(6, 3, 0);
            let plain = Cell {
                character: Utf8Char::from_byte(b'p'),
                ..GRID_DEFAULT_CELL
            };
            let extended = Cell {
                character: Utf8Char::from_parts("界".as_bytes(), 2),
                foreground: Colour::Rgb(12, 34, 56),
                attributes: CellAttributes::CURLY_UNDERSCORE,
                ..GRID_DEFAULT_CELL
            };
            grid.set_cell(0, 0, &plain);
            grid.set_cell(1, 0, &extended);

            // When
            grid.set_cell(0, 0, &extended);
            grid.set_cell(1, 0, &plain);
            grid.move_lines(1, 0, 1, Colour::Default);

            // Then
            assert_eq!(grid.cell(0, 1), extended, "extended overwrite changed");
            assert_eq!(grid.cell(1, 1), plain, "extended slot did not accept a plain cell");
            assert_eq!(grid.cell(0, 0), GRID_DEFAULT_CELL, "source line was not cleared");
        }
    }

    mod default_grid_cell {
        use super::*;

        /// Given an unwritten grid, when reading a column, then it is a plain default-colour space.
        #[test]
        fn unwritten_columns_use_the_shared_blank_cell() {
            // Given
            let grid = standalone_grid(4, 1, 0);

            // When
            let cell = grid.cell(2, 0);

            // Then
            assert_eq!(cell, GRID_DEFAULT_CELL);
            assert_eq!(
                cell.character
                    .as_bytes(),
                b" "
            );
            assert_eq!(
                cell.character
                    .width(),
                1
            );
            assert_eq!(cell.attributes, CellAttributes::empty());
            assert_eq!(cell.flags, CellFlags::empty());
            assert_eq!([cell.foreground, cell.background, cell.underline_colour], [Colour::Default; 3]);
            assert_eq!(cell.link, None);
            assert_ne!(cell, Cell::default());
        }
    }

    mod line_metadata {
        use super::*;

        /// A written line carrying shell-integration marks and a history timestamp.
        fn marked_grid() -> Grid {
            let mut grid = standalone_grid(4, 3, 0);
            grid.set_cell(0, 1, &GRID_DEFAULT_CELL);
            let line = grid.line_mut(1);
            line.flags = LineFlags::WRAPPED | LineFlags::OSC133;
            line.time = 7;
            line.marks = Osc133Marks {
                prompt_column: 1,
                command_column: 2,
                output_start_column: 3,
                output_end_column: 4,
                exit_status: 255,
            };
            grid
        }

        /// Given a new line, when its metadata is read, then all flags, marks and time are zero.
        #[test]
        fn default_metadata_is_empty() {
            // Given / When
            let line = Line::default();

            // Then
            assert_eq!(line.flags, LineFlags::empty());
            assert_eq!(line.time, 0);
            assert_eq!(
                line.marks
                    .prompt_column,
                0
            );
            assert_eq!(
                line.marks
                    .command_column,
                0
            );
            assert_eq!(
                line.marks
                    .output_start_column,
                0
            );
            assert_eq!(
                line.marks
                    .output_end_column,
                0
            );
            assert_eq!(
                line.marks
                    .exit_status,
                0
            );
        }

        /// Given a marked line, when duplicated and its source cleared, then the copy keeps all metadata.
        #[test]
        fn duplicated_metadata_is_independent_of_the_source() {
            // Given
            let mut source = marked_grid();
            let mut target = Grid::new(Rc::clone(source.utf8()), 4, 1, 0);

            // When
            target.duplicate_lines(0, &source, 1, 1);
            source.empty_line(1, Colour::Default);

            // Then
            let line = target.line(0);
            assert_eq!(line.flags, LineFlags::WRAPPED | LineFlags::OSC133);
            assert_eq!(line.time, 7);
            assert_eq!(
                line.marks
                    .prompt_column,
                1
            );
            assert_eq!(
                line.marks
                    .command_column,
                2
            );
            assert_eq!(
                line.marks
                    .output_start_column,
                3
            );
            assert_eq!(
                line.marks
                    .output_end_column,
                4
            );
            assert_eq!(
                line.marks
                    .exit_status,
                255
            );
            assert_eq!(line.used_cell_count(), 1);
        }

        /// Given a marked wrapped predecessor, when the next line is cleared, then only its wrap flag is removed.
        #[test]
        fn clearing_the_next_line_preserves_shell_marks_and_time() {
            // Given
            let mut grid = marked_grid();

            // When
            grid.clear_lines(2, 1, Colour::Default);

            // Then
            let line = grid.line(1);
            assert_eq!(line.flags, LineFlags::OSC133);
            assert_eq!(line.time, 7);
            assert_eq!(
                line.marks
                    .prompt_column,
                1
            );
            assert_eq!(
                line.marks
                    .command_column,
                2
            );
            assert_eq!(
                line.marks
                    .output_start_column,
                3
            );
            assert_eq!(
                line.marks
                    .output_end_column,
                4
            );
            assert_eq!(
                line.marks
                    .exit_status,
                255
            );
        }

        /// Given a marked destination predecessor, when moved down, then shell marks transfer without wrapping.
        #[test]
        fn moving_a_line_transfers_and_resets_metadata() {
            // Given
            let mut grid = marked_grid();

            // When
            grid.move_lines(2, 1, 1, Colour::Default);

            // Then
            let moved = grid.line(2);
            assert_eq!(moved.flags, LineFlags::OSC133);
            assert_eq!(moved.time, 7);
            assert_eq!(
                moved
                    .marks
                    .exit_status,
                255
            );
            let emptied = grid.line(1);
            assert_eq!(emptied.flags, LineFlags::empty());
            assert_eq!(emptied.time, 0);
            assert_eq!(
                emptied
                    .marks
                    .prompt_column,
                0
            );
            assert_eq!(
                emptied
                    .marks
                    .command_column,
                0
            );
            assert_eq!(
                emptied
                    .marks
                    .output_start_column,
                0
            );
            assert_eq!(
                emptied
                    .marks
                    .output_end_column,
                0
            );
            assert_eq!(
                emptied
                    .marks
                    .exit_status,
                0
            );
        }
    }

    /// Given two grids of one role, when lines are duplicated, then long character bytes survive.
    #[test]
    fn duplicate_lines_keeps_long_characters_of_one_role() {
        // Given
        let core = crate::app::core::test_support::test_core();
        let mut source = Grid::new(Rc::clone(core.utf8()), 4, 1, 0);
        let mut target = Grid::new(Rc::clone(source.utf8()), 4, 1, 0);
        let cell = Cell {
            character: Utf8Char::from_parts("😀".as_bytes(), 2),
            ..GRID_DEFAULT_CELL
        };
        source.set_cell(0, 0, &cell);

        // When
        target.duplicate_lines(0, &source, 0, 1);

        // Then
        assert_eq!(
            target
                .cell(0, 0)
                .character
                .as_bytes(),
            "😀".as_bytes()
        );
    }

    #[test]
    fn empty_and_wrapped_grid_ranges_follow_c_loop_and_line_flags() {
        let mut empty = standalone_grid(0, 0, 0);
        empty.clear_lines(0, u32::MAX, Colour::Default);
        empty.clear(0, 0, 1, 1, Colour::Default);
        empty.move_lines(1, 0, u32::MAX, Colour::Default);
        assert_eq!(
            empty
                .lines
                .len(),
            0
        );

        let mut grid = standalone_grid(4, 5, 0);
        grid.line_mut(2)
            .flags
            .insert(LineFlags::WRAPPED);
        // C's wrapped end is row 1: the loop from row 3 to row 1 is
        // empty, but the predecessor loses its wrap marker.
        grid.clear_lines(3, u32::MAX - 1, Colour::Default);
        assert!(
            !grid
                .line(2)
                .flags
                .contains(LineFlags::WRAPPED)
        );
        grid.line_mut(2)
            .flags
            .insert(LineFlags::WRAPPED);
        grid.clear_lines(3, 0, Colour::Default);
        assert!(
            grid.line(2)
                .flags
                .contains(LineFlags::WRAPPED)
        );
        grid.move_lines(2, 1, u32::MAX, Colour::Default);
        assert!(
            grid.line(2)
                .flags
                .contains(LineFlags::WRAPPED)
        );
    }

    #[test]
    fn attribute_bits_match_tmux() {
        let tmux = [
            (CellAttributes::BRIGHT, 0x1),
            (CellAttributes::DIM, 0x2),
            (CellAttributes::UNDERSCORE, 0x4),
            (CellAttributes::BLINK, 0x8),
            (CellAttributes::REVERSE, 0x10),
            (CellAttributes::HIDDEN, 0x20),
            (CellAttributes::ITALICS, 0x40),
            (CellAttributes::CHARSET, 0x80),
            (CellAttributes::STRIKETHROUGH, 0x100),
            (CellAttributes::DOUBLE_UNDERSCORE, 0x200),
            (CellAttributes::CURLY_UNDERSCORE, 0x400),
            (CellAttributes::DOTTED_UNDERSCORE, 0x800),
            (CellAttributes::DASHED_UNDERSCORE, 0x1000),
            (CellAttributes::OVERLINE, 0x2000),
            (CellAttributes::NO_ATTRIBUTES, 0x4000),
        ];
        for (attribute, bits) in tmux {
            assert_eq!(attribute.bits(), bits, "{attribute:?}");
        }
        assert_eq!(
            CellAttributes::all()
                .iter()
                .count(),
            tmux.len()
        );
        assert_eq!(CellAttributes::ALL_UNDERSCORES.bits(), 0x4 | 0x200 | 0x400 | 0x800 | 0x1000);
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

    /// A cell read back after storing it at the start of a fresh grid, and
    /// whether the grid had to keep it as an extended entry.
    fn store_and_read(cell: &Cell) -> (Cell, bool) {
        let mut grid = standalone_grid(4, 1, 0);
        grid.set_cell(0, 0, cell);
        let read = grid.cell(0, 0);
        let extended = grid
            .line(0)
            .extended_cell_count()
            != 0;
        (read, extended)
    }

    fn default_cell() -> Cell {
        GRID_DEFAULT_CELL
    }

    #[test]
    fn packed_cells_keep_attributes_and_flags() {
        let mut cell = default_cell();
        cell.attributes = CellAttributes::BRIGHT | CellAttributes::CHARSET | CellAttributes::HIDDEN;
        cell.flags = CellFlags::SELECTED | CellFlags::NO_PALETTE;

        let (read, extended) = store_and_read(&cell);
        assert!(!extended);
        assert_eq!(read.attributes, cell.attributes);
        assert_eq!(read.flags, cell.flags);
    }

    /// The palette markers only describe the packed colour bytes, so they are
    /// consumed on read rather than showing up on the cell.
    #[test]
    fn packed_palette_colours_do_not_leak_entry_flags() {
        let mut cell = default_cell();
        cell.foreground = Colour::Palette(200);
        cell.background = Colour::Palette(17);

        let (read, extended) = store_and_read(&cell);
        assert!(!extended);
        assert_eq!(read.flags, CellFlags::empty());
        assert_eq!((read.foreground, read.background), (cell.foreground, cell.background));
    }

    /// Every colour encoding, with RGB sampled.
    fn sample_colours() -> Vec<Colour> {
        use crate::terminal::colour::ThemeColour;
        let mut colours = vec![Colour::Default, Colour::Terminal, Colour::Unset];
        colours.extend(AnsiColour::ALL.map(Colour::Basic));
        colours.extend(AnsiColour::ALL.map(Colour::Bright));
        colours.extend((0..=255).map(Colour::Palette));
        colours.extend(ThemeColour::ALL.map(Colour::Theme));
        colours.extend(
            [(0, 0, 0), (0xff, 0xff, 0xff), (0x12, 0x34, 0x56)]
                .map(|(red, green, blue)| Colour::Rgb(red, green, blue)),
        );
        colours
    }

    #[test]
    fn every_colour_survives_packed_and_extended_storage() {
        for colour in sample_colours() {
            // As in tmux, whose -1 has the RGB and theme flag bits set.
            let wide = matches!(colour, Colour::Rgb(..) | Colour::Theme(_) | Colour::Unset);

            let mut cell = default_cell();
            cell.foreground = colour;
            cell.background = colour;
            let (read, extended) = store_and_read(&cell);
            assert_eq!(
                (read.foreground, read.background, read.underline_colour),
                (colour, colour, Colour::Default),
                "{colour:?}"
            );
            assert_eq!(extended, wide, "{colour:?}");

            // Any underline colour but the default needs an extended entry.
            let mut cell = default_cell();
            cell.underline_colour = colour;
            let (read, extended) = store_and_read(&cell);
            assert_eq!(read.underline_colour, colour, "{colour:?}");
            assert_eq!(extended, colour != Colour::Default, "{colour:?}");
        }
    }

    /// tmux keeps its -1 whole in an extended entry.
    #[test]
    fn unset_is_kept_whole_in_an_extended_entry() {
        let mut cell = default_cell();
        cell.foreground = Colour::Unset;
        cell.background = Colour::Unset;
        cell.underline_colour = Colour::Unset;
        let mut grid = standalone_grid(4, 1, 0);
        grid.set_cell(0, 0, &cell);
        let entry = grid
            .line(0)
            .extended[0];
        let read = grid.cell(0, 0);
        assert_eq!(
            (entry.foreground, entry.background, entry.underline_colour),
            (Colour::Unset, Colour::Unset, Colour::Unset)
        );
        assert_eq!(
            (read.foreground, read.background, read.underline_colour),
            (Colour::Unset, Colour::Unset, Colour::Unset)
        );
    }

    /// `capture-pane -e` prints tmux's -1 as the default colours: SGR 39, 49
    /// and 59, since its theme flag bit sends it down the theme path.
    #[test]
    fn unset_is_captured_as_the_default_colours() {
        let mut last = default_cell();
        last.foreground = Colour::Basic(AnsiColour::Red);
        last.background = Colour::Basic(AnsiColour::Red);
        last.underline_colour = Colour::Palette(3);
        let mut cell = default_cell();
        cell.foreground = Colour::Unset;
        cell.background = Colour::Unset;
        cell.underline_colour = Colour::Unset;

        let mut has_link = false;
        let code = escape_sequences_between(&last, &cell, false, None, &mut has_link);
        assert_eq!(code, b"\x1b[39m\x1b[49m\x1b[59m");
    }

    #[test]
    fn cleared_cells_keep_their_background() {
        for colour in sample_colours() {
            let mut grid = standalone_grid(4, 1, 0);
            grid.set_cell(3, 0, &default_cell());
            grid.clear(1, 0, 1, 1, colour);
            let read = grid.cell(1, 0);
            assert_eq!((read.foreground, read.background), (Colour::Default, colour), "{colour:?}");
        }
    }

    #[test]
    fn extended_cells_keep_attributes_and_flags() {
        // Attributes above 0xff do not fit the packed entry's one byte.
        let mut cell = default_cell();
        cell.attributes = CellAttributes::DOUBLE_UNDERSCORE | CellAttributes::OVERLINE | CellAttributes::DIM;
        cell.flags = CellFlags::SELECTED | CellFlags::NO_PALETTE;

        let (read, extended) = store_and_read(&cell);
        assert!(extended);
        assert_eq!(read.attributes, cell.attributes);
        assert_eq!(read.flags, cell.flags);
    }

    #[test]
    fn the_cleared_flag_is_not_stored() {
        for attr in [CellAttributes::BRIGHT, CellAttributes::DASHED_UNDERSCORE] {
            let mut cell = default_cell();
            cell.attributes = attr;
            cell.flags = CellFlags::CLEARED | CellFlags::NO_PALETTE;

            let (read, _) = store_and_read(&cell);
            assert_eq!(read.flags, CellFlags::NO_PALETTE, "{attr:?}");
        }
    }

    #[test]
    fn tab_cells_keep_the_tab_flag_and_width() {
        let mut cell = default_cell();
        cell.set_tab(4);

        let (read, extended) = store_and_read(&cell);
        assert!(extended);
        assert_eq!(read.flags, CellFlags::TAB);
        assert_eq!(
            read.character
                .width(),
            4
        );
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

    #[test]
    fn a_cell_link_survives_extended_storage() {
        let mut cell = default_cell();
        cell.link = LinkId::try_from(7).ok();

        let mut grid = standalone_grid(4, 1, 0);
        grid.set_cell(0, 0, &cell);
        let line = grid
            .line(0)
            .clone();
        let read = grid.cell(0, 0);
        let stored_link = line.extended[0].link;
        let line_flags = line.flags;
        assert_eq!(read.link, cell.link);
        // The extended entry holds the link and the line is marked linked.
        assert_eq!(stored_link, cell.link);
        assert!(line_flags.contains(LineFlags::HYPERLINK));

        // A cell without a link stays packed and reads back without one.
        let (read, extended) = store_and_read(&default_cell());
        assert_eq!((read.link, extended), (None, false));
    }

    mod storage_snapshot {
        //! Differential corpus for the line storage.
        //!
        //! One scenario drives the public grid functions through cell writes (ASCII,
        //! wide with padding, combining, extended attributes and colours, links,
        //! tabs, cleared cells), area and line clears, cell and line moves, history
        //! scrolling, collection, trimming and removal, scroll regions, line
        //! duplication, reflow narrower and wider, and height changes. After each of
        //! its 19 steps it records every observable result: the grid counters, each
        //! line's flags, time and cell counts, every stored cell as `grid_get_cell`
        //! returns it, line length and limit, and `grid_string_cells` output plain,
        //! with escaped sequences, and with empty cells trimmed.
        //!
        //! The digest was taken on the C-layout storage (raw `linedata`, `celldata`
        //! and `extddata` arrays) before lines became owned vectors; the
        //! representation change must leave it untouched.

        use super::super::test_support::standalone_grid;
        use super::super::*;
        use crate::terminal::colour::AnsiColour;
        use core::fmt::Write as _;

        /// SHA-256 of the recorded corpus (1,370 lines of text, 19 steps).
        const CORPUS_SHA256: &str = "5916deb80a1c78d4203a4c59d3b7c7de22ecd7245e6347800116aec031613e75";

        fn cell_with(bytes: &[u8], width: u8) -> Cell {
            let mut cell = GRID_DEFAULT_CELL;
            cell.character = Utf8Char::from_parts(bytes, width);
            cell
        }

        /// The per-line counts: columns used, cells stored and extended cells.
        fn line_counts(grid: &Grid, y: u32) -> (u32, u32, u32) {
            let line = grid.line(y);
            (line.used_cell_count(), line.stored_cell_count(), line.extended_cell_count())
        }

        fn line_string(grid: &mut Grid, y: u32, flags: GridStringFlags) -> String {
            let mut last_cell = DEFAULT_CELL;
            let width = grid.width;
            let bytes = grid.string_cells(0, y, width + 4, Some(&mut last_cell), flags, None);
            // Not `str::escape_debug`: newer std also escapes combining marks, which
            // would make the recorded digest depend on the toolchain.
            let mut escaped = String::new();
            for character in String::from_utf8_lossy(&bytes).chars() {
                if character.is_control() || matches!(character, '\\' | '\'' | '"') {
                    escaped.extend(character.escape_default());
                } else {
                    escaped.push(character);
                }
            }
            escaped
        }

        fn record(out: &mut String, label: &str, grid: &mut Grid) {
            writeln!(
                    out,
                    "== {label}: sx={} sy={} hsize={} hscrolled={} hlimit={} flags={} added={} collected={} generation={}",
                    grid.width, grid.height, grid.history_size, grid.history_scrolled, grid.history_limit,
                    grid.flags.bits(), grid.scroll_added, grid.scroll_collected, grid.scroll_generation
                )
                .unwrap();
            for y in 0..grid.history_size + grid.height {
                let line = grid.line(y);
                let (used, size, extended) = line_counts(grid, y);
                writeln!(
                        out,
                        "line {y}: flags={:#x} time={} used={used} size={size} extended={extended} length={} limit={}",
                        line.flags.bits(), line.time, grid.line_length(y), grid.line_limit(y)
                    )
                    .unwrap();
                for x in 0..size {
                    let cell = grid.cell(x, y);
                    writeln!(
                        out,
                        "  {x}: {:02x?} w={} attr={:#x} flags={:#x} fg={} bg={} us={} link={}",
                        cell.character
                            .as_bytes(),
                        cell.character
                            .width(),
                        cell.attributes
                            .bits(),
                        cell.flags
                            .bits(),
                        i32::from(cell.foreground),
                        i32::from(cell.background),
                        i32::from(cell.underline_colour),
                        cell.link
                            .map_or(0, u32::from)
                    )
                    .unwrap();
                }
                writeln!(out, "  plain: {}", line_string(grid, y, GridStringFlags::empty())).unwrap();
                writeln!(
                    out,
                    "  sequences: {}",
                    line_string(grid, y, GridStringFlags::WITH_SEQUENCES | GridStringFlags::ESCAPE_SEQUENCES,)
                )
                .unwrap();
                writeln!(
                    out,
                    "  trimmed: {}",
                    line_string(grid, y, GridStringFlags::EMPTY_CELLS | GridStringFlags::TRIM_SPACES,)
                )
                .unwrap();
            }
        }

        fn write_text(grid: &mut Grid, x: u32, y: u32, cell: &Cell, text: &[u8]) {
            grid.set_cells(x, y, cell, text);
        }

        /// The history bookkeeping `screen_resize_y` does around the grid calls.
        fn resize_height(grid: &mut Grid, sy: u32) {
            let old = grid.height;
            if sy < old {
                grid.history_scrolled += old - sy;
                grid.history_size += old - sy;
            }
            grid.set_line_count(grid.history_size + sy);
            if sy > old {
                let needed = sy - old;
                let available = grid
                    .history_scrolled
                    .min(needed);
                grid.history_scrolled -= available;
                grid.history_size -= available;
                for y in grid.history_size + sy - (needed - available)..grid.history_size + sy {
                    grid.empty_line(y, Colour::Default);
                }
            }
            grid.height = sy;
        }

        fn scenario(core: &CoreState, out: &mut String) {
            let mut grid = standalone_grid(8, 4, 6);
            let plain = GRID_DEFAULT_CELL;

            // Step 1: every kind of cell.
            write_text(&mut grid, 0, 0, &plain, b"hello");
            grid.set_cell(5, 0, &cell_with("世".as_bytes(), 2));
            grid.set_padding(6, 0, Colour::Default);
            grid.set_cell(0, 1, &cell_with("e\u{301}".as_bytes(), 1));
            let mut overline = cell_with(b"o", 1);
            overline.attributes = CellAttributes::OVERLINE | CellAttributes::BRIGHT;
            grid.set_cell(1, 1, &overline);
            let mut rgb = cell_with(b"r", 1);
            rgb.foreground = Colour::Rgb(1, 2, 3);
            grid.set_cell(2, 1, &rgb);
            let mut palette = cell_with(b"p", 1);
            palette.background = Colour::Palette(200);
            palette.foreground = Colour::Bright(AnsiColour::Green);
            grid.set_cell(3, 1, &palette);
            let mut underline = cell_with(b"u", 1);
            underline.attributes = CellAttributes::CURLY_UNDERSCORE;
            underline.underline_colour = Colour::Palette(9);
            grid.set_cell(4, 1, &underline);
            let mut linked = cell_with(b"l", 1);
            linked.link = LinkId::try_from(3).ok();
            grid.set_cell(5, 1, &linked);
            let mut tab = plain;
            tab.set_tab(2);
            grid.set_cell(6, 1, &tab);
            grid.set_padding(7, 1, Colour::Default);
            let mut basic = plain;
            basic.foreground = Colour::Basic(AnsiColour::Red);
            basic.attributes = CellAttributes::BRIGHT | CellAttributes::CHARSET;
            write_text(&mut grid, 0, 2, &basic, b"abc\\q");
            let mut cleared = cell_with(b" ", 1);
            cleared.flags = CellFlags::CLEARED;
            grid.set_cell(5, 2, &cleared);
            let mut extended_text = plain;
            extended_text.foreground = Colour::Rgb(9, 8, 7);
            write_text(&mut grid, 1, 3, &extended_text, b"xyz");
            record(out, "filled", &mut grid);

            // Step 2: area clears in default, palette and RGB backgrounds.
            grid.clear(2, 1, 3, 1, Colour::Palette(5));
            grid.clear(1, 2, 2, 1, Colour::Rgb(4, 5, 6));
            grid.clear(6, 0, 4, 1, Colour::Default);
            grid.clear(0, 3, 8, 1, Colour::Basic(AnsiColour::Blue));
            record(out, "cleared", &mut grid);

            // Step 3: cell moves both ways.
            grid.move_cells(3, 0, 0, 4, Colour::Basic(AnsiColour::Blue));
            grid.move_cells(0, 2, 1, 5, Colour::Default);
            record(out, "cells moved", &mut grid);

            // Step 4: overlapping line moves down and up.
            grid.move_lines(1, 0, 2, Colour::Palette(9));
            grid.move_lines(0, 2, 2, Colour::Default);
            record(out, "lines moved", &mut grid);

            // Step 5: history scrolling past the limit, collecting as tmux does.
            for row in 0..10u8 {
                let y = grid.history_size + grid.height - 1;
                let mut row_cell = plain;
                if row % 3 == 0 {
                    row_cell.foreground = Colour::Rgb(row, 0, 0);
                }
                write_text(&mut grid, 0, y, &row_cell, &[b'r', b'0' + row, b' ', b'x']);
                if row % 2 != 0 {
                    grid.line_mut(y)
                        .flags
                        .insert(LineFlags::WRAPPED);
                }
                let bg = if row % 2 == 0 {
                    Colour::Default
                } else {
                    Colour::Palette(2)
                };
                if grid.history_size >= grid.history_limit {
                    grid.collect_history(false);
                }
                grid.scroll_history(core, bg);
            }
            assert_eq!((grid.history_size, grid.scroll_added, grid.scroll_collected), (6, 10, 4));
            record(out, "scrolled", &mut grid);

            // Step 6: a scroll region moving its top line into history.
            let history_size = grid.history_size;
            write_text(&mut grid, 0, history_size + 1, &basic, b"region");
            grid.scroll_history_region(core, history_size + 1, history_size + 3, Colour::Rgb(7, 7, 7));
            record(out, "scroll region", &mut grid);

            // Step 7: collect everything above the limit.
            grid.collect_history(true);
            record(out, "collected", &mut grid);

            // Step 8: duplicate the visible lines into another grid.
            let mut copy = Grid::new(Rc::clone(grid.utf8()), 8, 4, 0);
            copy.duplicate_lines(0, &grid, grid.history_size, 4);
            record(out, "duplicate", &mut copy);
            let mut again = Grid::new(Rc::clone(copy.utf8()), 8, 4, 0);
            again.duplicate_lines(0, &copy, 0, 4);
            assert!(copy.has_same_cells(&again));
            writeln!(out, "compare: {}", i32::from(!copy.has_same_cells(&again))).unwrap();
            drop(again);

            // Step 9: wrap positions before reflowing.
            for (x, y) in [(0, 0), (2, 3), (7, grid.history_size + 1)] {
                let (wx, wy) = grid.wrap_position(x, y);
                let (ux, uy) = grid.unwrap_position(wx, wy);
                writeln!(out, "wrap {x},{y} -> {},{wy} -> {ux},{uy}", wx.unwrap_or(u32::MAX)).unwrap();
            }

            // Steps 10-12: reflow narrower, wider, and back.
            for sx in [5, 11, 8] {
                grid.width = sx;
                grid.reflow(sx);
                record(out, &format!("reflow {sx}"), &mut grid);
            }

            // Steps 13-14: shrink then grow the height.
            resize_height(&mut grid, 2);
            record(out, "height 2", &mut grid);
            resize_height(&mut grid, 6);
            record(out, "height 6", &mut grid);

            // Step 15: remove history from the bottom, as resize-pane -T does.
            grid.remove_history(1);
            record(out, "history removed", &mut grid);

            // Step 16: clear whole lines to a colour.
            let history_size = grid.history_size;
            grid.clear_lines(history_size, 2, Colour::Palette(4));
            record(out, "lines cleared", &mut grid);

            // Step 17: an extended line compacted on the way into history.
            let y = grid.history_size;
            grid.set_cell(0, y, &overline);
            grid.set_cell(0, y, &plain);
            grid.set_cell(1, y, &rgb);
            grid.scroll_history(core, Colour::Default);
            record(out, "compacted", &mut grid);

            // Step 18: clear the history.
            grid.clear_history();
            record(out, "history cleared", &mut grid);

            // Step 19: a zero-height grid grows lines through reflow.
            let mut empty = standalone_grid(3, 0, 0);
            empty.reflow(2);
            record(out, "empty reflow", &mut empty);
            drop(empty);

            drop(copy);
            drop(grid);
        }

        fn sha256_hex(data: &[u8]) -> String {
            // Wraps like C: SHA-256 addition is modulo 2^32.
            const ROUND: [u32; 64] = [
                0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
                0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
                0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
                0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
                0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
                0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
                0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
                0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
            ];
            let mut state: [u32; 8] =
                [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
            let mut message = data.to_vec();
            message.push(0x80);
            while message.len() % 64 != 56 {
                message.push(0);
            }
            message.extend_from_slice(&(data.len() as u64 * 8).to_be_bytes());
            for block in message
                .as_chunks::<64>()
                .0
            {
                let mut words = [0u32; 64];
                for (word, bytes) in words
                    .iter_mut()
                    .zip(
                        block
                            .as_chunks::<4>()
                            .0,
                    )
                {
                    *word = u32::from_be_bytes(*bytes);
                }
                for i in 16..64 {
                    let s0 =
                        words[i - 15].rotate_right(7) ^ words[i - 15].rotate_right(18) ^ (words[i - 15] >> 3);
                    let s1 =
                        words[i - 2].rotate_right(17) ^ words[i - 2].rotate_right(19) ^ (words[i - 2] >> 10);
                    words[i] = words[i - 16]
                        .wrapping_add(s0)
                        .wrapping_add(words[i - 7])
                        .wrapping_add(s1);
                }
                let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
                for i in 0..64 {
                    let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                    let choice = (e & f) ^ (!e & g);
                    let t1 = h
                        .wrapping_add(s1)
                        .wrapping_add(choice)
                        .wrapping_add(ROUND[i])
                        .wrapping_add(words[i]);
                    let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                    let majority = (a & b) ^ (a & c) ^ (b & c);
                    h = g;
                    g = f;
                    f = e;
                    e = d.wrapping_add(t1);
                    d = c;
                    c = b;
                    b = a;
                    a = t1.wrapping_add(s0.wrapping_add(majority));
                }
                for (word, add) in state
                    .iter_mut()
                    .zip([a, b, c, d, e, f, g, h])
                {
                    *word = word.wrapping_add(add);
                }
            }
            state
                .iter()
                .map(|word| format!("{word:08x}"))
                .collect()
        }

        /// SHA-256 of the reflow corpus taken before reflow moved from line
        /// pointers to line indices.
        const REFLOW_SHA256: &str = "24082cd18c410e00c5d8b45956cdd005670e4d013abdb419ab4431aaa31e8147";

        /// Lines that exercise every reflow path: plain, wrapped chains (with an
        /// empty wrapped line inside), wide characters and tabs (extended lines),
        /// and history with a scrolled-back position.
        fn reflow_scenario(core: &CoreState, out: &mut String) {
            let mut grid = standalone_grid(10, 6, 40);
            let plain = GRID_DEFAULT_CELL;
            let wide = cell_with("世".as_bytes(), 2);
            let rows: [&[u8]; 6] = [
                b"short",
                b"exactly-10",
                b"wrapped-start",
                b"",
                b"tail",
                b"a much longer line that wraps several times",
            ];
            // Each row is written to the top visible line and scrolled into history.
            for (row, text) in rows
                .iter()
                .enumerate()
            {
                let y = grid.history_size;
                write_text(&mut grid, 0, y, &plain, text);
                if (2..=4).contains(&row) {
                    grid.line_mut(y)
                        .flags
                        .insert(LineFlags::WRAPPED);
                }
                grid.scroll_history(core, Colour::Default);
            }
            for y in 0..3 {
                let y = grid.history_size + y;
                write_text(&mut grid, 0, y, &plain, b"ab");
                for x in 0..3 {
                    grid.set_cell(2 + x * 2, y, &wide);
                    grid.set_padding(3 + x * 2, y, Colour::Default);
                }
                if y == grid.history_size {
                    let mut tab = plain;
                    tab.set_tab(2);
                    grid.set_cell(8, y, &tab);
                    grid.set_padding(9, y, Colour::Default);
                }
                if y != grid.history_size + 2 {
                    grid.line_mut(y)
                        .flags
                        .insert(LineFlags::WRAPPED);
                }
            }
            let visible_y = grid.history_size + 3;
            write_text(&mut grid, 0, visible_y, &plain, b"visible");
            grid.history_scrolled = 4;
            record(out, "start", &mut grid);
            for sx in (1..=14).chain([7, 10]) {
                grid.width = sx;
                grid.reflow(sx);
                record(out, &format!("reflow {sx}"), &mut grid);
            }
            drop(grid);
        }

        /// SHA-256 of the string corpus taken while the strings were still
        /// assembled with `strlcat` into fixed C buffers.
        const STRINGS_SHA256: &str = "952509fd473bc3030d52091d82c3acd083ddd86c954f9c99b36a79ff7c930a84";

        fn line_flags_text(flags: i32) -> Vec<u8> {
            LineFlags::from_bits_retain(flags as u16)
                .names()
                .into_bytes()
        }

        fn cell_flags_text(flags: CellFlags) -> Vec<u8> {
            flags
                .names()
                .into_bytes()
        }

        fn attributes_text(attributes: CellAttributes) -> Vec<u8> {
            attributes
                .names()
                .into_bytes()
        }

        fn sgr_code(last: &Cell, cell: &Cell, flags: GridStringFlags) -> Vec<u8> {
            let escape = flags.contains(GridStringFlags::ESCAPE_SEQUENCES);
            let mut has_link = false;
            escape_sequences_between(last, cell, escape, None, &mut has_link)
        }

        /// Every flag and attribute name list, and the SGR code between pairs
        /// of sampled cells, plain and escaped.
        fn strings_corpus() -> String {
            let mut out = String::new();
            for flags in 0..0x200 {
                let text = line_flags_text(flags);
                writeln!(out, "line {flags:#x}: {}", String::from_utf8_lossy(&text)).unwrap();
            }
            for bits in 0..=u8::MAX {
                let text = cell_flags_text(CellFlags::from_bits_retain(bits));
                writeln!(out, "cell {bits:#x}: {}", String::from_utf8_lossy(&text)).unwrap();
            }
            for bits in 0..0x8000 {
                let text = attributes_text(CellAttributes::from_bits_retain(bits));
                writeln!(out, "attr {bits:#x}: {}", String::from_utf8_lossy(&text)).unwrap();
            }
            let attribute_samples = [
                CellAttributes::empty(),
                CellAttributes::BRIGHT | CellAttributes::ITALICS,
                CellAttributes::CHARSET,
                CellAttributes::all(),
                CellAttributes::CURLY_UNDERSCORE | CellAttributes::OVERLINE,
            ];
            let colour_samples = [
                Colour::Default,
                Colour::Terminal,
                Colour::Unset,
                Colour::Basic(AnsiColour::Red),
                Colour::Bright(AnsiColour::Cyan),
                Colour::Palette(200),
                Colour::Rgb(1, 2, 3),
                Colour::Theme(crate::terminal::colour::ThemeColour::ALL[0]),
            ];
            let mut cells = Vec::new();
            for attributes in attribute_samples {
                for (i, colour) in colour_samples
                    .into_iter()
                    .enumerate()
                {
                    let mut cell = GRID_DEFAULT_CELL;
                    cell.attributes = attributes;
                    cell.foreground = colour;
                    cell.background = colour_samples[(i + 3) % colour_samples.len()];
                    cell.underline_colour = colour_samples[(i + 5) % colour_samples.len()];
                    cells.push(cell);
                }
            }
            for (a, last) in cells
                .iter()
                .enumerate()
            {
                for (b, cell) in cells
                    .iter()
                    .enumerate()
                {
                    for flags in [GridStringFlags::empty(), GridStringFlags::ESCAPE_SEQUENCES] {
                        let code = sgr_code(last, cell, flags);
                        writeln!(out, "code {a}->{b} {}: {:?}", flags.bits(), bstr::BStr::new(&code)).unwrap();
                    }
                }
            }
            out
        }

        #[test]
        fn strings_corpus_matches_the_recorded_digest() {
            let out = strings_corpus();
            assert_eq!(sha256_hex(out.as_bytes()), STRINGS_SHA256);
        }

        #[test]
        fn reflow_corpus_matches_the_recorded_digest() {
            let _core = crate::app::core::test_support::test_core();
            let mut out = String::new();
            reflow_scenario(&_core, &mut out);
            assert_eq!(sha256_hex(out.as_bytes()), REFLOW_SHA256);
        }

        #[test]
        fn sha256_matches_the_standard_vector() {
            assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        }

        #[test]
        fn storage_corpus_matches_the_c_layout_digest() {
            let _core = crate::app::core::test_support::test_core();
            let mut out = String::new();
            scenario(&_core, &mut out);
            // A few results spelled out, so a digest change points somewhere.
            assert!(
                out.contains("line 0: flags=0x2 time=0 used=7 size=8 extended=1 length=7 limit=5\n"),
                "{out}"
            );
            assert!(
                out.contains("line 1: flags=0x102 time=0 used=8 size=8 extended=6 length=8 limit=6\n"),
                "{out}"
            );
            assert!(out.contains("  plain: hello世\n"), "{out}");
            assert!(
                out.contains(
                    "== collected: sx=8 sy=4 hsize=6 hscrolled=6 hlimit=6 flags=1 added=11 collected=5"
                ),
                "{out}"
            );
            assert!(out.contains("== reflow 5: sx=5 sy=4 hsize=7 hscrolled=7"), "{out}");
            assert_eq!(
                out.lines()
                    .count(),
                1370
            );
            assert_eq!(sha256_hex(out.as_bytes()), CORPUS_SHA256);
        }
    }
}
