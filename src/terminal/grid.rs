use crate::app::log::{fatalx, log_debug};
use crate::app::server::current_time;
use crate::app::tmux::start_time;
pub use crate::platform::libc_bindings::{__time_t, size_t, time_t, u_char, u_int, u_short};
use crate::platform::libc_bindings::{
    free, memcmp, memcpy, memmove, memset, strchr, strlcat, strlen,
};
use crate::platform::xmalloc::{xasprintf, xcalloc, xmalloc, xreallocarray, xsnprintf};
use crate::terminal::colour::{AnsiColour, Colour};
use crate::terminal::hyperlinks::{LinkId, hyperlinks_get};
pub use crate::terminal::screen::screen;
use crate::terminal::utf8::{
    Utf8Char, utf8_build_one, utf8_cstrhas, utf8_from_data, utf8_has_whitespace, utf8_set,
    utf8_to_data,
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
#[derive(Copy, Clone)]
#[repr(C)]
pub struct grid {
    pub flags: ::core::ffi::c_int,
    pub sx: u_int,
    pub sy: u_int,
    pub hscrolled: u_int,
    pub hsize: u_int,
    pub hlimit: u_int,
    pub scroll_added: u_int,
    pub scroll_collected: u_int,
    pub scroll_generation: u_int,
    pub linedata: *mut grid_line,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct grid_line {
    pub celldata: *mut grid_cell_entry,
    pub extddata: *mut grid_extd_entry,
    pub cellused: u_short,
    pub cellsize: u_short,
    pub extdsize: u_int,
    pub time: u_int,
    pub osc133_data: osc133_data,
    pub flags: u_short,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct osc133_data {
    pub prompt_col: u_short,
    pub cmd_col: u_short,
    pub out_start_col: u_short,
    pub out_end_col: u_short,
    pub exit_status: u_char,
}
#[derive(Copy, Clone)]
#[repr(C, packed)]
pub struct grid_extd_entry {
    pub data: utf8_char,
    pub attr: u_short,
    pub flags: u_char,
    pub fg: ::core::ffi::c_int,
    pub bg: ::core::ffi::c_int,
    pub us: ::core::ffi::c_int,
    pub link: u_int,
}
pub type utf8_char = u_int;
#[derive(Copy, Clone)]
#[repr(C, packed)]
pub struct grid_cell_entry {
    pub c2rust_unnamed: C2Rust_Unnamed,
    pub flags: u_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed {
    pub offset: u_int,
    pub data: C2Rust_Unnamed_0,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_0 {
    pub attr: u_char,
    pub fg: u_char,
    pub bg: u_char,
    pub data: u_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_1 {
    pub mask: CellAttributes,
    pub code: u_int,
}
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::UINT_MAX;
pub const GRID_LINE_WRAPPED: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const GRID_LINE_EXTENDED: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const GRID_LINE_DEAD: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const GRID_LINE_START_PROMPT: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const GRID_LINE_SECOND_PROMPT: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const GRID_LINE_START_COMMAND: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const GRID_LINE_START_OUTPUT: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const GRID_LINE_END_OUTPUT: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const GRID_LINE_HYPERLINK: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const GRID_STRING_WITH_SEQUENCES: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const GRID_STRING_ESCAPE_SEQUENCES: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const GRID_STRING_TRIM_SPACES: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const GRID_STRING_EMPTY_CELLS: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const GRID_HISTORY: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut grid_default_cell: Cell = Cell {
    character: Utf8Char::from_byte(b' '),
    attributes: CellAttributes::empty(),
    flags: CellFlags::empty(),
    foreground: Colour::Default,
    background: Colour::Default,
    underline_colour: Colour::Default,
    link: None,
};
static mut grid_padding_cell: Cell = Cell {
    character: Utf8Char::placeholder(b'!'),
    attributes: CellAttributes::empty(),
    flags: CellFlags::PADDING,
    foreground: Colour::Default,
    background: Colour::Default,
    underline_colour: Colour::Default,
    link: None,
};
static mut grid_cleared_cell: Cell = Cell {
    character: Utf8Char::from_byte(b' '),
    attributes: CellAttributes::empty(),
    flags: CellFlags::CLEARED,
    foreground: Colour::Default,
    background: Colour::Default,
    underline_colour: Colour::Default,
    link: None,
};
static mut grid_cleared_entry: grid_cell_entry = grid_cell_entry {
    c2rust_unnamed: C2Rust_Unnamed {
        data: C2Rust_Unnamed_0 {
            attr: 0 as u_char,
            fg: 8 as u_char,
            bg: 8 as u_char,
            data: ' ' as u_char,
        },
    },
    flags: CellFlags::CLEARED.bits(),
};
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_check_is_clear(_gd: *mut grid) {}
unsafe extern "C" fn grid_store_cell(
    mut gce: *mut grid_cell_entry,
    mut gc: *const Cell,
    mut c: u_char,
) {
    (*gce).flags = (*gc).flags.difference(CellFlags::CLEARED).bits();
    let (fg, fg_is_palette) = packed_colour((*gc).foreground);
    (*gce).c2rust_unnamed.data.fg = fg;
    if fg_is_palette {
        (*gce).flags |= CellFlags::FOREGROUND_256.bits();
    }
    let (bg, bg_is_palette) = packed_colour((*gc).background);
    (*gce).c2rust_unnamed.data.bg = bg;
    if bg_is_palette {
        (*gce).flags |= CellFlags::BACKGROUND_256.bits();
    }
    (*gce).c2rust_unnamed.data.attr = (*gc).attributes.bits() as u_char;
    (*gce).c2rust_unnamed.data.data = c;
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
/// Reads back an extended entry's colour, which only ever holds a `Colour` encoding.
fn extended_colour(encoded: ::core::ffi::c_int) -> Colour {
    Colour::try_from(encoded).expect("extended cells hold only encoded colours")
}
unsafe extern "C" fn grid_need_extended_cell(
    mut gce: *const grid_cell_entry,
    mut gc: *const Cell,
) -> ::core::ffi::c_int {
    if (*gce).flags & CellFlags::EXTENDED.bits() != 0 {
        return 1 as ::core::ffi::c_int;
    }
    if (*gc).attributes.bits() > 0xff {
        return 1 as ::core::ffi::c_int;
    }
    if (*gc).character.len() as ::core::ffi::c_int > 1 as ::core::ffi::c_int
        || (*gc).character.width() as ::core::ffi::c_int > 1 as ::core::ffi::c_int
    {
        return 1 as ::core::ffi::c_int;
    }
    if colour_needs_extended_cell((*gc).foreground) || colour_needs_extended_cell((*gc).background)
    {
        return 1 as ::core::ffi::c_int;
    }
    if (*gc).underline_colour != Colour::Default {
        return 1 as ::core::ffi::c_int;
    }
    if (*gc).link.is_some() {
        return 1 as ::core::ffi::c_int;
    }
    if (*gc).flags.contains(CellFlags::TAB) {
        return 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn grid_get_extended_cell(
    mut gl: *mut grid_line,
    mut gce: *mut grid_cell_entry,
    mut flags: CellFlags,
) {
    let mut at: u_int = (*gl).extdsize.wrapping_add(1 as u_int);
    (*gl).extddata = xreallocarray(
        (*gl).extddata as *mut ::core::ffi::c_void,
        at as size_t,
        ::core::mem::size_of::<grid_extd_entry>(),
    ) as *mut grid_extd_entry;
    (*gl).extdsize = at;
    (*gce).c2rust_unnamed.offset = at.wrapping_sub(1 as u_int);
    (*gce).flags = flags.union(CellFlags::EXTENDED).bits();
}
unsafe extern "C" fn grid_extended_cell(
    mut gl: *mut grid_line,
    mut gce: *mut grid_cell_entry,
    mut gc: *const Cell,
) -> *mut grid_extd_entry {
    let mut gee: *mut grid_extd_entry = ::core::ptr::null_mut::<grid_extd_entry>();
    let mut flags: CellFlags = (*gc).flags.difference(CellFlags::CLEARED);
    let mut uc: utf8_char = 0;
    if (*gce).flags & CellFlags::EXTENDED.bits() == 0 {
        grid_get_extended_cell(gl, gce, flags);
    } else if (*gce).c2rust_unnamed.offset >= (*gl).extdsize {
        fatalx(b"offset too big\0".as_ptr() as *const ::core::ffi::c_char);
    }
    (*gl).flags = ((*gl).flags as ::core::ffi::c_int | GRID_LINE_EXTENDED) as u_short;
    if (*gc).link.is_some() {
        (*gl).flags = ((*gl).flags as ::core::ffi::c_int | GRID_LINE_HYPERLINK) as u_short;
    }
    if (*gc).flags.contains(CellFlags::TAB) {
        uc = (*gc).character.width() as utf8_char;
    } else {
        utf8_from_data(&raw const (*gc).character, &raw mut uc);
    }
    gee = (*gl).extddata.offset((*gce).c2rust_unnamed.offset as isize);
    (*gee).data = uc;
    (*gee).attr = (*gc).attributes.bits();
    (*gee).flags = flags.bits();
    (*gee).fg = (*gc).foreground.into();
    (*gee).bg = (*gc).background.into();
    (*gee).us = (*gc).underline_colour.into();
    (*gee).link = (*gc).link.map_or(0, u32::from);
    return gee;
}
unsafe extern "C" fn grid_compact_line(mut gl: *mut grid_line) {
    let mut new_extdsize: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut new_extddata: *mut grid_extd_entry = ::core::ptr::null_mut::<grid_extd_entry>();
    let mut gce: *mut grid_cell_entry = ::core::ptr::null_mut::<grid_cell_entry>();
    let mut gee: *mut grid_extd_entry = ::core::ptr::null_mut::<grid_extd_entry>();
    let mut px: u_int = 0;
    let mut idx: u_int = 0;
    if (*gl).extdsize == 0 as u_int {
        return;
    }
    px = 0 as u_int;
    while px < (*gl).cellsize as u_int {
        gce = (*gl).celldata.offset(px as isize);
        if (*gce).flags & CellFlags::EXTENDED.bits() != 0 {
            new_extdsize += 1;
        }
        px = px.wrapping_add(1);
    }
    if new_extdsize == 0 as ::core::ffi::c_int {
        free((*gl).extddata as *mut ::core::ffi::c_void);
        (*gl).extddata = ::core::ptr::null_mut::<grid_extd_entry>();
        (*gl).extdsize = 0 as u_int;
        return;
    }
    new_extddata = xreallocarray(
        NULL,
        new_extdsize as size_t,
        ::core::mem::size_of::<grid_extd_entry>(),
    ) as *mut grid_extd_entry;
    idx = 0 as u_int;
    px = 0 as u_int;
    while px < (*gl).cellsize as u_int {
        gce = (*gl).celldata.offset(px as isize);
        if (*gce).flags & CellFlags::EXTENDED.bits() != 0 {
            gee = (*gl).extddata.offset((*gce).c2rust_unnamed.offset as isize);
            memcpy(
                new_extddata.offset(idx as isize) as *mut ::core::ffi::c_void,
                gee as *const ::core::ffi::c_void,
                ::core::mem::size_of::<grid_extd_entry>(),
            );
            let c2rust_fresh0 = idx;
            idx = idx.wrapping_add(1);
            (*gce).c2rust_unnamed.offset = c2rust_fresh0;
        }
        px = px.wrapping_add(1);
    }
    free((*gl).extddata as *mut ::core::ffi::c_void);
    (*gl).extddata = new_extddata;
    (*gl).extdsize = new_extdsize as u_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_get_line(mut gd: *mut grid, mut line: u_int) -> *mut grid_line {
    return (*gd).linedata.offset(line as isize);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_line_time(mut gl: *const grid_line) -> time_t {
    if (*gl).time == 0 as u_int {
        return 0 as time_t;
    }
    return start_time.tv_sec + (*gl).time as time_t - 1 as time_t;
}
unsafe extern "C" fn grid_line_set_time(mut gl: *mut grid_line) {
    if current_time == 0 as time_t {
        (*gl).time = 0 as u_int;
    } else {
        (*gl).time = (current_time - start_time.tv_sec + 1 as __time_t) as u_int;
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_adjust_lines(mut gd: *mut grid, mut lines: u_int) {
    (*gd).linedata = xreallocarray(
        (*gd).linedata as *mut ::core::ffi::c_void,
        lines as size_t,
        ::core::mem::size_of::<grid_line>(),
    ) as *mut grid_line;
}
unsafe extern "C" fn grid_clear_cell(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut bg: Colour,
    mut moved: ::core::ffi::c_int,
) {
    let mut gl: *mut grid_line = (*gd).linedata.offset(py as isize);
    let mut gce: *mut grid_cell_entry = (*gl).celldata.offset(px as isize);
    let mut gee: *mut grid_extd_entry = ::core::ptr::null_mut::<grid_extd_entry>();
    let mut old_offset: u_int = (*gce).c2rust_unnamed.offset;
    let mut had_extd: bool = (*gce).flags & CellFlags::EXTENDED.bits() != 0;
    memcpy(
        gce as *mut ::core::ffi::c_void,
        &raw const grid_cleared_entry as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell_entry>(),
    );
    if moved == 0 && had_extd && old_offset < (*gl).extdsize {
        (*gce).flags |= CellFlags::EXTENDED.bits();
        (*gce).c2rust_unnamed.offset = old_offset;
        gee = grid_extended_cell(gl, gce, &raw const grid_cleared_cell);
        if bg != Colour::Default {
            (*gee).bg = bg.into();
        }
    } else if bg != Colour::Default {
        if colour_needs_extended_cell(bg) {
            grid_get_extended_cell(gl, gce, CellFlags::from_bits_retain((*gce).flags));
            gee = grid_extended_cell(gl, gce, &raw const grid_cleared_cell);
            (*gee).bg = bg.into();
        } else {
            let (byte, is_palette) = packed_colour(bg);
            if is_palette {
                (*gce).flags |= CellFlags::BACKGROUND_256.bits();
            }
            (*gce).c2rust_unnamed.data.bg = byte;
        }
    }
}
unsafe extern "C" fn grid_check_y(
    mut gd: *mut grid,
    mut from: *const ::core::ffi::c_char,
    mut py: u_int,
) -> ::core::ffi::c_int {
    if py >= (*gd).hsize.wrapping_add((*gd).sy) {
        log_debug(
            b"%s: y out of range: %u\0".as_ptr() as *const ::core::ffi::c_char,
            from,
            py,
        );
        return -1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_cells_look_equal(
    mut gc1: *const Cell,
    mut gc2: *const Cell,
) -> ::core::ffi::c_int {
    let mut flags1: CellFlags = (*gc1).flags;
    let mut flags2: CellFlags = (*gc2).flags;
    if (*gc1).foreground != (*gc2).foreground || (*gc1).background != (*gc2).background {
        return 0 as ::core::ffi::c_int;
    }
    if (*gc1).attributes != (*gc2).attributes {
        return 0 as ::core::ffi::c_int;
    }
    if flags1.difference(CellFlags::CLEARED) != flags2.difference(CellFlags::CLEARED) {
        return 0 as ::core::ffi::c_int;
    }
    if (*gc1).link != (*gc2).link {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_cells_equal(
    mut gc1: *const Cell,
    mut gc2: *const Cell,
) -> ::core::ffi::c_int {
    if grid_cells_look_equal(gc1, gc2) == 0 {
        return 0 as ::core::ffi::c_int;
    }
    if (*gc1).character.width() as ::core::ffi::c_int
        != (*gc2).character.width() as ::core::ffi::c_int
    {
        return 0 as ::core::ffi::c_int;
    }
    if (*gc1).character.len() as ::core::ffi::c_int != (*gc2).character.len() as ::core::ffi::c_int
    {
        return 0 as ::core::ffi::c_int;
    }
    return (memcmp(
        (*gc1).character.as_ptr() as *const ::core::ffi::c_void,
        (*gc2).character.as_ptr() as *const ::core::ffi::c_void,
        (*gc1).character.len() as size_t,
    ) == 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_set_tab(mut gc: *mut Cell, mut width: u_int) {
    (*gc).flags.insert(CellFlags::TAB);
    (*gc).flags.remove(CellFlags::PADDING);
    // A tab cell is `width` spaces, as many columns wide as it has bytes.
    (*gc).character = Utf8Char::from_parts(
        &[b' '; Utf8Char::CAPACITY][..width as usize],
        width as u_char,
    );
}
unsafe extern "C" fn grid_free_line(mut gd: *mut grid, mut py: u_int) {
    let mut gl: *mut grid_line = (*gd).linedata.offset(py as isize);
    free((*gl).celldata as *mut ::core::ffi::c_void);
    free((*gl).extddata as *mut ::core::ffi::c_void);
    memset(
        gl as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<grid_line>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_free_lines(mut gd: *mut grid, mut py: u_int, mut ny: u_int) {
    let mut yy: u_int = 0;
    yy = py;
    while yy < py.wrapping_add(ny) {
        grid_free_line(gd, yy);
        yy = yy.wrapping_add(1);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_create(mut sx: u_int, mut sy: u_int, mut hlimit: u_int) -> *mut grid {
    let mut gd: *mut grid = ::core::ptr::null_mut::<grid>();
    gd = xcalloc(1 as size_t, ::core::mem::size_of::<grid>()) as *mut grid;
    (*gd).sx = sx;
    (*gd).sy = sy;
    if hlimit != 0 as u_int {
        (*gd).flags = GRID_HISTORY;
    }
    (*gd).hlimit = hlimit;
    if (*gd).sy != 0 as u_int {
        (*gd).linedata =
            xcalloc((*gd).sy as size_t, ::core::mem::size_of::<grid_line>()) as *mut grid_line;
    }
    grid_check_is_clear(gd);
    return gd;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_destroy(mut gd: *mut grid) {
    grid_free_lines(gd, 0 as u_int, (*gd).hsize.wrapping_add((*gd).sy));
    free((*gd).linedata as *mut ::core::ffi::c_void);
    free(gd as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_compare(mut ga: *mut grid, mut gb: *mut grid) -> ::core::ffi::c_int {
    let mut gla: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut glb: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut gca: Cell = Cell::default();
    let mut gcb: Cell = Cell::default();
    let mut xx: u_int = 0;
    let mut yy: u_int = 0;
    if (*ga).sx != (*gb).sx || (*ga).sy != (*gb).sy {
        return 1 as ::core::ffi::c_int;
    }
    yy = 0 as u_int;
    while yy < (*ga).sy {
        gla = (*ga).linedata.offset(yy as isize);
        glb = (*gb).linedata.offset(yy as isize);
        if (*gla).cellsize as ::core::ffi::c_int != (*glb).cellsize as ::core::ffi::c_int {
            return 1 as ::core::ffi::c_int;
        }
        xx = 0 as u_int;
        while xx < (*gla).cellsize as u_int {
            grid_get_cell(ga, xx, yy, &raw mut gca);
            grid_get_cell(gb, xx, yy, &raw mut gcb);
            if grid_cells_equal(&raw mut gca, &raw mut gcb) == 0 {
                return 1 as ::core::ffi::c_int;
            }
            xx = xx.wrapping_add(1);
        }
        yy = yy.wrapping_add(1);
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn grid_trim_history(mut gd: *mut grid, mut ny: u_int) {
    let mut remaining: u_int = 0;
    grid_free_lines(gd, 0 as u_int, ny);
    remaining = (*gd).hsize.wrapping_add((*gd).sy).wrapping_sub(ny);
    memmove(
        (*gd).linedata.offset(0isize) as *mut ::core::ffi::c_void,
        (*gd).linedata.offset(ny as isize) as *const ::core::ffi::c_void,
        (remaining as size_t).wrapping_mul(::core::mem::size_of::<grid_line>()),
    );
    memset(
        (*gd).linedata.offset(remaining as isize) as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        (ny as size_t).wrapping_mul(::core::mem::size_of::<grid_line>()),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_collect_history(mut gd: *mut grid, mut all: ::core::ffi::c_int) {
    let mut ny: u_int = 0;
    if (*gd).hsize == 0 as u_int || (*gd).hsize < (*gd).hlimit {
        return;
    }
    if all != 0 {
        ny = (*gd).hsize.wrapping_sub((*gd).hlimit);
    } else {
        ny = (*gd).hlimit.wrapping_div(10 as u_int);
    }
    if ny < 1 as u_int {
        ny = 1 as u_int;
    }
    if ny > (*gd).hsize {
        ny = (*gd).hsize;
    }
    grid_trim_history(gd, ny);
    (*gd).hsize = (*gd).hsize.wrapping_sub(ny);
    (*gd).scroll_collected = (*gd).scroll_collected.wrapping_add(ny);
    if (*gd).hscrolled > (*gd).hsize {
        (*gd).hscrolled = (*gd).hsize;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_remove_history(mut gd: *mut grid, mut ny: u_int) {
    let mut yy: u_int = 0;
    let mut start: u_int = 0;
    if ny > (*gd).hsize {
        return;
    }
    start = (*gd).hsize.wrapping_add((*gd).sy).wrapping_sub(ny);
    yy = 0 as u_int;
    while yy < ny {
        grid_free_line(gd, start.wrapping_add(yy));
        yy = yy.wrapping_add(1);
    }
    memset(
        (*gd).linedata.offset(start as isize) as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        (ny as size_t).wrapping_mul(::core::mem::size_of::<grid_line>()),
    );
    (*gd).hsize = (*gd).hsize.wrapping_sub(ny);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_scroll_history(mut gd: *mut grid, mut bg: Colour) {
    let mut yy: u_int = 0;
    yy = (*gd).hsize.wrapping_add((*gd).sy);
    (*gd).linedata = xreallocarray(
        (*gd).linedata as *mut ::core::ffi::c_void,
        yy.wrapping_add(1 as u_int) as size_t,
        ::core::mem::size_of::<grid_line>(),
    ) as *mut grid_line;
    grid_empty_line(gd, yy, bg);
    (*gd).hscrolled = (*gd).hscrolled.wrapping_add(1);
    grid_compact_line((*gd).linedata.offset((*gd).hsize as isize));
    grid_line_set_time((*gd).linedata.offset((*gd).hsize as isize));
    (*gd).hsize = (*gd).hsize.wrapping_add(1);
    (*gd).scroll_added = (*gd).scroll_added.wrapping_add(1);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_clear_history(mut gd: *mut grid) {
    grid_trim_history(gd, (*gd).hsize);
    (*gd).hscrolled = 0 as u_int;
    (*gd).hsize = 0 as u_int;
    (*gd).scroll_generation = (*gd).scroll_generation.wrapping_add(1);
    (*gd).linedata = xreallocarray(
        (*gd).linedata as *mut ::core::ffi::c_void,
        (*gd).sy as size_t,
        ::core::mem::size_of::<grid_line>(),
    ) as *mut grid_line;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_scroll_history_region(
    mut gd: *mut grid,
    mut upper: u_int,
    mut lower: u_int,
    mut bg: Colour,
) {
    let mut gl_history: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut gl_upper: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut yy: u_int = 0;
    yy = (*gd).hsize.wrapping_add((*gd).sy);
    (*gd).linedata = xreallocarray(
        (*gd).linedata as *mut ::core::ffi::c_void,
        yy.wrapping_add(1 as u_int) as size_t,
        ::core::mem::size_of::<grid_line>(),
    ) as *mut grid_line;
    gl_history = (*gd).linedata.offset((*gd).hsize as isize);
    memmove(
        gl_history.offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_void,
        gl_history as *const ::core::ffi::c_void,
        ((*gd).sy as size_t).wrapping_mul(::core::mem::size_of::<grid_line>()),
    );
    upper = upper.wrapping_add(1);
    gl_upper = (*gd).linedata.offset(upper as isize);
    lower = lower.wrapping_add(1);
    memcpy(
        gl_history as *mut ::core::ffi::c_void,
        gl_upper as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_line>(),
    );
    grid_line_set_time(gl_history);
    memmove(
        gl_upper as *mut ::core::ffi::c_void,
        gl_upper.offset(1 as ::core::ffi::c_int as isize) as *const ::core::ffi::c_void,
        (lower.wrapping_sub(upper) as size_t).wrapping_mul(::core::mem::size_of::<grid_line>()),
    );
    grid_empty_line(gd, lower, bg);
    (*gd).hscrolled = (*gd).hscrolled.wrapping_add(1);
    (*gd).hsize = (*gd).hsize.wrapping_add(1);
    (*gd).scroll_added = (*gd).scroll_added.wrapping_add(1);
}
unsafe extern "C" fn grid_expand_line(
    mut gd: *mut grid,
    mut py: u_int,
    mut sx: u_int,
    mut bg: Colour,
) {
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut xx: u_int = 0;
    gl = (*gd).linedata.offset(py as isize);
    if sx <= (*gl).cellsize as u_int {
        return;
    }
    if sx < (*gd).sx.wrapping_div(4 as u_int) {
        sx = (*gd).sx.wrapping_div(4 as u_int);
    } else if sx < (*gd).sx.wrapping_div(2 as u_int) {
        sx = (*gd).sx.wrapping_div(2 as u_int);
    } else if (*gd).sx > sx {
        sx = (*gd).sx;
    }
    (*gl).celldata = xreallocarray(
        (*gl).celldata as *mut ::core::ffi::c_void,
        sx as size_t,
        ::core::mem::size_of::<grid_cell_entry>(),
    ) as *mut grid_cell_entry;
    if ((*gl).cellsize as u_int) < sx {
        memset(
            (*gl)
                .celldata
                .offset((*gl).cellsize as ::core::ffi::c_int as isize)
                as *mut ::core::ffi::c_void,
            0 as ::core::ffi::c_int,
            (sx.wrapping_sub((*gl).cellsize as u_int) as size_t)
                .wrapping_mul(::core::mem::size_of::<grid_cell_entry>()),
        );
    }
    xx = (*gl).cellsize as u_int;
    while xx < sx {
        grid_clear_cell(gd, xx, py, bg, 0 as ::core::ffi::c_int);
        xx = xx.wrapping_add(1);
    }
    (*gl).cellsize = sx as u_short;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_empty_line(mut gd: *mut grid, mut py: u_int, mut bg: Colour) {
    memset(
        (*gd).linedata.offset(py as isize) as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<grid_line>(),
    );
    if !bg.is_default_or_terminal() {
        grid_expand_line(gd, py, (*gd).sx, bg);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_peek_line(mut gd: *mut grid, mut py: u_int) -> *const grid_line {
    if grid_check_y(
        gd,
        b"grid_peek_line\0".as_ptr() as *const ::core::ffi::c_char,
        py,
    ) != 0 as ::core::ffi::c_int
    {
        return ::core::ptr::null::<grid_line>();
    }
    return (*gd).linedata.offset(py as isize);
}
unsafe extern "C" fn grid_get_cell1(mut gl: *mut grid_line, mut px: u_int, mut gc: *mut Cell) {
    let mut gce: *mut grid_cell_entry = (*gl).celldata.offset(px as isize);
    let mut gee: *mut grid_extd_entry = ::core::ptr::null_mut::<grid_extd_entry>();
    if (*gce).flags & CellFlags::EXTENDED.bits() != 0 {
        if (*gce).c2rust_unnamed.offset >= (*gl).extdsize {
            memcpy(
                gc as *mut ::core::ffi::c_void,
                &raw const grid_default_cell as *const ::core::ffi::c_void,
                ::core::mem::size_of::<Cell>(),
            );
        } else {
            gee = (*gl).extddata.offset((*gce).c2rust_unnamed.offset as isize);
            (*gc).flags = CellFlags::from_bits_retain((*gee).flags);
            (*gc).attributes = CellAttributes::from_bits_retain((*gee).attr);
            (*gc).foreground = extended_colour((*gee).fg);
            (*gc).background = extended_colour((*gee).bg);
            (*gc).underline_colour = extended_colour((*gee).us);
            (*gc).link = LinkId::try_from((*gee).link).ok();
            if (*gc).flags.contains(CellFlags::TAB) {
                grid_set_tab(gc, (*gee).data);
            } else {
                utf8_to_data((*gee).data, &raw mut (*gc).character);
            }
        }
        return;
    }
    let entry_flags = CellFlags::from_bits_retain((*gce).flags);
    (*gc).flags = entry_flags.difference(CellFlags::FOREGROUND_256 | CellFlags::BACKGROUND_256);
    (*gc).attributes = CellAttributes::from_bits_retain((*gce).c2rust_unnamed.data.attr as u16);
    (*gc).foreground = unpacked_colour(
        (*gce).c2rust_unnamed.data.fg,
        entry_flags.contains(CellFlags::FOREGROUND_256),
    );
    (*gc).background = unpacked_colour(
        (*gce).c2rust_unnamed.data.bg,
        entry_flags.contains(CellFlags::BACKGROUND_256),
    );
    (*gc).underline_colour = Colour::Default;
    utf8_set(&raw mut (*gc).character, (*gce).c2rust_unnamed.data.data);
    (*gc).link = None;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_get_cell(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut gc: *mut Cell,
) {
    if grid_check_y(
        gd,
        b"grid_get_cell\0".as_ptr() as *const ::core::ffi::c_char,
        py,
    ) != 0 as ::core::ffi::c_int
        || px >= (*(*gd).linedata.offset(py as isize)).cellsize as u_int
    {
        memcpy(
            gc as *mut ::core::ffi::c_void,
            &raw const grid_default_cell as *const ::core::ffi::c_void,
            ::core::mem::size_of::<Cell>(),
        );
    } else {
        grid_get_cell1((*gd).linedata.offset(py as isize), px, gc);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_set_cell(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut gc: *const Cell,
) {
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut gce: *mut grid_cell_entry = ::core::ptr::null_mut::<grid_cell_entry>();
    if grid_check_y(
        gd,
        b"grid_set_cell\0".as_ptr() as *const ::core::ffi::c_char,
        py,
    ) != 0 as ::core::ffi::c_int
    {
        return;
    }
    grid_expand_line(gd, py, px.wrapping_add(1 as u_int), Colour::Default);
    gl = (*gd).linedata.offset(py as isize);
    if px.wrapping_add(1 as u_int) > (*gl).cellused as u_int {
        (*gl).cellused = px.wrapping_add(1 as u_int) as u_short;
    }
    gce = (*gl).celldata.offset(px as isize);
    if grid_need_extended_cell(gce, gc) != 0 {
        grid_extended_cell(gl, gce, gc);
    } else {
        grid_store_cell(gce, gc, (*gc).character.first_byte());
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_set_padding(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut bg: Colour,
) {
    let mut gc: Cell = Cell::default();
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_padding_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<Cell>(),
    );
    gc.background = bg;
    grid_set_cell(gd, px, py, &raw mut gc);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_set_cells(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut gc: *const Cell,
    mut s: *const ::core::ffi::c_char,
    mut slen: size_t,
) {
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut gce: *mut grid_cell_entry = ::core::ptr::null_mut::<grid_cell_entry>();
    let mut gee: *mut grid_extd_entry = ::core::ptr::null_mut::<grid_extd_entry>();
    let mut i: u_int = 0;
    if grid_check_y(
        gd,
        b"grid_set_cells\0".as_ptr() as *const ::core::ffi::c_char,
        py,
    ) != 0 as ::core::ffi::c_int
    {
        return;
    }
    grid_expand_line(
        gd,
        py,
        (px as size_t).wrapping_add(slen) as u_int,
        Colour::Default,
    );
    gl = (*gd).linedata.offset(py as isize);
    if (px as size_t).wrapping_add(slen) > (*gl).cellused as size_t {
        (*gl).cellused = (px as size_t).wrapping_add(slen) as u_short;
    }
    i = 0 as u_int;
    while (i as size_t) < slen {
        gce = (*gl).celldata.offset(px.wrapping_add(i) as isize);
        if grid_need_extended_cell(gce, gc) != 0 {
            gee = grid_extended_cell(gl, gce, gc);
            (*gee).data = utf8_build_one(*s.offset(i as isize) as u_char);
        } else {
            grid_store_cell(gce, gc, *s.offset(i as isize) as u_char);
        }
        i = i.wrapping_add(1);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_clear(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut ny: u_int,
    mut bg: Colour,
) {
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut xx: u_int = 0;
    let mut yy: u_int = 0;
    let mut ox: u_int = 0;
    let mut sx: u_int = 0;
    if nx == 0 as u_int || ny == 0 as u_int {
        return;
    }
    if px == 0 as u_int && nx == (*gd).sx {
        grid_clear_lines(gd, py, ny, bg);
        return;
    }
    if grid_check_y(
        gd,
        b"grid_clear\0".as_ptr() as *const ::core::ffi::c_char,
        py,
    ) != 0 as ::core::ffi::c_int
    {
        return;
    }
    if grid_check_y(
        gd,
        b"grid_clear\0".as_ptr() as *const ::core::ffi::c_char,
        py.wrapping_add(ny).wrapping_sub(1 as u_int),
    ) != 0 as ::core::ffi::c_int
    {
        return;
    }
    yy = py;
    while yy < py.wrapping_add(ny) {
        gl = (*gd).linedata.offset(yy as isize);
        sx = (*gd).sx;
        if sx > (*gl).cellsize as u_int {
            sx = (*gl).cellsize as u_int;
        }
        ox = nx;
        's_42: {
            if bg.is_default_or_terminal() {
                if px > sx {
                    break 's_42;
                } else if px.wrapping_add(nx) > sx {
                    ox = sx.wrapping_sub(px);
                }
            }
            grid_expand_line(gd, yy, px.wrapping_add(ox), Colour::Default);
            xx = px;
            while xx < px.wrapping_add(ox) {
                grid_clear_cell(gd, xx, yy, bg, 0 as ::core::ffi::c_int);
                xx = xx.wrapping_add(1);
            }
        }
        yy = yy.wrapping_add(1);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_clear_lines(
    mut gd: *mut grid,
    mut py: u_int,
    mut ny: u_int,
    mut bg: Colour,
) {
    let mut yy: u_int = 0;
    if ny == 0 as u_int {
        return;
    }
    if grid_check_y(
        gd,
        b"grid_clear_lines\0".as_ptr() as *const ::core::ffi::c_char,
        py,
    ) != 0 as ::core::ffi::c_int
    {
        return;
    }
    if grid_check_y(
        gd,
        b"grid_clear_lines\0".as_ptr() as *const ::core::ffi::c_char,
        py.wrapping_add(ny).wrapping_sub(1 as u_int),
    ) != 0 as ::core::ffi::c_int
    {
        return;
    }
    yy = py;
    while yy < py.wrapping_add(ny) {
        grid_free_line(gd, yy);
        grid_empty_line(gd, yy, bg);
        yy = yy.wrapping_add(1);
    }
    if py != 0 as u_int {
        (*(*gd).linedata.offset(py.wrapping_sub(1 as u_int) as isize)).flags =
            ((*(*gd).linedata.offset(py.wrapping_sub(1 as u_int) as isize)).flags
                as ::core::ffi::c_int
                & !GRID_LINE_WRAPPED) as u_short;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_move_lines(
    mut gd: *mut grid,
    mut dy: u_int,
    mut py: u_int,
    mut ny: u_int,
    mut bg: Colour,
) {
    let mut yy: u_int = 0;
    if ny == 0 as u_int || py == dy {
        return;
    }
    if grid_check_y(
        gd,
        b"grid_move_lines\0".as_ptr() as *const ::core::ffi::c_char,
        py,
    ) != 0 as ::core::ffi::c_int
    {
        return;
    }
    if grid_check_y(
        gd,
        b"grid_move_lines\0".as_ptr() as *const ::core::ffi::c_char,
        py.wrapping_add(ny).wrapping_sub(1 as u_int),
    ) != 0 as ::core::ffi::c_int
    {
        return;
    }
    if grid_check_y(
        gd,
        b"grid_move_lines\0".as_ptr() as *const ::core::ffi::c_char,
        dy,
    ) != 0 as ::core::ffi::c_int
    {
        return;
    }
    if grid_check_y(
        gd,
        b"grid_move_lines\0".as_ptr() as *const ::core::ffi::c_char,
        dy.wrapping_add(ny).wrapping_sub(1 as u_int),
    ) != 0 as ::core::ffi::c_int
    {
        return;
    }
    yy = dy;
    while yy < dy.wrapping_add(ny) {
        if !(yy >= py && yy < py.wrapping_add(ny)) {
            grid_free_line(gd, yy);
        }
        yy = yy.wrapping_add(1);
    }
    if dy != 0 as u_int {
        (*(*gd).linedata.offset(dy.wrapping_sub(1 as u_int) as isize)).flags =
            ((*(*gd).linedata.offset(dy.wrapping_sub(1 as u_int) as isize)).flags
                as ::core::ffi::c_int
                & !GRID_LINE_WRAPPED) as u_short;
    }
    memmove(
        (*gd).linedata.offset(dy as isize) as *mut ::core::ffi::c_void,
        (*gd).linedata.offset(py as isize) as *const ::core::ffi::c_void,
        (ny as size_t).wrapping_mul(::core::mem::size_of::<grid_line>()),
    );
    yy = py;
    while yy < py.wrapping_add(ny) {
        if yy < dy || yy >= dy.wrapping_add(ny) {
            grid_empty_line(gd, yy, bg);
        }
        yy = yy.wrapping_add(1);
    }
    if py != 0 as u_int && (py < dy || py >= dy.wrapping_add(ny)) {
        (*(*gd).linedata.offset(py.wrapping_sub(1 as u_int) as isize)).flags =
            ((*(*gd).linedata.offset(py.wrapping_sub(1 as u_int) as isize)).flags
                as ::core::ffi::c_int
                & !GRID_LINE_WRAPPED) as u_short;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_move_cells(
    mut gd: *mut grid,
    mut dx: u_int,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut bg: Colour,
) {
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut xx: u_int = 0;
    if nx == 0 as u_int || px == dx {
        return;
    }
    if grid_check_y(
        gd,
        b"grid_move_cells\0".as_ptr() as *const ::core::ffi::c_char,
        py,
    ) != 0 as ::core::ffi::c_int
    {
        return;
    }
    gl = (*gd).linedata.offset(py as isize);
    grid_expand_line(gd, py, px.wrapping_add(nx), Colour::Default);
    grid_expand_line(gd, py, dx.wrapping_add(nx), Colour::Default);
    memmove(
        (*gl).celldata.offset(dx as isize) as *mut ::core::ffi::c_void,
        (*gl).celldata.offset(px as isize) as *const ::core::ffi::c_void,
        (nx as size_t).wrapping_mul(::core::mem::size_of::<grid_cell_entry>()),
    );
    if dx.wrapping_add(nx) > (*gl).cellused as u_int {
        (*gl).cellused = dx.wrapping_add(nx) as u_short;
    }
    xx = px;
    while xx < px.wrapping_add(nx) {
        if !(xx >= dx && xx < dx.wrapping_add(nx)) {
            grid_clear_cell(gd, xx, py, bg, 1 as ::core::ffi::c_int);
        }
        xx = xx.wrapping_add(1);
    }
}
unsafe extern "C" fn grid_string_cells_fg(
    mut gc: *const Cell,
    mut values: *mut ::core::ffi::c_int,
) -> size_t {
    let mut n: size_t = 0;
    let mut c: ::core::ffi::c_int = 0;
    n = 0 as size_t;
    let colour = (*gc).foreground;
    if let Colour::Theme(theme) = colour {
        c = theme.terminal_colour().index() as ::core::ffi::c_int;
        let c2rust_fresh29 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh29 as isize) = c + 30 as ::core::ffi::c_int;
    } else if let Colour::Palette(index) = colour {
        let c2rust_fresh30 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh30 as isize) = 38 as ::core::ffi::c_int;
        let c2rust_fresh31 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh31 as isize) = 5 as ::core::ffi::c_int;
        let c2rust_fresh32 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh32 as isize) = index as ::core::ffi::c_int;
    } else if let Colour::Rgb(r, g, b) = colour {
        let c2rust_fresh33 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh33 as isize) = 38 as ::core::ffi::c_int;
        let c2rust_fresh34 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh34 as isize) = 2 as ::core::ffi::c_int;
        let c2rust_fresh35 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh35 as isize) = r as ::core::ffi::c_int;
        let c2rust_fresh36 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh36 as isize) = g as ::core::ffi::c_int;
        let c2rust_fresh37 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh37 as isize) = b as ::core::ffi::c_int;
    } else {
        match colour {
            Colour::Basic(ansi) => {
                let c2rust_fresh38 = n;
                n = n.wrapping_add(1);
                *values.offset(c2rust_fresh38 as isize) =
                    30 + ::core::ffi::c_int::from(ansi.index());
            }
            // tmux tests the theme flag first, which -1 has set; its index past the
            // theme table then falls back to the default colour.
            Colour::Default | Colour::Unset => {
                let c2rust_fresh39 = n;
                n = n.wrapping_add(1);
                *values.offset(c2rust_fresh39 as isize) = 39 as ::core::ffi::c_int;
            }
            Colour::Bright(ansi) => {
                let c2rust_fresh40 = n;
                n = n.wrapping_add(1);
                *values.offset(c2rust_fresh40 as isize) =
                    90 + ::core::ffi::c_int::from(ansi.index());
            }
            _ => {}
        }
    }
    return n;
}
unsafe extern "C" fn grid_string_cells_bg(
    mut gc: *const Cell,
    mut values: *mut ::core::ffi::c_int,
) -> size_t {
    let mut n: size_t = 0;
    let mut c: ::core::ffi::c_int = 0;
    n = 0 as size_t;
    let colour = (*gc).background;
    if let Colour::Theme(theme) = colour {
        c = theme.terminal_colour().index() as ::core::ffi::c_int;
        let c2rust_fresh16 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh16 as isize) = c + 40 as ::core::ffi::c_int;
    } else if let Colour::Palette(index) = colour {
        let c2rust_fresh17 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh17 as isize) = 48 as ::core::ffi::c_int;
        let c2rust_fresh18 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh18 as isize) = 5 as ::core::ffi::c_int;
        let c2rust_fresh19 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh19 as isize) = index as ::core::ffi::c_int;
    } else if let Colour::Rgb(r, g, b) = colour {
        let c2rust_fresh20 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh20 as isize) = 48 as ::core::ffi::c_int;
        let c2rust_fresh21 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh21 as isize) = 2 as ::core::ffi::c_int;
        let c2rust_fresh22 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh22 as isize) = r as ::core::ffi::c_int;
        let c2rust_fresh23 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh23 as isize) = g as ::core::ffi::c_int;
        let c2rust_fresh24 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh24 as isize) = b as ::core::ffi::c_int;
    } else {
        match colour {
            Colour::Basic(ansi) => {
                let c2rust_fresh25 = n;
                n = n.wrapping_add(1);
                *values.offset(c2rust_fresh25 as isize) =
                    40 + ::core::ffi::c_int::from(ansi.index());
            }
            // As for the foreground: tmux prints -1 as the default colour.
            Colour::Default | Colour::Unset => {
                let c2rust_fresh26 = n;
                n = n.wrapping_add(1);
                *values.offset(c2rust_fresh26 as isize) = 49 as ::core::ffi::c_int;
            }
            Colour::Bright(ansi) => {
                let c2rust_fresh27 = n;
                n = n.wrapping_add(1);
                *values.offset(c2rust_fresh27 as isize) =
                    100 + ::core::ffi::c_int::from(ansi.index());
            }
            _ => {}
        }
    }
    return n;
}
unsafe extern "C" fn grid_string_cells_us(
    mut gc: *const Cell,
    mut values: *mut ::core::ffi::c_int,
) -> size_t {
    let mut n: size_t = 0;
    let mut c: ::core::ffi::c_int = 0;
    n = 0 as size_t;
    let colour = (*gc).underline_colour;
    if colour == Colour::Unset {
        // As for the foreground: tmux prints -1 as the default underline colour.
        *values.offset(n as isize) = 59;
        n = n.wrapping_add(1);
    } else if let Colour::Theme(theme) = colour {
        c = theme.terminal_colour().index() as ::core::ffi::c_int;
        let c2rust_fresh4 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh4 as isize) = 58 as ::core::ffi::c_int;
        let c2rust_fresh5 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh5 as isize) = 5 as ::core::ffi::c_int;
        let c2rust_fresh6 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh6 as isize) = c;
    } else if let Colour::Palette(index) = colour {
        let c2rust_fresh7 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh7 as isize) = 58 as ::core::ffi::c_int;
        let c2rust_fresh8 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh8 as isize) = 5 as ::core::ffi::c_int;
        let c2rust_fresh9 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh9 as isize) = index as ::core::ffi::c_int;
    } else if let Colour::Rgb(r, g, b) = colour {
        let c2rust_fresh10 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh10 as isize) = 58 as ::core::ffi::c_int;
        let c2rust_fresh11 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh11 as isize) = 2 as ::core::ffi::c_int;
        let c2rust_fresh12 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh12 as isize) = r as ::core::ffi::c_int;
        let c2rust_fresh13 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh13 as isize) = g as ::core::ffi::c_int;
        let c2rust_fresh14 = n;
        n = n.wrapping_add(1);
        *values.offset(c2rust_fresh14 as isize) = b as ::core::ffi::c_int;
    }
    return n;
}
unsafe extern "C" fn grid_string_cells_add_code(
    mut buf: *mut ::core::ffi::c_char,
    mut len: size_t,
    mut n: u_int,
    mut s: *mut ::core::ffi::c_int,
    mut newc: *mut ::core::ffi::c_int,
    mut oldc: *mut ::core::ffi::c_int,
    mut nnewc: size_t,
    mut noldc: size_t,
    mut flags: ::core::ffi::c_int,
) {
    let mut i: u_int = 0;
    let mut tmp: [::core::ffi::c_char; 64] = [0; 64];
    let mut reset: ::core::ffi::c_int =
        (n != 0 as u_int && *s.offset(0isize) == 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
    if nnewc == 0 as size_t {
        return;
    }
    if reset == 0
        && nnewc == noldc
        && memcmp(
            newc as *const ::core::ffi::c_void,
            oldc as *const ::core::ffi::c_void,
            nnewc.wrapping_mul(::core::mem::size_of::<::core::ffi::c_int>()),
        ) == 0 as ::core::ffi::c_int
    {
        return;
    }
    if reset != 0
        && (*newc.offset(0isize) == 49 as ::core::ffi::c_int
            || *newc.offset(0isize) == 39 as ::core::ffi::c_int)
    {
        return;
    }
    if flags & GRID_STRING_ESCAPE_SEQUENCES != 0 {
        strlcat(buf, b"\\033[\0".as_ptr() as *const ::core::ffi::c_char, len);
    } else {
        strlcat(buf, b"\x1B[\0".as_ptr() as *const ::core::ffi::c_char, len);
    }
    i = 0 as u_int;
    while (i as size_t) < nnewc {
        if (i.wrapping_add(1 as u_int) as size_t) < nnewc {
            xsnprintf(
                &raw mut tmp as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                b"%d;\0".as_ptr() as *const ::core::ffi::c_char,
                *newc.offset(i as isize),
            );
        } else {
            xsnprintf(
                &raw mut tmp as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                b"%d\0".as_ptr() as *const ::core::ffi::c_char,
                *newc.offset(i as isize),
            );
        }
        strlcat(buf, &raw mut tmp as *mut ::core::ffi::c_char, len);
        i = i.wrapping_add(1);
    }
    strlcat(buf, b"m\0".as_ptr() as *const ::core::ffi::c_char, len);
}
unsafe extern "C" fn grid_string_cells_add_hyperlink(
    mut buf: *mut ::core::ffi::c_char,
    mut len: size_t,
    mut id: *const ::core::ffi::c_char,
    mut uri: *const ::core::ffi::c_char,
    mut flags: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if strlen(uri)
        .wrapping_add(strlen(id))
        .wrapping_add(17 as size_t)
        >= len
    {
        return 0 as ::core::ffi::c_int;
    }
    if flags & GRID_STRING_ESCAPE_SEQUENCES != 0 {
        strlcat(
            buf,
            b"\\033]8;\0".as_ptr() as *const ::core::ffi::c_char,
            len,
        );
    } else {
        strlcat(
            buf,
            b"\x1B]8;\0".as_ptr() as *const ::core::ffi::c_char,
            len,
        );
    }
    if *id as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        xasprintf(
            &raw mut tmp,
            b"id=%s;\0".as_ptr() as *const ::core::ffi::c_char,
            id,
        );
        strlcat(buf, tmp, len);
        free(tmp as *mut ::core::ffi::c_void);
    } else {
        strlcat(buf, b";\0".as_ptr() as *const ::core::ffi::c_char, len);
    }
    strlcat(buf, uri, len);
    if flags & GRID_STRING_ESCAPE_SEQUENCES != 0 {
        strlcat(
            buf,
            b"\\033\\\\\0".as_ptr() as *const ::core::ffi::c_char,
            len,
        );
    } else {
        strlcat(buf, b"\x1B\\\0".as_ptr() as *const ::core::ffi::c_char, len);
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn grid_string_cells_code(
    mut lastgc: *const Cell,
    mut gc: *const Cell,
    mut buf: *mut ::core::ffi::c_char,
    mut len: size_t,
    mut flags: ::core::ffi::c_int,
    mut sc: *mut screen,
    mut has_link: *mut ::core::ffi::c_int,
) {
    let mut oldc: [::core::ffi::c_int; 64] = [0; 64];
    let mut newc: [::core::ffi::c_int; 64] = [0; 64];
    let mut s: [::core::ffi::c_int; 128] = [0; 128];
    let mut noldc: size_t = 0;
    let mut nnewc: size_t = 0;
    let mut n: size_t = 0;
    let mut i: size_t = 0;
    let mut attr: CellAttributes = (*gc).attributes;
    let mut lastattr: CellAttributes = (*lastgc).attributes;
    let mut tmp: [::core::ffi::c_char; 64] = [0; 64];
    static mut attrs: [C2Rust_Unnamed_1; 13] = [
        C2Rust_Unnamed_1 {
            mask: CellAttributes::BRIGHT,
            code: 1 as u_int,
        },
        C2Rust_Unnamed_1 {
            mask: CellAttributes::DIM,
            code: 2 as u_int,
        },
        C2Rust_Unnamed_1 {
            mask: CellAttributes::ITALICS,
            code: 3 as u_int,
        },
        C2Rust_Unnamed_1 {
            mask: CellAttributes::UNDERSCORE,
            code: 4 as u_int,
        },
        C2Rust_Unnamed_1 {
            mask: CellAttributes::BLINK,
            code: 5 as u_int,
        },
        C2Rust_Unnamed_1 {
            mask: CellAttributes::REVERSE,
            code: 7 as u_int,
        },
        C2Rust_Unnamed_1 {
            mask: CellAttributes::HIDDEN,
            code: 8 as u_int,
        },
        C2Rust_Unnamed_1 {
            mask: CellAttributes::STRIKETHROUGH,
            code: 9 as u_int,
        },
        C2Rust_Unnamed_1 {
            mask: CellAttributes::DOUBLE_UNDERSCORE,
            code: 42 as u_int,
        },
        C2Rust_Unnamed_1 {
            mask: CellAttributes::CURLY_UNDERSCORE,
            code: 43 as u_int,
        },
        C2Rust_Unnamed_1 {
            mask: CellAttributes::DOTTED_UNDERSCORE,
            code: 44 as u_int,
        },
        C2Rust_Unnamed_1 {
            mask: CellAttributes::DASHED_UNDERSCORE,
            code: 45 as u_int,
        },
        C2Rust_Unnamed_1 {
            mask: CellAttributes::OVERLINE,
            code: 53 as u_int,
        },
    ];
    n = 0 as size_t;
    i = 0 as size_t;
    while i < ::core::mem::size_of::<[C2Rust_Unnamed_1; 13]>()
        .wrapping_div(::core::mem::size_of::<C2Rust_Unnamed_1>())
    {
        if !attr.contains(attrs[i].mask) && lastattr.contains(attrs[i].mask)
            || (*lastgc).underline_colour != Colour::Default
                && (*gc).underline_colour == Colour::Default
        {
            let c2rust_fresh1 = n;
            n = n.wrapping_add(1);
            s[c2rust_fresh1] = 0 as ::core::ffi::c_int;
            lastattr &= CellAttributes::CHARSET;
            break;
        } else {
            i = i.wrapping_add(1);
        }
    }
    i = 0 as size_t;
    while i < ::core::mem::size_of::<[C2Rust_Unnamed_1; 13]>()
        .wrapping_div(::core::mem::size_of::<C2Rust_Unnamed_1>())
    {
        if attr.contains(attrs[i].mask) && !lastattr.contains(attrs[i].mask) {
            let c2rust_fresh2 = n;
            n = n.wrapping_add(1);
            s[c2rust_fresh2] = attrs[i].code as ::core::ffi::c_int;
        }
        i = i.wrapping_add(1);
    }
    *buf = '\0' as ::core::ffi::c_char;
    if n > 0 as size_t {
        if flags & GRID_STRING_ESCAPE_SEQUENCES != 0 {
            strlcat(buf, b"\\033[\0".as_ptr() as *const ::core::ffi::c_char, len);
        } else {
            strlcat(buf, b"\x1B[\0".as_ptr() as *const ::core::ffi::c_char, len);
        }
        i = 0 as size_t;
        while i < n {
            if s[i] < 10 as ::core::ffi::c_int {
                xsnprintf(
                    &raw mut tmp as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                    b"%d\0".as_ptr() as *const ::core::ffi::c_char,
                    s[i],
                );
            } else {
                xsnprintf(
                    &raw mut tmp as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                    b"%d:%d\0".as_ptr() as *const ::core::ffi::c_char,
                    s[i] / 10 as ::core::ffi::c_int,
                    s[i] % 10 as ::core::ffi::c_int,
                );
            }
            strlcat(buf, &raw mut tmp as *mut ::core::ffi::c_char, len);
            if i.wrapping_add(1 as size_t) < n {
                strlcat(buf, b";\0".as_ptr() as *const ::core::ffi::c_char, len);
            }
            i = i.wrapping_add(1);
        }
        strlcat(buf, b"m\0".as_ptr() as *const ::core::ffi::c_char, len);
    }
    nnewc = grid_string_cells_fg(gc, &raw mut newc as *mut ::core::ffi::c_int);
    noldc = grid_string_cells_fg(lastgc, &raw mut oldc as *mut ::core::ffi::c_int);
    grid_string_cells_add_code(
        buf,
        len,
        n as u_int,
        &raw mut s as *mut ::core::ffi::c_int,
        &raw mut newc as *mut ::core::ffi::c_int,
        &raw mut oldc as *mut ::core::ffi::c_int,
        nnewc,
        noldc,
        flags,
    );
    nnewc = grid_string_cells_bg(gc, &raw mut newc as *mut ::core::ffi::c_int);
    noldc = grid_string_cells_bg(lastgc, &raw mut oldc as *mut ::core::ffi::c_int);
    grid_string_cells_add_code(
        buf,
        len,
        n as u_int,
        &raw mut s as *mut ::core::ffi::c_int,
        &raw mut newc as *mut ::core::ffi::c_int,
        &raw mut oldc as *mut ::core::ffi::c_int,
        nnewc,
        noldc,
        flags,
    );
    nnewc = grid_string_cells_us(gc, &raw mut newc as *mut ::core::ffi::c_int);
    noldc = grid_string_cells_us(lastgc, &raw mut oldc as *mut ::core::ffi::c_int);
    grid_string_cells_add_code(
        buf,
        len,
        n as u_int,
        &raw mut s as *mut ::core::ffi::c_int,
        &raw mut newc as *mut ::core::ffi::c_int,
        &raw mut oldc as *mut ::core::ffi::c_int,
        nnewc,
        noldc,
        flags,
    );
    if attr.contains(CellAttributes::CHARSET) && !lastattr.contains(CellAttributes::CHARSET) {
        if flags & GRID_STRING_ESCAPE_SEQUENCES != 0 {
            strlcat(buf, b"\\016\0".as_ptr() as *const ::core::ffi::c_char, len);
        } else {
            strlcat(buf, b"\x0E\0".as_ptr() as *const ::core::ffi::c_char, len);
        }
    }
    if !attr.contains(CellAttributes::CHARSET) && lastattr.contains(CellAttributes::CHARSET) {
        if flags & GRID_STRING_ESCAPE_SEQUENCES != 0 {
            strlcat(buf, b"\\017\0".as_ptr() as *const ::core::ffi::c_char, len);
        } else {
            strlcat(buf, b"\x0F\0".as_ptr() as *const ::core::ffi::c_char, len);
        }
    }
    if !sc.is_null() && !(*sc).hyperlinks.is_null() && (*lastgc).link != (*gc).link {
        if let Some(hyperlink) = (*gc)
            .link
            .and_then(|link| hyperlinks_get((*sc).hyperlinks, link))
        {
            *has_link = grid_string_cells_add_hyperlink(
                buf,
                len,
                hyperlink.internal_id().as_ptr(),
                hyperlink.uri().as_ptr(),
                flags,
            );
        } else if *has_link != 0 {
            grid_string_cells_add_hyperlink(
                buf,
                len,
                b"\0".as_ptr() as *const ::core::ffi::c_char,
                b"\0".as_ptr() as *const ::core::ffi::c_char,
                flags,
            );
            *has_link = 0 as ::core::ffi::c_int;
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_string_cells(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut lastgc: *mut *mut Cell,
    mut flags: ::core::ffi::c_int,
    mut s: *mut screen,
) -> *mut ::core::ffi::c_char {
    let mut gc: Cell = Cell::default();
    static mut lastgc1: Cell = Cell::ZEROED;
    let mut data: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut code: [::core::ffi::c_char; 8192] = [0; 8192];
    let mut len: size_t = 0;
    let mut off: size_t = 0;
    let mut size: size_t = 0;
    let mut codelen: size_t = 0;
    let mut xx: u_int = 0;
    let mut end: u_int = 0;
    let mut has_link: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut gl: *const grid_line = ::core::ptr::null::<grid_line>();
    if !lastgc.is_null() && (*lastgc).is_null() {
        memcpy(
            &raw mut lastgc1 as *mut ::core::ffi::c_void,
            &raw const grid_default_cell as *const ::core::ffi::c_void,
            ::core::mem::size_of::<Cell>(),
        );
        *lastgc = &raw mut lastgc1;
    }
    len = 128 as size_t;
    buf = xmalloc(len) as *mut ::core::ffi::c_char;
    off = 0 as size_t;
    gl = grid_peek_line(gd, py);
    if gl.is_null() {
        *buf.offset(0isize) = '\0' as ::core::ffi::c_char;
        return buf;
    }
    if flags & GRID_STRING_EMPTY_CELLS != 0 {
        end = (*gl).cellsize as u_int;
    } else {
        end = (*gl).cellused as u_int;
    }
    xx = px;
    while xx < px.wrapping_add(nx) {
        if xx >= end {
            break;
        }
        grid_get_cell(gd, xx, py, &raw mut gc);
        if !gc.flags.contains(CellFlags::PADDING) {
            if !lastgc.is_null() && flags & GRID_STRING_WITH_SEQUENCES != 0 {
                grid_string_cells_code(
                    *lastgc,
                    &raw mut gc,
                    &raw mut code as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 8192]>(),
                    flags,
                    s,
                    &raw mut has_link,
                );
                codelen = strlen(&raw mut code as *mut ::core::ffi::c_char);
                memcpy(
                    *lastgc as *mut ::core::ffi::c_void,
                    &raw mut gc as *const ::core::ffi::c_void,
                    ::core::mem::size_of::<Cell>(),
                );
            } else {
                codelen = 0 as size_t;
            }
            if gc.flags.contains(CellFlags::TAB) {
                data = b"\t\0".as_ptr() as *const ::core::ffi::c_char;
                size = 1 as size_t;
            } else {
                data = gc.character.as_ptr() as *const ::core::ffi::c_char;
                size = gc.character.len() as size_t;
                if flags & GRID_STRING_ESCAPE_SEQUENCES != 0
                    && size == 1 as size_t
                    && *data as ::core::ffi::c_int == '\\' as ::core::ffi::c_int
                {
                    data = b"\\\\\0".as_ptr() as *const ::core::ffi::c_char;
                    size = 2 as size_t;
                }
            }
            while len
                < off
                    .wrapping_add(size)
                    .wrapping_add(codelen)
                    .wrapping_add(1 as size_t)
            {
                buf = xreallocarray(buf as *mut ::core::ffi::c_void, 2 as size_t, len)
                    as *mut ::core::ffi::c_char;
                len = len.wrapping_mul(2 as size_t);
            }
            if codelen != 0 as size_t {
                memcpy(
                    buf.offset(off as isize) as *mut ::core::ffi::c_void,
                    &raw mut code as *mut ::core::ffi::c_char as *const ::core::ffi::c_void,
                    codelen,
                );
                off = off.wrapping_add(codelen);
            }
            memcpy(
                buf.offset(off as isize) as *mut ::core::ffi::c_void,
                data as *const ::core::ffi::c_void,
                size,
            );
            off = off.wrapping_add(size);
        }
        xx = xx.wrapping_add(1);
    }
    if has_link != 0 {
        grid_string_cells_add_hyperlink(
            &raw mut code as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 8192]>(),
            b"\0".as_ptr() as *const ::core::ffi::c_char,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
            flags,
        );
        codelen = strlen(&raw mut code as *mut ::core::ffi::c_char);
        while len
            < off
                .wrapping_add(size)
                .wrapping_add(codelen)
                .wrapping_add(1 as size_t)
        {
            buf = xreallocarray(buf as *mut ::core::ffi::c_void, 2 as size_t, len)
                as *mut ::core::ffi::c_char;
            len = len.wrapping_mul(2 as size_t);
        }
        memcpy(
            buf.offset(off as isize) as *mut ::core::ffi::c_void,
            &raw mut code as *mut ::core::ffi::c_char as *const ::core::ffi::c_void,
            codelen,
        );
        off = off.wrapping_add(codelen);
    }
    if flags & GRID_STRING_TRIM_SPACES != 0 {
        while off > 0 as size_t
            && *buf.offset(off.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
                == ' ' as ::core::ffi::c_int
        {
            off = off.wrapping_sub(1);
        }
    }
    *buf.offset(off as isize) = '\0' as ::core::ffi::c_char;
    return buf;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_duplicate_lines(
    mut dst: *mut grid,
    mut dy: u_int,
    mut src: *mut grid,
    mut sy: u_int,
    mut ny: u_int,
) {
    let mut dstl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut srcl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut yy: u_int = 0;
    if dy.wrapping_add(ny) > (*dst).hsize.wrapping_add((*dst).sy) {
        ny = (*dst).hsize.wrapping_add((*dst).sy).wrapping_sub(dy);
    }
    if sy.wrapping_add(ny) > (*src).hsize.wrapping_add((*src).sy) {
        ny = (*src).hsize.wrapping_add((*src).sy).wrapping_sub(sy);
    }
    grid_free_lines(dst, dy, ny);
    yy = 0 as u_int;
    while yy < ny {
        srcl = (*src).linedata.offset(sy as isize);
        dstl = (*dst).linedata.offset(dy as isize);
        memcpy(
            dstl as *mut ::core::ffi::c_void,
            srcl as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_line>(),
        );
        if (*srcl).cellsize as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
            (*dstl).celldata = xreallocarray(
                NULL,
                (*srcl).cellsize as size_t,
                ::core::mem::size_of::<grid_cell_entry>(),
            ) as *mut grid_cell_entry;
            memcpy(
                (*dstl).celldata as *mut ::core::ffi::c_void,
                (*srcl).celldata as *const ::core::ffi::c_void,
                ((*srcl).cellsize as size_t)
                    .wrapping_mul(::core::mem::size_of::<grid_cell_entry>()),
            );
        } else {
            (*dstl).celldata = ::core::ptr::null_mut::<grid_cell_entry>();
        }
        if (*srcl).extdsize != 0 as u_int {
            (*dstl).extdsize = (*srcl).extdsize;
            (*dstl).extddata = xreallocarray(
                NULL,
                (*dstl).extdsize as size_t,
                ::core::mem::size_of::<grid_extd_entry>(),
            ) as *mut grid_extd_entry;
            memcpy(
                (*dstl).extddata as *mut ::core::ffi::c_void,
                (*srcl).extddata as *const ::core::ffi::c_void,
                ((*dstl).extdsize as size_t)
                    .wrapping_mul(::core::mem::size_of::<grid_extd_entry>()),
            );
        } else {
            (*dstl).extddata = ::core::ptr::null_mut::<grid_extd_entry>();
        }
        sy = sy.wrapping_add(1);
        dy = dy.wrapping_add(1);
        yy = yy.wrapping_add(1);
    }
}
unsafe extern "C" fn grid_reflow_dead(mut gl: *mut grid_line) {
    memset(
        gl as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<grid_line>(),
    );
    (*gl).flags = GRID_LINE_DEAD as u_short;
}
unsafe extern "C" fn grid_reflow_add(mut gd: *mut grid, mut n: u_int) -> *mut grid_line {
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut sy: u_int = (*gd).sy.wrapping_add(n);
    (*gd).linedata = xreallocarray(
        (*gd).linedata as *mut ::core::ffi::c_void,
        sy as size_t,
        ::core::mem::size_of::<grid_line>(),
    ) as *mut grid_line;
    gl = (*gd).linedata.offset((*gd).sy as isize);
    memset(
        gl as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        (n as size_t).wrapping_mul(::core::mem::size_of::<grid_line>()),
    );
    (*gd).sy = sy;
    return gl;
}
unsafe extern "C" fn grid_reflow_move(
    mut gd: *mut grid,
    mut from: *mut grid_line,
) -> *mut grid_line {
    let mut to: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    to = grid_reflow_add(gd, 1 as u_int);
    memcpy(
        to as *mut ::core::ffi::c_void,
        from as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_line>(),
    );
    grid_reflow_dead(from);
    return to;
}
unsafe extern "C" fn grid_reflow_join(
    mut target: *mut grid,
    mut gd: *mut grid,
    mut sx: u_int,
    mut yy: u_int,
    mut width: u_int,
    mut already: ::core::ffi::c_int,
) {
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut from: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut gc: Cell = Cell::default();
    let mut lines: u_int = 0;
    let mut left: u_int = 0;
    let mut i: u_int = 0;
    let mut to: u_int = 0;
    let mut line: u_int = 0;
    let mut want: u_int = 0 as u_int;
    let mut at: u_int = 0;
    let mut wrapped: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
    if already == 0 {
        to = (*target).sy;
        gl = grid_reflow_move(target, (*gd).linedata.offset(yy as isize));
    } else {
        to = (*target).sy.wrapping_sub(1 as u_int);
        gl = (*target).linedata.offset(to as isize);
    }
    at = (*gl).cellused as u_int;
    lines = 0 as u_int;
    while yy.wrapping_add(1 as u_int).wrapping_add(lines) != (*gd).hsize.wrapping_add((*gd).sy) {
        line = yy.wrapping_add(1 as u_int).wrapping_add(lines);
        if !((*(*gd).linedata.offset(line as isize)).flags as ::core::ffi::c_int)
            & GRID_LINE_WRAPPED
            != 0
        {
            wrapped = 0 as ::core::ffi::c_int;
        }
        if (*(*gd).linedata.offset(line as isize)).cellused as ::core::ffi::c_int
            == 0 as ::core::ffi::c_int
        {
            if wrapped == 0 {
                break;
            }
            lines = lines.wrapping_add(1);
        } else {
            grid_get_cell1(
                (*gd).linedata.offset(line as isize),
                0 as u_int,
                &raw mut gc,
            );
            if width.wrapping_add(gc.character.width() as u_int) > sx {
                break;
            }
            width = width.wrapping_add(gc.character.width() as u_int);
            grid_set_cell(target, at, to, &raw mut gc);
            at = at.wrapping_add(1);
            from = (*gd).linedata.offset(line as isize);
            want = 1 as u_int;
            while want < (*from).cellused as u_int {
                grid_get_cell1(from, want, &raw mut gc);
                if width.wrapping_add(gc.character.width() as u_int) > sx {
                    break;
                }
                width = width.wrapping_add(gc.character.width() as u_int);
                grid_set_cell(target, at, to, &raw mut gc);
                at = at.wrapping_add(1);
                want = want.wrapping_add(1);
            }
            lines = lines.wrapping_add(1);
            if wrapped == 0 || want != (*from).cellused as u_int || width == sx {
                break;
            }
        }
    }
    if lines == 0 as u_int || from.is_null() {
        return;
    }
    left = ((*from).cellused as u_int).wrapping_sub(want);
    if left != 0 as u_int {
        grid_move_cells(
            gd,
            0 as u_int,
            want,
            yy.wrapping_add(lines),
            left,
            Colour::Default,
        );
        (*from).cellused = left as u_short;
        (*from).cellsize = (*from).cellused;
        lines = lines.wrapping_sub(1);
    } else if wrapped == 0 {
        (*gl).flags = ((*gl).flags as ::core::ffi::c_int & !GRID_LINE_WRAPPED) as u_short;
    }
    i = yy.wrapping_add(1 as u_int);
    while i < yy.wrapping_add(1 as u_int).wrapping_add(lines) {
        free((*(*gd).linedata.offset(i as isize)).celldata as *mut ::core::ffi::c_void);
        free((*(*gd).linedata.offset(i as isize)).extddata as *mut ::core::ffi::c_void);
        grid_reflow_dead((*gd).linedata.offset(i as isize));
        i = i.wrapping_add(1);
    }
    if (*gd).hscrolled > to.wrapping_add(lines) {
        (*gd).hscrolled = (*gd).hscrolled.wrapping_sub(lines);
    } else if (*gd).hscrolled > to {
        (*gd).hscrolled = to;
    }
}
unsafe extern "C" fn grid_reflow_split(
    mut target: *mut grid,
    mut gd: *mut grid,
    mut sx: u_int,
    mut yy: u_int,
    mut at: u_int,
) {
    let mut gl: *mut grid_line = (*gd).linedata.offset(yy as isize);
    let mut first: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut gc: Cell = Cell::default();
    let mut line: u_int = 0;
    let mut lines: u_int = 0;
    let mut width: u_int = 0;
    let mut i: u_int = 0;
    let mut xx: u_int = 0;
    let mut used: u_int = (*gl).cellused as u_int;
    let mut flags: ::core::ffi::c_int = (*gl).flags as ::core::ffi::c_int;
    if !((*gl).flags as ::core::ffi::c_int) & GRID_LINE_EXTENDED != 0 {
        lines = (1 as u_int).wrapping_add(
            (((*gl).cellused as ::core::ffi::c_int - 1 as ::core::ffi::c_int) as u_int)
                .wrapping_div(sx),
        );
    } else {
        lines = 2 as u_int;
        width = 0 as u_int;
        i = at;
        while i < used {
            grid_get_cell1(gl, i, &raw mut gc);
            if width.wrapping_add(gc.character.width() as u_int) > sx {
                lines = lines.wrapping_add(1);
                width = 0 as u_int;
            }
            width = width.wrapping_add(gc.character.width() as u_int);
            i = i.wrapping_add(1);
        }
    }
    line = (*target).sy.wrapping_add(1 as u_int);
    first = grid_reflow_add(target, lines);
    width = 0 as u_int;
    xx = 0 as u_int;
    i = at;
    while i < used {
        grid_get_cell1(gl, i, &raw mut gc);
        if width.wrapping_add(gc.character.width() as u_int) > sx {
            (*(*target).linedata.offset(line as isize)).flags =
                ((*(*target).linedata.offset(line as isize)).flags as ::core::ffi::c_int
                    | GRID_LINE_WRAPPED) as u_short;
            line = line.wrapping_add(1);
            width = 0 as u_int;
            xx = 0 as u_int;
        }
        width = width.wrapping_add(gc.character.width() as u_int);
        grid_set_cell(target, xx, line, &raw mut gc);
        xx = xx.wrapping_add(1);
        i = i.wrapping_add(1);
    }
    if flags & GRID_LINE_WRAPPED != 0 {
        (*(*target).linedata.offset(line as isize)).flags =
            ((*(*target).linedata.offset(line as isize)).flags as ::core::ffi::c_int
                | GRID_LINE_WRAPPED) as u_short;
    }
    (*gl).cellused = at as u_short;
    (*gl).cellsize = (*gl).cellused;
    (*gl).flags = ((*gl).flags as ::core::ffi::c_int | GRID_LINE_WRAPPED) as u_short;
    memcpy(
        first as *mut ::core::ffi::c_void,
        gl as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_line>(),
    );
    grid_reflow_dead(gl);
    if yy <= (*gd).hscrolled {
        (*gd).hscrolled = (*gd).hscrolled.wrapping_add(lines.wrapping_sub(1 as u_int));
    }
    if width < sx && flags & GRID_LINE_WRAPPED != 0 {
        grid_reflow_join(target, gd, sx, yy, width, 1 as ::core::ffi::c_int);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_reflow(mut gd: *mut grid, mut sx: u_int) {
    let mut target: *mut grid = ::core::ptr::null_mut::<grid>();
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut gc: Cell = Cell::default();
    let mut yy: u_int = 0;
    let mut width: u_int = 0;
    let mut i: u_int = 0;
    let mut at: u_int = 0;
    target = grid_create((*gd).sx, 0 as u_int, 0 as u_int);
    yy = 0 as u_int;
    while yy < (*gd).hsize.wrapping_add((*gd).sy) {
        gl = (*gd).linedata.offset(yy as isize);
        if (*gl).flags as ::core::ffi::c_int & GRID_LINE_DEAD == 0 {
            width = 0 as u_int;
            at = width;
            if !((*gl).flags as ::core::ffi::c_int) & GRID_LINE_EXTENDED != 0 {
                width = (*gl).cellused as u_int;
                if width > sx {
                    at = sx;
                } else {
                    at = width;
                }
            } else {
                i = 0 as u_int;
                while i < (*gl).cellused as u_int {
                    grid_get_cell1(gl, i, &raw mut gc);
                    if at == 0 as u_int && width.wrapping_add(gc.character.width() as u_int) > sx {
                        at = i;
                    }
                    width = width.wrapping_add(gc.character.width() as u_int);
                    i = i.wrapping_add(1);
                }
            }
            if width == sx {
                grid_reflow_move(target, gl);
            } else if width > sx {
                grid_reflow_split(target, gd, sx, yy, at);
            } else if (*gl).flags as ::core::ffi::c_int & GRID_LINE_WRAPPED != 0 {
                grid_reflow_join(target, gd, sx, yy, width, 0 as ::core::ffi::c_int);
            } else {
                grid_reflow_move(target, gl);
            }
        }
        yy = yy.wrapping_add(1);
    }
    if (*target).sy < (*gd).sy {
        grid_reflow_add(target, (*gd).sy.wrapping_sub((*target).sy));
    }
    (*gd).hsize = (*target).sy.wrapping_sub((*gd).sy);
    if (*gd).hscrolled > (*gd).hsize {
        (*gd).hscrolled = (*gd).hsize;
    }
    free((*gd).linedata as *mut ::core::ffi::c_void);
    (*gd).linedata = (*target).linedata;
    free(target as *mut ::core::ffi::c_void);
    (*gd).scroll_generation = (*gd).scroll_generation.wrapping_add(1);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_wrap_position(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut wx: *mut u_int,
    mut wy: *mut u_int,
) {
    let mut ax: u_int = 0 as u_int;
    let mut ay: u_int = 0 as u_int;
    let mut yy: u_int = 0;
    yy = 0 as u_int;
    while yy < py {
        if (*(*gd).linedata.offset(yy as isize)).flags as ::core::ffi::c_int & GRID_LINE_WRAPPED
            != 0
        {
            ax = ax.wrapping_add((*(*gd).linedata.offset(yy as isize)).cellused as u_int);
        } else {
            ax = 0 as u_int;
            ay = ay.wrapping_add(1);
        }
        yy = yy.wrapping_add(1);
    }
    if px >= (*(*gd).linedata.offset(yy as isize)).cellused as u_int {
        ax = UINT_MAX as u_int;
    } else {
        ax = ax.wrapping_add(px);
    }
    *wx = ax;
    *wy = ay;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_unwrap_position(
    mut gd: *mut grid,
    mut px: *mut u_int,
    mut py: *mut u_int,
    mut wx: u_int,
    mut wy: u_int,
) {
    let mut yy: u_int = 0;
    let mut ay: u_int = 0 as u_int;
    let mut ey: u_int = (*gd).hsize.wrapping_add((*gd).sy).wrapping_sub(1 as u_int);
    yy = 0 as u_int;
    while yy < (*gd).hsize.wrapping_add((*gd).sy).wrapping_sub(1 as u_int) {
        if ay == wy {
            break;
        }
        if !((*(*gd).linedata.offset(yy as isize)).flags as ::core::ffi::c_int) & GRID_LINE_WRAPPED
            != 0
        {
            ay = ay.wrapping_add(1);
        }
        yy = yy.wrapping_add(1);
    }
    if wx == UINT_MAX {
        while yy < ey
            && (*(*gd).linedata.offset(yy as isize)).flags as ::core::ffi::c_int & GRID_LINE_WRAPPED
                != 0
        {
            yy = yy.wrapping_add(1);
        }
        wx = (*(*gd).linedata.offset(yy as isize)).cellused as u_int;
    } else {
        while (*(*gd).linedata.offset(yy as isize)).flags as ::core::ffi::c_int & GRID_LINE_WRAPPED
            != 0
        {
            if wx < (*(*gd).linedata.offset(yy as isize)).cellused as u_int {
                break;
            }
            wx = wx.wrapping_sub((*(*gd).linedata.offset(yy as isize)).cellused as u_int);
            yy = yy.wrapping_add(1);
        }
    }
    *px = wx;
    *py = yy;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_line_length(mut gd: *mut grid, mut py: u_int) -> u_int {
    let mut gc: Cell = Cell::default();
    let mut px: u_int = 0;
    px = (*grid_get_line(gd, py)).cellsize as u_int;
    if px > (*gd).sx {
        px = (*gd).sx;
    }
    while px > 0 as u_int {
        grid_get_cell(gd, px.wrapping_sub(1 as u_int), py, &raw mut gc);
        if gc.flags.contains(CellFlags::PADDING)
            || gc.character.len() as ::core::ffi::c_int != 1 as ::core::ffi::c_int
            || gc.character.first_byte() as ::core::ffi::c_int != ' ' as ::core::ffi::c_int
        {
            break;
        }
        px = px.wrapping_sub(1);
    }
    return px;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_line_limit(mut gd: *mut grid, mut py: u_int) -> u_int {
    let mut gc: Cell = Cell::default();
    let mut px: u_int = 0;
    px = grid_line_length(gd, py);
    if px == 0 as u_int {
        return 0 as u_int;
    }
    px = px.wrapping_sub(1);
    while px > 0 as u_int {
        grid_get_cell(gd, px, py, &raw mut gc);
        if !gc.flags.contains(CellFlags::PADDING) {
            break;
        }
        px = px.wrapping_sub(1);
    }
    return px;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_in_set(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut set: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut gc: Cell = Cell::default();
    let mut tmp_gc: Cell = Cell::default();
    let mut pxx: u_int = 0;
    let mut has_tab: ::core::ffi::c_int = 0;
    let mut has_space: ::core::ffi::c_int = 0;
    has_tab = !(strchr(set, '\t' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null()
        as ::core::ffi::c_int;
    has_space = !(strchr(set, ' ' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null()
        as ::core::ffi::c_int;
    grid_get_cell(gd, px, py, &raw mut gc);
    if gc.flags.contains(CellFlags::PADDING) {
        if has_tab == 0 && has_space == 0 {
            return 0 as ::core::ffi::c_int;
        }
        pxx = px;
        loop {
            pxx = pxx.wrapping_sub(1);
            grid_get_cell(gd, pxx, py, &raw mut tmp_gc);
            if !(pxx > 0 as u_int && tmp_gc.flags.contains(CellFlags::PADDING)) {
                break;
            }
        }
        if (has_tab != 0 || has_space != 0) && tmp_gc.flags.contains(CellFlags::TAB)
            || has_space != 0 && utf8_has_whitespace(&raw mut tmp_gc.character) != 0
        {
            return (tmp_gc.character.width() as u_int).wrapping_sub(px.wrapping_sub(pxx))
                as ::core::ffi::c_int;
        }
        return 0 as ::core::ffi::c_int;
    }
    if (has_tab != 0 || has_space != 0) && gc.flags.contains(CellFlags::TAB) {
        return gc.character.width() as ::core::ffi::c_int;
    }
    if has_space != 0 && utf8_has_whitespace(&raw mut gc.character) != 0 {
        return if gc.character.width() as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
            1 as ::core::ffi::c_int
        } else {
            gc.character.width() as ::core::ffi::c_int
        };
    }
    return utf8_cstrhas(set, &raw mut gc.character);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_line_flags_string(
    mut flags: ::core::ffi::c_int,
) -> *const ::core::ffi::c_char {
    static mut s: [::core::ffi::c_char; 128] = [0; 128];
    *(&raw mut s as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
    if flags & GRID_LINE_WRAPPED != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"WRAPPED,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags & GRID_LINE_EXTENDED != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"EXTENDED,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags & GRID_LINE_DEAD != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"DEAD,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags & GRID_LINE_START_PROMPT != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"START_PROMPT,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags & GRID_LINE_SECOND_PROMPT != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"SECOND_PROMPT,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags & GRID_LINE_START_COMMAND != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"START_COMMAND,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags & GRID_LINE_START_OUTPUT != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"START_OUTPUT,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags & GRID_LINE_END_OUTPUT != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"END_OUTPUT,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags & GRID_LINE_HYPERLINK != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"HYPERLINK,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if *(&raw mut s as *mut ::core::ffi::c_char) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
    {
        return b"NONE\0".as_ptr() as *const ::core::ffi::c_char;
    }
    s[strlen(&raw mut s as *mut ::core::ffi::c_char).wrapping_sub(1 as size_t)] =
        '\0' as ::core::ffi::c_char;
    return &raw mut s as *mut ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_cell_flags_string(
    mut flags: CellFlags,
) -> *const ::core::ffi::c_char {
    static mut s: [::core::ffi::c_char; 128] = [0; 128];
    *(&raw mut s as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
    if flags.contains(CellFlags::FOREGROUND_256) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"FG256,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags.contains(CellFlags::BACKGROUND_256) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"BG256,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags.contains(CellFlags::PADDING) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"PADDING,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags.contains(CellFlags::EXTENDED) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"EXTENDED,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags.contains(CellFlags::SELECTED) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"SELECTED,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags.contains(CellFlags::CLEARED) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"CLEARED,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags.contains(CellFlags::TAB) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"TAB,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags.contains(CellFlags::NO_PALETTE) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"NOPALETTE,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if *(&raw mut s as *mut ::core::ffi::c_char) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
    {
        return b"NONE\0".as_ptr() as *const ::core::ffi::c_char;
    }
    s[strlen(&raw mut s as *mut ::core::ffi::c_char).wrapping_sub(1 as size_t)] =
        '\0' as ::core::ffi::c_char;
    return &raw mut s as *mut ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_cell_attr_string(
    mut attr: CellAttributes,
) -> *const ::core::ffi::c_char {
    static mut s: [::core::ffi::c_char; 256] = [0; 256];
    *(&raw mut s as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
    if attr.contains(CellAttributes::CHARSET) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"CHARSET,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if attr.contains(CellAttributes::BRIGHT) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"BRIGHT,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if attr.contains(CellAttributes::DIM) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"DIM,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if attr.contains(CellAttributes::UNDERSCORE) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"UNDERSCORE,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if attr.contains(CellAttributes::BLINK) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"BLINK,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if attr.contains(CellAttributes::REVERSE) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"REVERSE,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if attr.contains(CellAttributes::HIDDEN) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"HIDDEN,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if attr.contains(CellAttributes::ITALICS) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"ITALICS,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if attr.contains(CellAttributes::STRIKETHROUGH) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"STRIKETHROUGH,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if attr.contains(CellAttributes::DOUBLE_UNDERSCORE) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"UNDERSCORE_2,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if attr.contains(CellAttributes::CURLY_UNDERSCORE) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"UNDERSCORE_3,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if attr.contains(CellAttributes::DOTTED_UNDERSCORE) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"UNDERSCORE_4,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if attr.contains(CellAttributes::DASHED_UNDERSCORE) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"UNDERSCORE_5,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if attr.contains(CellAttributes::OVERLINE) {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"OVERLINE,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if *(&raw mut s as *mut ::core::ffi::c_char) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
    {
        return b"NONE\0".as_ptr() as *const ::core::ffi::c_char;
    }
    s[strlen(&raw mut s as *mut ::core::ffi::c_char).wrapping_sub(1 as size_t)] =
        '\0' as ::core::ffi::c_char;
    return &raw mut s as *mut ::core::ffi::c_char;
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(CellAttributes::all().iter().count(), tmux.len());
        assert_eq!(
            CellAttributes::ALL_UNDERSCORES.bits(),
            0x4 | 0x200 | 0x400 | 0x800 | 0x1000
        );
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
            let extended = (*(*gd).linedata).extdsize != 0;
            grid_destroy(gd);
            (read, extended)
        }
    }

    fn default_cell() -> Cell {
        unsafe { grid_default_cell }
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
        assert_eq!(
            (read.foreground, read.background),
            (cell.foreground, cell.background)
        );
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

    /// tmux keeps its -1 whole in an extended entry, which holds the integer itself.
    #[test]
    fn unset_is_kept_as_minus_one_in_an_extended_entry() {
        let mut cell = default_cell();
        cell.foreground = Colour::Unset;
        cell.background = Colour::Unset;
        cell.underline_colour = Colour::Unset;
        let (entry, read) = unsafe {
            let gd = grid_create(4, 1, 0);
            grid_set_cell(gd, 0, 0, &cell);
            let entry = *(*(*gd).linedata).extddata;
            let mut read = grid_default_cell;
            grid_get_cell(gd, 0, 0, &mut read);
            grid_destroy(gd);
            (entry, read)
        };
        assert_eq!((entry.fg, entry.bg, entry.us), (-1, -1, -1));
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

        let mut buffer = [0 as ::core::ffi::c_char; 256];
        let mut has_link = 0;
        unsafe {
            grid_string_cells_code(
                &last,
                &cell,
                buffer.as_mut_ptr(),
                buffer.len(),
                0,
                ::core::ptr::null_mut(),
                &mut has_link,
            );
        }
        let code = unsafe { ::core::ffi::CStr::from_ptr(buffer.as_ptr()) };
        assert_eq!(code.to_bytes(), b"\x1b[39m\x1b[49m\x1b[59m");
    }

    #[test]
    fn cleared_cells_keep_their_background() {
        for colour in sample_colours() {
            let read = unsafe {
                let gd = grid_create(4, 1, 0);
                grid_set_cell(gd, 3, 0, &default_cell());
                grid_clear(gd, 1, 0, 1, 1, colour);
                let mut read = grid_default_cell;
                grid_get_cell(gd, 1, 0, &mut read);
                grid_destroy(gd);
                read
            };
            assert_eq!(
                (read.foreground, read.background),
                (Colour::Default, colour),
                "{colour:?}"
            );
        }
    }

    #[test]
    fn extended_cells_keep_attributes_and_flags() {
        // Attributes above 0xff do not fit the packed entry's one byte.
        let mut cell = default_cell();
        cell.attributes =
            CellAttributes::DOUBLE_UNDERSCORE | CellAttributes::OVERLINE | CellAttributes::DIM;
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
        unsafe { grid_set_tab(&mut cell, 4) };

        let (read, extended) = store_and_read(&cell);
        assert!(extended);
        assert_eq!(read.flags, CellFlags::TAB);
        assert_eq!(read.character.width(), 4);
    }

    /// The default cell is C's zero-filled `struct grid_cell`: no character,
    /// colour 0 everywhere, and not the grid's (space, default colour) cell.
    #[test]
    fn the_default_cell_is_the_zeroed_c_cell() {
        let cell = Cell::default();
        assert!(cell.character.is_empty());
        assert_eq!(cell.character.width(), 0);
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
            let line = *(*gd).linedata;
            let mut read = grid_default_cell;
            grid_get_cell(gd, 0, 0, &mut read);
            let stored_link = (*line.extddata).link;
            grid_destroy(gd);
            (read, stored_link, line.flags as ::core::ffi::c_int)
        };
        assert_eq!(read.link, cell.link);
        // The extended entry holds the raw number and the line is marked linked.
        assert_eq!(stored_link, 7);
        assert_ne!(line_flags & GRID_LINE_HYPERLINK, 0);

        // A cell without a link stays packed and reads back without one.
        let (read, extended) = store_and_read(&default_cell());
        assert_eq!((read.link, extended), (None, false));
    }
}
