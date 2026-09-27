use core::ffi::{CStr, c_char};
use std::ffi::CString;
use std::{mem, ptr};

use smallvec::{SmallVec, smallvec};

use crate::app::server::current_time;
use crate::app::tmux::start_time;
use crate::platform::xmalloc::xmemdup;
use crate::terminal::colour::{AnsiColour, Colour};
use crate::terminal::hyperlinks::{LinkId, hyperlinks_get};
pub use crate::terminal::screen::Screen;
use crate::terminal::utf8::{
    Utf8Char, utf8_build_one, utf8_cstrhas, utf8_from_data, utf8_has_whitespace, utf8_to_data,
};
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
/// One screen cell as the grid hands it out (tmux `struct grid_cell`): a
/// character with its attributes, flags, colours and hyperlink.
///
/// Cell equality is [`grid_cells_equal`], not a derived `PartialEq`: it ignores
/// `CLEARED` and the underline colour.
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
}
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
#[derive(Default)]
pub struct Grid {
    pub flags: GridFlags,
    pub width: u32,
    pub height: u32,
    pub history_scrolled: u32,
    pub history_size: u32,
    pub history_limit: u32,
    pub scroll_added: u32,
    pub scroll_collected: u32,
    pub scroll_generation: u32,
    /// Every line, history first. A `Vec` rather than a `VecDeque`: callers
    /// still hold `*mut Line` across grid calls, which `Vec` keeps valid until it
    /// reallocates, exactly as tmux's `linedata` array did; history is trimmed
    /// in batches of a tenth of the limit, as tmux's `memmove` does.
    ///
    /// Like tmux's allocation it can run past `history_size + height`: history
    /// removal empties lines without shrinking it. Lines past the end are always
    /// empty.
    lines: Vec<Line>,
}
impl Grid {
    pub(crate) fn new(width: u32, height: u32, history_limit: u32) -> Self {
        Self {
            width,
            height,
            flags: if history_limit != 0 {
                GridFlags::HISTORY
            } else {
                GridFlags::empty()
            },
            history_limit,
            lines: vec![Line::default(); height as usize],
            ..Self::default()
        }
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
    pub time: u32,
    pub marks: Osc133Marks,
    pub flags: LineFlags,
}
impl Line {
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
    /// The character of an extended `cell` as a `utf8_char`, or its width for a
    /// tab cell.
    #[inline]
    pub fn extended_character(&self, cell: &PackedCell) -> utf8_char {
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
    /// The character as a `utf8_char`, or the width of a tab cell.
    character: utf8_char,
    attributes: CellAttributes,
    flags: CellFlags,
    foreground: Colour,
    background: Colour,
    underline_colour: Colour,
    link: Option<LinkId>,
}
pub type utf8_char = u32;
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
}
pub use crate::platform::libc_bindings::UINT_MAX;
pub const GRID_STRING_WITH_SEQUENCES: i32 = 0x1;
pub const GRID_STRING_ESCAPE_SEQUENCES: i32 = 0x2;
pub const GRID_STRING_TRIM_SPACES: i32 = 0x4;
pub const GRID_STRING_EMPTY_CELLS: i32 = 0x10;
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
pub static grid_default_cell: Cell = DEFAULT_CELL;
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
/// tmux's consistency check, which only does anything in its debug builds.
pub fn grid_check_is_clear(_gd: *mut Grid) {}
fn grid_store_cell(entry: &mut PackedCell, cell: &Cell, character: u8) {
    entry.flags = cell
        .flags
        .difference(CellFlags::CLEARED);
    let (fg, fg_is_palette) = packed_colour(cell.foreground);
    entry.payload[PackedCell::FOREGROUND] = fg;
    if fg_is_palette {
        entry
            .flags
            .insert(CellFlags::FOREGROUND_256);
    }
    let (bg, bg_is_palette) = packed_colour(cell.background);
    entry.payload[PackedCell::BACKGROUND] = bg;
    if bg_is_palette {
        entry
            .flags
            .insert(CellFlags::BACKGROUND_256);
    }
    entry.payload[PackedCell::ATTRIBUTES] = cell
        .attributes
        .bits() as u8;
    entry.payload[PackedCell::CHARACTER] = character;
}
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
fn grid_need_extended_cell(entry: &PackedCell, cell: &Cell) -> bool {
    entry.is_extended()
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
    fn store_extended_cell(&mut self, x: usize, cell: &Cell) -> &mut ExtendedCell {
        let flags = cell
            .flags
            .difference(CellFlags::CLEARED);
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
        if cell
            .link
            .is_some()
        {
            self.flags
                .insert(LineFlags::HYPERLINK);
        }
        let character = if cell
            .flags
            .contains(CellFlags::TAB)
        {
            utf8_char::from(
                cell.character
                    .width(),
            )
        } else {
            let mut packed: utf8_char = 0;
            // SAFETY: both pointers come from live references.
            unsafe { utf8_from_data(&cell.character, &mut packed) };
            packed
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
            link: cell.link,
        };
        extended
    }
    /// Clears column `x` to a space in `background`. The column keeps its
    /// extended cell for reuse unless it was `moved`: then another column now
    /// refers to that cell.
    fn clear_cell(&mut self, x: usize, background: Colour, moved: bool) {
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
            let extended = self.store_extended_cell(x, &CLEARED_CELL);
            if background != Colour::Default {
                extended.background = background;
            }
        } else if background != Colour::Default {
            if colour_needs_extended_cell(background) {
                self.new_extended_cell(x, self.cells[x].flags);
                self.store_extended_cell(x, &CLEARED_CELL)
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
    /// The cell at stored column `x`.
    fn cell(&self, x: u32) -> Cell {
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
            grid_set_tab(&mut cell, extended.character);
        } else {
            // SAFETY: the pointer comes from a live reference.
            unsafe { utf8_to_data(extended.character, &mut cell.character) };
        }
        cell
    }
    /// Stamps the line with the current time: seconds since the server
    /// started, plus one so that zero can mean no time.
    fn set_time(&mut self) {
        // SAFETY: the clocks are only written by the single role thread.
        let (now, started) = unsafe { (current_time, start_time.tv_sec) };
        self.time = if now == 0 { 0 } else { (now - started + 1) as u32 };
    }
}
/// Drops extended cells no column refers to any more, keeping column order.
fn grid_compact_line(line: &mut Line) {
    if line
        .extended
        .is_empty()
    {
        return;
    }
    let mut compacted = Vec::new();
    for entry in &mut line.cells {
        if entry.is_extended() {
            compacted.push(line.extended[entry.extended_index()]);
            entry.set_extended_index(compacted.len() - 1);
        }
    }
    line.extended = compacted;
}
impl Grid {
    /// Whether line `y` is in use; tmux logs `caller` for one that is not.
    fn has_line(&self, caller: &str, y: u32) -> bool {
        if y >= self.history_size + self.height {
            crate::log_debug!("{caller}: y out of range: {y}");
            return false;
        }
        true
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
        let line = self.line_mut(y);
        line.cells
            .resize(width as usize, PackedCell::default());
        for x in stored..width {
            line.clear_cell(x as usize, background, false);
        }
    }
    /// Empties line `y`, filling it with `background` unless that is the
    /// default.
    fn empty_line(&mut self, y: u32, background: Colour) {
        *self.line_mut(y) = Line::default();
        if !background.is_default_or_terminal() {
            self.expand_line(y, self.width, background);
        }
    }
    /// The cell at column `x` of line `y`: the default cell for a line out of
    /// range or a column past the stored ones.
    pub(crate) fn cell(&self, x: u32, y: u32) -> Cell {
        if !self.has_line("grid_get_cell", y)
            || x >= self
                .line(y)
                .stored_cell_count()
        {
            return DEFAULT_CELL;
        }
        self.line(y)
            .cell(x)
    }
    pub(crate) fn set_cell(&mut self, x: u32, y: u32, cell: &Cell) {
        if !self.has_line("grid_set_cell", y) {
            return;
        }
        let end = x + 1;
        self.expand_line(y, end, Colour::Default);
        let line = self.line_mut(y);
        line.extend_used(end);
        let column = x as usize;
        if grid_need_extended_cell(&line.cells[column], cell) {
            line.store_extended_cell(column, cell);
        } else {
            grid_store_cell(
                &mut line.cells[column],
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
    fn trim_history(&mut self, count: u32) {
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
    fn clear_lines(&mut self, first: u32, count: u32, background: Colour) {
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
                .flags
                .remove(LineFlags::WRAPPED);
        }
    }
    /// Moves `count` columns of line `y` from `source` to `destination`,
    /// clearing the columns left behind to `background`.
    fn move_cells(&mut self, destination: u32, source: u32, y: u32, count: u32, background: Colour) {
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
        let line = self.line_mut(y);
        line.cells
            .copy_within(source as usize..source_end as usize, destination as usize);
        line.extend_used(destination_end);
        let moved_to = destination..destination_end;
        for x in source..source_end {
            if !moved_to.contains(&x) {
                line.clear_cell(x as usize, background, true);
            }
        }
    }
}
pub unsafe fn grid_get_line(gd: *mut Grid, y: u32) -> *mut Line {
    (*gd).line_mut(y)
}
/// When the line was last written to the bottom of history, or zero if it
/// never was.
pub unsafe fn grid_line_time(gl: *const Line) -> i64 {
    let time = (*gl).time;
    if time == 0 {
        return 0;
    }
    start_time.tv_sec + i64::from(time) - 1
}
/// Sets the number of lines stored; lines it adds are empty.
pub unsafe fn grid_adjust_lines(gd: *mut Grid, count: u32) {
    (*gd).set_line_count(count);
}
pub unsafe fn grid_cells_look_equal(gc1: *const Cell, gc2: *const Cell) -> i32 {
    let (first, second) = (&*gc1, &*gc2);
    let looks_equal = first.foreground == second.foreground
        && first.background == second.background
        && first.attributes == second.attributes
        && first
            .flags
            .difference(CellFlags::CLEARED)
            == second
                .flags
                .difference(CellFlags::CLEARED)
        && first.link == second.link;
    looks_equal.into()
}
pub unsafe fn grid_cells_equal(gc1: *const Cell, gc2: *const Cell) -> i32 {
    let (first, second) = (&*gc1, &*gc2);
    let equal = grid_cells_look_equal(gc1, gc2) != 0
        && first
            .character
            .width()
            == second
                .character
                .width()
        && first
            .character
            .as_bytes()
            == second
                .character
                .as_bytes();
    equal.into()
}
/// Makes `cell` a tab `width` columns wide.
pub fn grid_set_tab(cell: &mut Cell, width: u32) {
    cell.flags
        .insert(CellFlags::TAB);
    cell.flags
        .remove(CellFlags::PADDING);
    // A tab cell is `width` spaces, as many columns wide as it has bytes.
    cell.character =
        Utf8Char::from_parts(&[b' '; Utf8Char::CAPACITY][..width as usize], u8::try_from(width).unwrap());
}
/// A new grid for [`grid_destroy`] to free.
pub fn grid_create(sx: u32, sy: u32, hlimit: u32) -> *mut Grid {
    let gd = Box::into_raw(Box::new(Grid::new(sx, sy, hlimit)));
    grid_check_is_clear(gd);
    gd
}
/// Frees a grid from [`grid_create`] with all its lines.
pub unsafe fn grid_destroy(gd: *mut Grid) {
    drop(Box::from_raw(gd));
}
/// Zero when both grids have the same size and the same visible cells.
pub unsafe fn grid_compare(ga: *mut Grid, gb: *mut Grid) -> i32 {
    let (first, second) = (&*ga, &*gb);
    if first.width != second.width || first.height != second.height {
        return 1;
    }
    for y in 0..first.height {
        let stored = first
            .line(y)
            .stored_cell_count();
        if stored
            != second
                .line(y)
                .stored_cell_count()
        {
            return 1;
        }
        for x in 0..stored {
            if grid_cells_equal(&first.cell(x, y), &second.cell(x, y)) == 0 {
                return 1;
            }
        }
    }
    0
}
/// Frees the `ny` oldest lines and moves the others up, leaving `ny` empty
/// lines at the end of the `hsize + sy` in use; the counters are the caller's.
pub unsafe fn grid_trim_history(gd: *mut Grid, ny: u32) {
    (*gd).trim_history(ny);
}
/// Drops the oldest history once it reaches the limit: a tenth of the limit
/// at a time, or with `all` everything above the limit.
pub unsafe fn grid_collect_history(gd: *mut Grid, all: i32) {
    (*gd).collect_history(all != 0);
}
/// Removes the `ny` newest history lines, the last ones in use.
pub unsafe fn grid_remove_history(gd: *mut Grid, ny: u32) {
    let grid = &mut *gd;
    if ny > grid.history_size {
        return;
    }
    let start = grid.history_size + grid.height - ny;
    for y in start..start + ny {
        *grid.line_mut(y) = Line::default();
    }
    grid.history_size -= ny;
}
/// Moves the top visible line into history, adding an empty line of `bg`
/// at the bottom.
pub fn grid_scroll_history(grid: &mut Grid, bg: Colour) {
    let new_line = grid.history_size + grid.height;
    grid.set_line_count(new_line + 1);
    grid.empty_line(new_line, bg);
    grid.history_scrolled += 1;
    let history = grid.history_size;
    let history_line = grid.line_mut(history);
    grid_compact_line(history_line);
    history_line.set_time();
    grid.history_size += 1;
    // Wraps like C: copy mode diffs this counter with wrapping subtraction.
    grid.scroll_added = grid
        .scroll_added
        .wrapping_add(1);
}
pub unsafe fn grid_clear_history(gd: *mut Grid) {
    let grid = &mut *gd;
    grid.trim_history(grid.history_size);
    grid.history_scrolled = 0;
    grid.history_size = 0;
    // Wraps like C: the generation is a sequence number.
    grid.scroll_generation = grid
        .scroll_generation
        .wrapping_add(1);
    grid.set_line_count(grid.height);
}
/// Moves the top line of the scroll region `upper..=lower` into history and
/// the rest of the region up, leaving an empty line of `bg` at its bottom.
pub fn grid_scroll_history_region(grid: &mut Grid, upper: u32, lower: u32, bg: Colour) {
    let new_line = grid.history_size + grid.height;
    grid.set_line_count(new_line + 1);
    let history = grid.history_size as usize;
    let lines = &mut grid.lines;
    // Open a history slot at `hsize` by moving the visible lines down one; the
    // new last line comes round into the slot.
    lines[history..=new_line as usize].rotate_right(1);
    let (upper, lower) = (upper + 1, lower + 1);
    // The region's top line becomes history and the rest of the region moves up,
    // leaving its bottom line to be emptied.
    let history_line = mem::take(&mut lines[upper as usize]);
    lines[upper as usize..=lower as usize].rotate_left(1);
    lines[history] = history_line;
    lines[history].set_time();
    grid.empty_line(lower, bg);
    grid.history_scrolled += 1;
    grid.history_size += 1;
    // Wraps like C: copy mode diffs this counter with wrapping subtraction.
    grid.scroll_added = grid
        .scroll_added
        .wrapping_add(1);
}
pub fn grid_empty_line(grid: &mut Grid, py: u32, bg: Colour) {
    grid.empty_line(py, bg);
}
/// Line `py`, or null when it is not in use.
pub unsafe fn grid_peek_line(gd: *mut Grid, py: u32) -> *const Line {
    let grid = &*gd;
    if !grid.has_line("grid_peek_line", py) {
        return ptr::null();
    }
    grid.line(py)
}
pub unsafe fn grid_get_cell(gd: *mut Grid, px: u32, py: u32, gc: *mut Cell) {
    *gc = (*gd).cell(px, py);
}
pub unsafe fn grid_set_cell(gd: *mut Grid, px: u32, py: u32, gc: *const Cell) {
    (*gd).set_cell(px, py, &*gc);
}
/// Makes column `px` of line `py` the continuation of a wide character.
pub unsafe fn grid_set_padding(gd: *mut Grid, px: u32, py: u32, bg: Colour) {
    (*gd).set_padding(px, py, bg);
}
/// Writes the `slen` one-column characters of `s` from column `px`, each with
/// the attributes and colours of `gc`.
pub fn grid_set_cells(grid: &mut Grid, px: u32, py: u32, cell: &Cell, text: &[u8]) {
    if !grid.has_line("grid_set_cells", py) {
        return;
    }
    // C truncates size_t to u_int for its end coordinate.
    let Some(end) = u32::try_from(text.len())
        .ok()
        .and_then(|length| px.checked_add(length))
    else {
        return;
    };
    grid.expand_line(py, end, Colour::Default);
    let line = grid.line_mut(py);
    line.extend_used(end);
    for (x, &byte) in (px as usize..).zip(text) {
        if grid_need_extended_cell(&line.cells[x], cell) {
            line.store_extended_cell(x, cell)
                .character = utf8_build_one(byte);
        } else {
            grid_store_cell(&mut line.cells[x], cell, byte);
        }
    }
}
/// Clears the `nx` by `ny` area at `px`, `py` to `bg`.
pub fn grid_clear(grid: &mut Grid, px: u32, py: u32, nx: u32, ny: u32, bg: Colour) {
    if nx == 0 || ny == 0 {
        return;
    }
    if px == 0 && nx == grid.width {
        grid.clear_lines(py, ny, bg);
        return;
    }
    let Some(end) = py.checked_add(ny) else {
        return;
    };
    if !grid.has_line("grid_clear", py) || !grid.has_line("grid_clear", end - 1) {
        return;
    }
    for y in py..end {
        let stored = grid
            .line(y)
            .stored_cell_count()
            .min(grid.width);
        let mut count = nx;
        // Columns past the stored ones already read as the default background.
        if bg.is_default_or_terminal() {
            if px > stored {
                continue;
            }
            let Some(requested_end) = px.checked_add(nx) else {
                // C's wrapped end is before `px`, so its clear loop is empty.
                continue;
            };
            if requested_end > stored {
                count = stored - px;
            }
        }
        let Some(clear_end) = px.checked_add(count) else {
            continue;
        };
        grid.expand_line(y, clear_end, Colour::Default);
        let line = grid.line_mut(y);
        for x in px..clear_end {
            line.clear_cell(x as usize, bg, false);
        }
    }
}
/// Empties `ny` lines from `py`, filling them with `bg`.
pub fn grid_clear_lines(grid: &mut Grid, py: u32, ny: u32, bg: Colour) {
    grid.clear_lines(py, ny, bg);
}
/// Moves `ny` lines from `py` to `dy`; source lines not overwritten are
/// emptied to `bg`.
pub fn grid_move_lines(grid: &mut Grid, dy: u32, py: u32, ny: u32, bg: Colour) {
    if ny == 0 || py == dy {
        return;
    }
    let (Some(source_end), Some(destination_end)) = (py.checked_add(ny), dy.checked_add(ny)) else {
        return;
    };
    for y in [py, source_end - 1, dy, destination_end - 1] {
        if !grid.has_line("grid_move_lines", y) {
            return;
        }
    }
    let moved_to = dy..destination_end;
    if dy != 0 {
        grid.line_mut(dy - 1)
            .flags
            .remove(LineFlags::WRAPPED);
    }
    // Move each line in `memmove` order (forwards when moving up), so a source
    // is taken before an overlapping move overwrites it; sources outside the
    // destination are left empty for the loop below.
    let lines = &mut grid.lines;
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
            grid.empty_line(y, bg);
        }
    }
    if py != 0 && !moved_to.contains(&py) {
        grid.line_mut(py - 1)
            .flags
            .remove(LineFlags::WRAPPED);
    }
}
pub fn grid_move_cells(grid: &mut Grid, dx: u32, px: u32, py: u32, nx: u32, bg: Colour) {
    grid.move_cells(dx, px, py, nx, bg);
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
    screen: Option<&mut Screen>,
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
        && screen
            .hyperlinks
            .is_some()
        && last.link != cell.link
    {
        if let Some(hyperlink) = cell
            .link
            .and_then(|link| {
                // SAFETY: the screen owns this live registry and no mutation occurs before use ends.
                unsafe { hyperlinks_get(screen.hyperlinks_ptr(), link) }
            })
        {
            *has_link = push_hyperlink(
                &mut code,
                hyperlink
                    .internal_id()
                    .to_bytes(),
                hyperlink
                    .uri()
                    .to_bytes(),
                escape,
            );
        } else if *has_link {
            push_hyperlink(&mut code, b"", b"", escape);
            *has_link = false;
        }
    }
    code.truncate(CODE_BUFFER_SIZE - 1);
    code
}
/// The text of `nx` columns of line `py` from `px`, as a string allocated for
/// the caller to free.
///
/// With `GRID_STRING_WITH_SEQUENCES` and a `lastgc`, each cell is preceded by
/// the escape sequences that change the terminal from the previous cell;
/// `*lastgc` carries the previous cell from one call to the next and starts
/// at the default cell when null.
pub unsafe fn grid_string_cells(
    gd: *mut Grid,
    px: u32,
    py: u32,
    nx: u32,
    lastgc: *mut *mut Cell,
    flags: i32,
    s: *mut Screen,
) -> *mut c_char {
    // What `*lastgc` points at when the caller has no cell of its own; tmux's
    // function-local static.
    static mut FIRST_LAST_CELL: Cell = Cell::ZEROED;
    if !lastgc.is_null() && (*lastgc).is_null() {
        FIRST_LAST_CELL = DEFAULT_CELL;
        *lastgc = &raw mut FIRST_LAST_CELL;
    }
    let with_sequences = !lastgc.is_null() && flags & GRID_STRING_WITH_SEQUENCES != 0;
    let escape = flags & GRID_STRING_ESCAPE_SEQUENCES != 0;

    let grid = &*gd;
    let mut screen = s.as_mut();
    if !grid.has_line("grid_peek_line", py) {
        return xmemdup(ptr::null(), 0);
    }
    let line = grid.line(py);
    let end = if flags & GRID_STRING_EMPTY_CELLS != 0 {
        line.stored_cell_count()
    } else {
        line.used_cell_count()
    };
    let mut text = Vec::new();
    let mut code = Vec::new();
    let mut has_link = false;
    for x in px..(px + nx).min(end) {
        let cell = grid.cell(x, py);
        if cell
            .flags
            .contains(CellFlags::PADDING)
        {
            continue;
        }
        if with_sequences {
            code = escape_sequences_between(&**lastgc, &cell, escape, screen.as_deref_mut(), &mut has_link);
            text.extend_from_slice(&code);
            **lastgc = cell;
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
    if flags & GRID_STRING_TRIM_SPACES != 0 {
        while text.last() == Some(&b' ') {
            text.pop();
        }
    }
    xmemdup(
        text.as_ptr()
            .cast(),
        text.len(),
    )
}
/// Copies `ny` lines from line `sy` of `src` over those from line `dy` of
/// `dst`, fewer if either grid ends first.
pub unsafe fn grid_duplicate_lines(dst: *mut Grid, dy: u32, src: *mut Grid, sy: u32, ny: u32) {
    let target_end = (*dst).history_size + (*dst).height;
    let source_end = (*src).history_size + (*src).height;
    let mut count = ny;
    if dy + count > target_end {
        count = target_end - dy;
    }
    if sy + count > source_end {
        count = source_end - sy;
    }
    for offset in 0..count {
        let copy = (*src)
            .line(sy + offset)
            .clone();
        *(*dst).line_mut(dy + offset) = copy;
    }
}
fn grid_reflow_dead(line: &mut Line) {
    *line = Line {
        flags: LineFlags::DEAD,
        ..Line::default()
    };
}
/// The width in columns of a cell's character.
fn cell_width(cell: &Cell) -> u32 {
    cell.character
        .width()
        .into()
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
        grid_reflow_dead(line);
        to
    }
}
/// Pulls the lines wrapped after source line `yy` onto the reflow target's
/// last line until it is `sx` wide. The line already holds `width` columns:
/// source line `yy` is moved there first unless it `already` was.
fn grid_reflow_join(target: &mut Grid, source: &mut Grid, sx: u32, yy: u32, mut width: u32, already: bool) {
    let to = if already {
        target.height - 1
    } else {
        target.reflow_move(source.line_mut(yy))
    };
    let mut at = target
        .line(to)
        .used_cell_count();

    // Step 1: copy cells from the following lines while they fit. `from` is
    // the last line copied from and `want` the first of its cells that did
    // not fit.
    let source_end = source.history_size + source.height;
    let mut lines = 0;
    let mut wrapped = true;
    let mut from = None;
    let mut want = 0;
    while yy + 1 + lines != source_end {
        let y = yy + 1 + lines;
        let line = source.line(y);
        if !line
            .flags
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
        let cell = line.cell(0);
        if width + cell_width(&cell) > sx {
            break;
        }
        width += cell_width(&cell);
        target.set_cell(at, to, &cell);
        at += 1;
        from = Some(y);
        want = 1;
        while want < used {
            let cell = source
                .line(y)
                .cell(want);
            if width + cell_width(&cell) > sx {
                break;
            }
            width += cell_width(&cell);
            target.set_cell(at, to, &cell);
            at += 1;
            want += 1;
        }
        lines += 1;
        if !wrapped || want != used || width == sx {
            break;
        }
    }
    let Some(from) = from else {
        return;
    };

    // Step 2: keep what did not fit of the last line, at its start, and
    // mark the lines emptied dead.
    let left = source
        .line(from)
        .used_cell_count()
        - want;
    if left != 0 {
        source.move_cells(0, want, yy + lines, left, Colour::Default);
        source
            .line_mut(from)
            .truncate_to_used(left);
        lines -= 1;
    } else if !wrapped {
        target
            .line_mut(to)
            .flags
            .remove(LineFlags::WRAPPED);
    }
    for y in yy + 1..yy + 1 + lines {
        grid_reflow_dead(source.line_mut(y));
    }
    if source.history_scrolled > to + lines {
        source.history_scrolled -= lines;
    } else if source.history_scrolled > to {
        source.history_scrolled = to;
    }
}
/// Splits source line `yy`, wider than `sx`, onto new lines of the reflow
/// target: its first `at` columns, then `sx` columns at a time.
fn grid_reflow_split(target: &mut Grid, source: &mut Grid, sx: u32, yy: u32, at: u32) {
    let line = source.line(yy);
    let used = line.used_cell_count();
    let flags = line.flags;
    let lines = if !flags.contains(LineFlags::EXTENDED) {
        1 + (used - 1) / sx
    } else {
        let mut lines = 2;
        let mut width = 0;
        for x in at..used {
            let columns = cell_width(&line.cell(x));
            if width + columns > sx {
                lines += 1;
                width = 0;
            }
            width += columns;
        }
        lines
    };

    // The cells past `at` go onto the lines after the first, which receives
    // the source line itself below.
    let mut target_y = target.height + 1;
    let first = target.reflow_add(lines);
    let mut width = 0;
    let mut target_x = 0;
    for x in at..used {
        let cell = source
            .line(yy)
            .cell(x);
        if width + cell_width(&cell) > sx {
            target
                .line_mut(target_y)
                .flags
                .insert(LineFlags::WRAPPED);
            target_y += 1;
            width = 0;
            target_x = 0;
        }
        width += cell_width(&cell);
        target.set_cell(target_x, target_y, &cell);
        target_x += 1;
    }
    if flags.contains(LineFlags::WRAPPED) {
        target
            .line_mut(target_y)
            .flags
            .insert(LineFlags::WRAPPED);
    }
    let line = source.line_mut(yy);
    line.truncate_to_used(at);
    line.flags
        .insert(LineFlags::WRAPPED);
    *target.line_mut(first) = mem::take(line);
    grid_reflow_dead(line);
    if yy <= source.history_scrolled {
        source.history_scrolled += lines - 1;
    }
    if width < sx && flags.contains(LineFlags::WRAPPED) {
        grid_reflow_join(target, source, sx, yy, width, true);
    }
}
/// Rewraps every line to width `sx`: wider lines are split and wrapped lines
/// joined, and history grows or shrinks to keep the visible lines last.
pub fn grid_reflow(source: &mut Grid, sx: u32) {
    let mut target = Grid {
        width: source.width,
        ..Grid::default()
    };
    for yy in 0..source.history_size + source.height {
        let line = source.line(yy);
        let flags = line.flags;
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
                let columns = cell_width(&line.cell(x));
                if at == 0 && width + columns > sx {
                    at = x;
                }
                width += columns;
            }
            (width, at)
        };
        if width > sx {
            grid_reflow_split(&mut target, source, sx, yy, at);
        } else if width < sx && flags.contains(LineFlags::WRAPPED) {
            grid_reflow_join(&mut target, source, sx, yy, width, false);
        } else {
            target.reflow_move(source.line_mut(yy));
        }
    }
    if target.height < source.height {
        target.reflow_add(source.height - target.height);
    }
    source.history_size = target.height - source.height;
    source.history_scrolled = source
        .history_scrolled
        .min(source.history_size);
    // Every source line has been moved into the target or marked dead.
    source.lines = mem::take(&mut target.lines);
    // Wraps like C: the generation is a sequence number.
    source.scroll_generation = source
        .scroll_generation
        .wrapping_add(1);
}
/// Converts position `px`, `py` to one counted in unwrapped lines: `*wy` is
/// the unwrapped line and `*wx` the column within it, `UINT_MAX` past the end
/// of the line's text.
pub unsafe fn grid_wrap_position(gd: *mut Grid, px: u32, py: u32, wx: *mut u32, wy: *mut u32) {
    let grid = &*gd;
    let mut unwrapped_x: u32 = 0;
    let mut unwrapped_y: u32 = 0;
    for y in 0..py {
        let line = grid.line(y);
        if line
            .flags
            .contains(LineFlags::WRAPPED)
        {
            unwrapped_x += line.used_cell_count();
        } else {
            unwrapped_x = 0;
            unwrapped_y += 1;
        }
    }
    *wx = if px
        >= grid
            .line(py)
            .used_cell_count()
    {
        UINT_MAX
    } else {
        unwrapped_x + px
    };
    *wy = unwrapped_y;
}
/// The reverse of [`grid_wrap_position`].
pub unsafe fn grid_unwrap_position(gd: *mut Grid, px: *mut u32, py: *mut u32, wx: u32, wy: u32) {
    let grid = &*gd;
    let is_wrapped = |y: u32| {
        grid.line(y)
            .flags
            .contains(LineFlags::WRAPPED)
    };
    let last = grid.history_size + grid.height - 1;
    let mut y = 0;
    let mut unwrapped_y = 0;
    while y < last && unwrapped_y != wy {
        if !is_wrapped(y) {
            unwrapped_y += 1;
        }
        y += 1;
    }
    let mut x = wx;
    if wx == UINT_MAX {
        while y < last && is_wrapped(y) {
            y += 1;
        }
        x = grid
            .line(y)
            .used_cell_count();
    } else {
        while is_wrapped(y) {
            let used = grid
                .line(y)
                .used_cell_count();
            if x < used {
                break;
            }
            x -= used;
            y += 1;
        }
    }
    *px = x;
    *py = y;
}
impl Grid {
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
    pub(crate) fn in_set(&self, x: u32, y: u32, set: &CStr) -> i32 {
        let set_bytes = set.to_bytes();
        let has_tab = set_bytes.contains(&b'\t');
        let has_space = set_bytes.contains(&b' ');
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
            // SAFETY: `start.character` is a live value for this read.
            let starts_with_whitespace = unsafe { utf8_has_whitespace(&start.character) != 0 };
            if ((has_tab || has_space)
                && start
                    .flags
                    .contains(CellFlags::TAB))
                || (has_space && starts_with_whitespace)
            {
                return i32::from(
                    start
                        .character
                        .width(),
                ) - (x - start_x) as i32;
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
        // SAFETY: `cell.character` is a live value for this read.
        if has_space && unsafe { utf8_has_whitespace(&cell.character) != 0 } {
            return cell
                .character
                .width()
                .max(1)
                .into();
        }
        // SAFETY: `set` is NUL-terminated and the character is a live value.
        unsafe { utf8_cstrhas(set.as_ptr(), &cell.character) }
    }
}

/// The columns of line `py` up to its last one that is not a trailing space,
/// at most the grid width.
pub unsafe fn grid_line_length(gd: *mut Grid, py: u32) -> u32 {
    (&*gd).line_length(py)
}
/// The last column of line `py` that starts a character, before its
/// trailing spaces.
pub unsafe fn grid_line_limit(gd: *mut Grid, py: u32) -> u32 {
    (&*gd).line_limit(py)
}
/// The width of the character at `px`, `py` when it is in `set` (tabs and
/// whitespace counting as spaces), or zero. For a column inside a wide
/// character it is the columns left of that character.
pub unsafe fn grid_in_set(gd: *mut Grid, px: u32, py: u32, set: *const c_char) -> i32 {
    (&*gd).in_set(px, py, CStr::from_ptr(set))
}
/// The names `capture-pane -D` prints for a set of flags: those `set` in
/// `names`, comma separated, or `NONE`.
fn flag_names<Flag: Copy>(names: &[(Flag, &str)], set: impl Fn(Flag) -> bool) -> CString {
    let set_names: Vec<&str> = names
        .iter()
        .filter(|&&(flag, _)| set(flag))
        .map(|&(_, name)| name)
        .collect();
    let text = if set_names.is_empty() {
        "NONE".to_owned()
    } else {
        set_names.join(",")
    };
    CString::new(text).expect("flag names have no NUL")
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
pub fn grid_line_flags_string(flags: LineFlags) -> CString {
    flag_names(&LINE_FLAG_NAMES, |flag| flags.contains(flag))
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
pub fn grid_cell_flags_string(flags: CellFlags) -> CString {
    flag_names(&CELL_FLAG_NAMES, |flag| flags.contains(flag))
}
const ATTRIBUTE_NAMES: [(CellAttributes, &str); 14] = [
    (CellAttributes::CHARSET, "CHARSET"),
    (CellAttributes::BRIGHT, "BRIGHT"),
    (CellAttributes::DIM, "DIM"),
    (CellAttributes::UNDERSCORE, "UNDERSCORE"),
    (CellAttributes::BLINK, "BLINK"),
    (CellAttributes::REVERSE, "REVERSE"),
    (CellAttributes::HIDDEN, "HIDDEN"),
    (CellAttributes::ITALICS, "ITALICS"),
    (CellAttributes::STRIKETHROUGH, "STRIKETHROUGH"),
    (CellAttributes::DOUBLE_UNDERSCORE, "UNDERSCORE_2"),
    (CellAttributes::CURLY_UNDERSCORE, "UNDERSCORE_3"),
    (CellAttributes::DOTTED_UNDERSCORE, "UNDERSCORE_4"),
    (CellAttributes::DASHED_UNDERSCORE, "UNDERSCORE_5"),
    (CellAttributes::OVERLINE, "OVERLINE"),
];
pub fn grid_cell_attr_string(attributes: CellAttributes) -> CString {
    flag_names(&ATTRIBUTE_NAMES, |attribute| attributes.contains(attribute))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_wrapped_grid_ranges_follow_c_loop_and_line_flags() {
        unsafe {
            let empty = grid_create(0, 0, 0);
            grid_clear_lines(&mut *empty, 0, u32::MAX, Colour::Default);
            grid_clear(&mut *empty, 0, 0, 1, 1, Colour::Default);
            grid_move_lines(&mut *empty, 1, 0, u32::MAX, Colour::Default);
            assert_eq!(
                (*empty)
                    .lines
                    .len(),
                0
            );
            grid_destroy(empty);

            let grid = grid_create(4, 5, 0);
            (*grid)
                .line_mut(2)
                .flags
                .insert(LineFlags::WRAPPED);
            // C's wrapped end is row 1: the loop from row 3 to row 1 is
            // empty, but the predecessor loses its wrap marker.
            grid_clear_lines(&mut *grid, 3, u32::MAX - 1, Colour::Default);
            assert!(
                !(*grid)
                    .line(2)
                    .flags
                    .contains(LineFlags::WRAPPED)
            );
            (*grid)
                .line_mut(2)
                .flags
                .insert(LineFlags::WRAPPED);
            grid_clear_lines(&mut *grid, 3, 0, Colour::Default);
            assert!(
                (*grid)
                    .line(2)
                    .flags
                    .contains(LineFlags::WRAPPED)
            );
            grid_move_lines(&mut *grid, 2, 1, u32::MAX, Colour::Default);
            assert!(
                (*grid)
                    .line(2)
                    .flags
                    .contains(LineFlags::WRAPPED)
            );
            grid_destroy(grid);
        }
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
        unsafe {
            let gd = grid_create(4, 1, 0);
            grid_set_cell(gd, 0, 0, cell);
            let mut read = grid_default_cell;
            grid_get_cell(gd, 0, 0, &mut read);
            let extended = (*gd)
                .line(0)
                .extended_cell_count()
                != 0;
            grid_destroy(gd);
            (read, extended)
        }
    }

    fn default_cell() -> Cell {
        grid_default_cell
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
        let (entry, read) = unsafe {
            let gd = grid_create(4, 1, 0);
            grid_set_cell(gd, 0, 0, &cell);
            let entry = (*gd)
                .line(0)
                .extended[0];
            let mut read = grid_default_cell;
            grid_get_cell(gd, 0, 0, &mut read);
            grid_destroy(gd);
            (entry, read)
        };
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
            let read = unsafe {
                let gd = grid_create(4, 1, 0);
                grid_set_cell(gd, 3, 0, &default_cell());
                grid_clear(&mut *gd, 1, 0, 1, 1, colour);
                let mut read = grid_default_cell;
                grid_get_cell(gd, 1, 0, &mut read);
                grid_destroy(gd);
                read
            };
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
        grid_set_tab(&mut cell, 4);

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

        let (read, stored_link, line_flags) = unsafe {
            let gd = grid_create(4, 1, 0);
            grid_set_cell(gd, 0, 0, &cell);
            let line = (*gd)
                .line(0)
                .clone();
            let mut read = grid_default_cell;
            grid_get_cell(gd, 0, 0, &mut read);
            let stored_link = line.extended[0].link;
            grid_destroy(gd);
            (read, stored_link, line.flags)
        };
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

        use super::super::*;
        use crate::platform::libc_bindings::free;
        use crate::terminal::colour::AnsiColour;
        use core::fmt::Write as _;

        /// SHA-256 of the recorded corpus (1,370 lines of text, 19 steps).
        const CORPUS_SHA256: &str = "5916deb80a1c78d4203a4c59d3b7c7de22ecd7245e6347800116aec031613e75";

        fn cell_with(bytes: &[u8], width: u8) -> Cell {
            let mut cell = grid_default_cell;
            cell.character = Utf8Char::from_parts(bytes, width);
            cell
        }

        /// The per-line counts: columns used, cells stored and extended cells.
        fn line_counts(grid: &Grid, y: u32) -> (u32, u32, u32) {
            let line = grid.line(y);
            (line.used_cell_count(), line.stored_cell_count(), line.extended_cell_count())
        }

        fn line_string(grid: &mut Grid, y: u32, flags: i32) -> String {
            let mut last: *mut Cell = ptr::null_mut();
            let width = grid.width;
            let grid_pointer = ptr::from_mut(grid);
            // SAFETY: the grid pointer and returned allocation stay live through this block.
            unsafe {
                let text = grid_string_cells(grid_pointer, 0, y, width + 4, &mut last, flags, ptr::null_mut());
                let bytes = ::core::ffi::CStr::from_ptr(text)
                    .to_bytes()
                    .to_vec();
                free(text.cast());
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
                writeln!(out, "  plain: {}", line_string(grid, y, 0)).unwrap();
                writeln!(
                    out,
                    "  sequences: {}",
                    line_string(grid, y, GRID_STRING_WITH_SEQUENCES | GRID_STRING_ESCAPE_SEQUENCES)
                )
                .unwrap();
                writeln!(
                    out,
                    "  trimmed: {}",
                    line_string(grid, y, GRID_STRING_EMPTY_CELLS | GRID_STRING_TRIM_SPACES)
                )
                .unwrap();
            }
        }

        fn write_text(grid: &mut Grid, x: u32, y: u32, cell: &Cell, text: &[u8]) {
            grid_set_cells(grid, x, y, cell, text);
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

        unsafe fn scenario(out: &mut String) {
            unsafe {
                let gd = grid_create(8, 4, 6);
                let plain = grid_default_cell;

                // Step 1: every kind of cell.
                write_text(&mut *gd, 0, 0, &plain, b"hello");
                grid_set_cell(gd, 5, 0, &cell_with("世".as_bytes(), 2));
                grid_set_padding(gd, 6, 0, Colour::Default);
                grid_set_cell(gd, 0, 1, &cell_with("e\u{301}".as_bytes(), 1));
                let mut overline = cell_with(b"o", 1);
                overline.attributes = CellAttributes::OVERLINE | CellAttributes::BRIGHT;
                grid_set_cell(gd, 1, 1, &overline);
                let mut rgb = cell_with(b"r", 1);
                rgb.foreground = Colour::Rgb(1, 2, 3);
                grid_set_cell(gd, 2, 1, &rgb);
                let mut palette = cell_with(b"p", 1);
                palette.background = Colour::Palette(200);
                palette.foreground = Colour::Bright(AnsiColour::Green);
                grid_set_cell(gd, 3, 1, &palette);
                let mut underline = cell_with(b"u", 1);
                underline.attributes = CellAttributes::CURLY_UNDERSCORE;
                underline.underline_colour = Colour::Palette(9);
                grid_set_cell(gd, 4, 1, &underline);
                let mut linked = cell_with(b"l", 1);
                linked.link = LinkId::try_from(3).ok();
                grid_set_cell(gd, 5, 1, &linked);
                let mut tab = plain;
                grid_set_tab(&mut tab, 2);
                grid_set_cell(gd, 6, 1, &tab);
                grid_set_padding(gd, 7, 1, Colour::Default);
                let mut basic = plain;
                basic.foreground = Colour::Basic(AnsiColour::Red);
                basic.attributes = CellAttributes::BRIGHT | CellAttributes::CHARSET;
                write_text(&mut *gd, 0, 2, &basic, b"abc\\q");
                let mut cleared = cell_with(b" ", 1);
                cleared.flags = CellFlags::CLEARED;
                grid_set_cell(gd, 5, 2, &cleared);
                let mut extended_text = plain;
                extended_text.foreground = Colour::Rgb(9, 8, 7);
                write_text(&mut *gd, 1, 3, &extended_text, b"xyz");
                record(out, "filled", &mut *gd);

                // Step 2: area clears in default, palette and RGB backgrounds.
                grid_clear(&mut *gd, 2, 1, 3, 1, Colour::Palette(5));
                grid_clear(&mut *gd, 1, 2, 2, 1, Colour::Rgb(4, 5, 6));
                grid_clear(&mut *gd, 6, 0, 4, 1, Colour::Default);
                grid_clear(&mut *gd, 0, 3, 8, 1, Colour::Basic(AnsiColour::Blue));
                record(out, "cleared", &mut *gd);

                // Step 3: cell moves both ways.
                grid_move_cells(&mut *gd, 3, 0, 0, 4, Colour::Basic(AnsiColour::Blue));
                grid_move_cells(&mut *gd, 0, 2, 1, 5, Colour::Default);
                record(out, "cells moved", &mut *gd);

                // Step 4: overlapping line moves down and up.
                grid_move_lines(&mut *gd, 1, 0, 2, Colour::Palette(9));
                grid_move_lines(&mut *gd, 0, 2, 2, Colour::Default);
                record(out, "lines moved", &mut *gd);

                // Step 5: history scrolling past the limit, collecting as tmux does.
                for row in 0..10u8 {
                    let y = (*gd).history_size + (*gd).height - 1;
                    let mut row_cell = plain;
                    if row % 3 == 0 {
                        row_cell.foreground = Colour::Rgb(row, 0, 0);
                    }
                    write_text(&mut *gd, 0, y, &row_cell, &[b'r', b'0' + row, b' ', b'x']);
                    if row % 2 != 0 {
                        (*grid_get_line(gd, y))
                            .flags
                            .insert(LineFlags::WRAPPED);
                    }
                    let bg = if row % 2 == 0 {
                        Colour::Default
                    } else {
                        Colour::Palette(2)
                    };
                    if (*gd).history_size >= (*gd).history_limit {
                        grid_collect_history(gd, 0);
                    }
                    grid_scroll_history(&mut *gd, bg);
                }
                assert_eq!(((*gd).history_size, (*gd).scroll_added, (*gd).scroll_collected), (6, 10, 4));
                record(out, "scrolled", &mut *gd);

                // Step 6: a scroll region moving its top line into history.
                write_text(&mut *gd, 0, (*gd).history_size + 1, &basic, b"region");
                grid_scroll_history_region(
                    &mut *gd,
                    (*gd).history_size + 1,
                    (*gd).history_size + 3,
                    Colour::Rgb(7, 7, 7),
                );
                record(out, "scroll region", &mut *gd);

                // Step 7: collect everything above the limit.
                grid_collect_history(gd, 1);
                record(out, "collected", &mut *gd);

                // Step 8: duplicate the visible lines into another grid.
                let copy = grid_create(8, 4, 0);
                grid_duplicate_lines(copy, 0, gd, (*gd).history_size, 4);
                record(out, "duplicate", &mut *copy);
                let again = grid_create(8, 4, 0);
                grid_duplicate_lines(again, 0, copy, 0, 4);
                assert_eq!(grid_compare(copy, again), 0);
                writeln!(out, "compare: {}", grid_compare(copy, again)).unwrap();
                grid_destroy(again);

                // Step 9: wrap positions before reflowing.
                for (x, y) in [(0, 0), (2, 3), (7, (*gd).history_size + 1)] {
                    let (mut wx, mut wy) = (0, 0);
                    grid_wrap_position(gd, x, y, &mut wx, &mut wy);
                    let (mut ux, mut uy) = (0, 0);
                    grid_unwrap_position(gd, &mut ux, &mut uy, wx, wy);
                    writeln!(out, "wrap {x},{y} -> {wx},{wy} -> {ux},{uy}").unwrap();
                }

                // Steps 10-12: reflow narrower, wider, and back.
                for sx in [5, 11, 8] {
                    (*gd).width = sx;
                    grid_reflow(&mut *gd, sx);
                    record(out, &format!("reflow {sx}"), &mut *gd);
                }

                // Steps 13-14: shrink then grow the height.
                resize_height(&mut *gd, 2);
                record(out, "height 2", &mut *gd);
                resize_height(&mut *gd, 6);
                record(out, "height 6", &mut *gd);

                // Step 15: remove history from the bottom, as resize-pane -T does.
                grid_remove_history(gd, 1);
                record(out, "history removed", &mut *gd);

                // Step 16: clear whole lines to a colour.
                grid_clear_lines(&mut *gd, (*gd).history_size, 2, Colour::Palette(4));
                record(out, "lines cleared", &mut *gd);

                // Step 17: an extended line compacted on the way into history.
                let y = (*gd).history_size;
                grid_set_cell(gd, 0, y, &overline);
                grid_set_cell(gd, 0, y, &plain);
                grid_set_cell(gd, 1, y, &rgb);
                grid_scroll_history(&mut *gd, Colour::Default);
                record(out, "compacted", &mut *gd);

                // Step 18: clear the history.
                grid_clear_history(gd);
                record(out, "history cleared", &mut *gd);

                // Step 19: a zero-height grid grows lines through reflow.
                let empty = grid_create(3, 0, 0);
                grid_reflow(&mut *empty, 2);
                record(out, "empty reflow", &mut *empty);
                grid_destroy(empty);

                grid_destroy(copy);
                grid_destroy(gd);
            }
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
            for block in message.chunks_exact(64) {
                let mut words = [0u32; 64];
                for (word, bytes) in words
                    .iter_mut()
                    .zip(block.chunks_exact(4))
                {
                    *word = u32::from_be_bytes(
                        bytes
                            .try_into()
                            .unwrap(),
                    );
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
        unsafe fn reflow_scenario(out: &mut String) {
            unsafe {
                let gd = grid_create(10, 6, 40);
                let plain = grid_default_cell;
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
                    let y = (*gd).history_size;
                    write_text(&mut *gd, 0, y, &plain, text);
                    if (2..=4).contains(&row) {
                        (*grid_get_line(gd, y))
                            .flags
                            .insert(LineFlags::WRAPPED);
                    }
                    grid_scroll_history(&mut *gd, Colour::Default);
                }
                for y in 0..3 {
                    let y = (*gd).history_size + y;
                    write_text(&mut *gd, 0, y, &plain, b"ab");
                    for x in 0..3 {
                        grid_set_cell(gd, 2 + x * 2, y, &wide);
                        grid_set_padding(gd, 3 + x * 2, y, Colour::Default);
                    }
                    if y == (*gd).history_size {
                        let mut tab = plain;
                        grid_set_tab(&mut tab, 2);
                        grid_set_cell(gd, 8, y, &tab);
                        grid_set_padding(gd, 9, y, Colour::Default);
                    }
                    if y != (*gd).history_size + 2 {
                        (*grid_get_line(gd, y))
                            .flags
                            .insert(LineFlags::WRAPPED);
                    }
                }
                write_text(&mut *gd, 0, (*gd).history_size + 3, &plain, b"visible");
                (*gd).history_scrolled = 4;
                record(out, "start", &mut *gd);
                for sx in (1..=14).chain([7, 10]) {
                    (*gd).width = sx;
                    grid_reflow(&mut *gd, sx);
                    record(out, &format!("reflow {sx}"), &mut *gd);
                }
                grid_destroy(gd);
            }
        }

        /// SHA-256 of the string corpus taken while the strings were still
        /// assembled with `strlcat` into fixed C buffers.
        const STRINGS_SHA256: &str = "952509fd473bc3030d52091d82c3acd083ddd86c954f9c99b36a79ff7c930a84";

        fn line_flags_text(flags: i32) -> Vec<u8> {
            grid_line_flags_string(LineFlags::from_bits_retain(flags as u16)).into_bytes()
        }

        fn cell_flags_text(flags: CellFlags) -> Vec<u8> {
            grid_cell_flags_string(flags).into_bytes()
        }

        fn attributes_text(attributes: CellAttributes) -> Vec<u8> {
            grid_cell_attr_string(attributes).into_bytes()
        }

        fn sgr_code(last: &Cell, cell: &Cell, flags: i32) -> Vec<u8> {
            let escape = flags & GRID_STRING_ESCAPE_SEQUENCES != 0;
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
                    let mut cell = grid_default_cell;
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
                    for flags in [0, GRID_STRING_ESCAPE_SEQUENCES] {
                        let code = sgr_code(last, cell, flags);
                        writeln!(out, "code {a}->{b} {flags}: {:?}", bstr::BStr::new(&code)).unwrap();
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
            let mut out = String::new();
            unsafe { reflow_scenario(&mut out) };
            assert_eq!(sha256_hex(out.as_bytes()), REFLOW_SHA256);
        }

        #[test]
        fn sha256_matches_the_standard_vector() {
            assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        }

        #[test]
        fn storage_corpus_matches_the_c_layout_digest() {
            let mut out = String::new();
            unsafe { scenario(&mut out) };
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
