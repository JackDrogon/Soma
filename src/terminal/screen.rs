use crate::config::options::{OptionStore, options_get_number};
use crate::terminal::colour::Colour;
pub use crate::terminal::grid::{
    Cell, Grid, grid_adjust_lines, grid_check_is_clear, grid_clear_lines, grid_create, grid_destroy,
    grid_duplicate_lines, grid_empty_line, grid_reflow, grid_unwrap_position, grid_wrap_position,
};
use crate::terminal::grid::{CellAttributes, CellFlags, GridFlags, Line, PackedCell};
use crate::terminal::style::style_cursor_colour;
use crate::terminal::utf8::{Utf8Char, utf8_copy, utf8_to_data};
use std::ptr;

use crate::app::tmux::{clean_name, global_options};
use crate::platform::libc_bindings::free;
use crate::terminal::grid_view::{grid_view_clear, grid_view_delete_lines};
pub use crate::terminal::hyperlinks::Hyperlinks;
use crate::terminal::screen_write::{WriteLine, screen_write_make_list};
use core::cmp::Ordering;
use core::ffi::CStr;
use core::fmt;
use std::ffi::CString;
/// A terminal screen (tmux `struct screen`): a grid plus the cursor, modes,
/// titles and tab stops that output written to it sets.
///
/// Owners embed screens by value, some in memory that C-style code allocates
/// and frees, so a screen has no `Drop`. [`screen_init`] writes a whole screen
/// without reading the memory it goes to; [`screen_free`] releases everything
/// and leaves the empty [`Default`] screen, so an owner that later drops its
/// memory as a Rust value frees nothing twice.
pub struct Screen {
    /// Set by OSC 0 and 2, cleaned as `clean_name` does; empty until then.
    pub title: Vec<u8>,
    /// Set by OSC 7, cleaned likewise; `None` until then.
    pub path: Option<CString>,
    /// Titles saved by `CSI 22 t`, newest last (tmux's `titles` list).
    pub title_stack: Vec<Vec<u8>>,
    /// Owned: made by [`screen_init`] and destroyed by [`screen_free`]. A raw
    /// pointer, not a `Box`, because callers hold `*mut Grid` across calls that
    /// reach the grid through the screen again, which a `Box`'s uniqueness
    /// would invalidate.
    pub grid: *mut Grid,
    pub cursor_x: u32,
    pub cursor_y: u32,
    /// Set by DECSCUSR; [`CursorStyle::Default`] uses `default_cursor_style`.
    pub cursor_style: CursorStyle,
    /// From the `cursor-style` option.
    pub default_cursor_style: CursorStyle,
    /// Set by OSC 12; [`Colour::Unset`] uses `default_cursor_colour`.
    pub cursor_colour: Colour,
    /// From the `cursor-colour` option.
    pub default_cursor_colour: Colour,
    pub scroll_upper: u32,
    pub scroll_lower: u32,
    pub mode: ScreenMode,
    /// Only `CURSOR_BLINKING`, from the cursor style option.
    pub default_mode: ScreenMode,
    pub saved_cursor_x: u32,
    pub saved_cursor_y: u32,
    /// The main screen's lines while the alternate screen is on.
    pub saved_grid: Option<Box<Grid>>,
    pub saved_cell: Cell,
    /// Grid flags saved while the alternate screen is on.
    pub saved_grid_flags: GridFlags,
    pub tab_stops: TabStops,
    /// Copy mode's selection, drawn over the grid.
    pub sel: Option<Selection>,
    /// What the writers collected for each visible line, flushed when a
    /// writer finishes; empty until the first writer starts.
    pub write_list: Vec<WriteLine>,
    /// The registry the links of this screen's cells live in, shared with the
    /// copy-mode and popup screens that show those cells. Present from
    /// [`screen_init`] to [`screen_free`].
    pub hyperlinks: Option<Hyperlinks>,
    pub progress_bar: progress_bar,
}
impl Default for Screen {
    /// The released screen [`screen_free`] leaves, which owns nothing.
    fn default() -> Self {
        Self {
            title: Vec::new(),
            path: None,
            title_stack: Vec::new(),
            grid: ptr::null_mut(),
            cursor_x: 0,
            cursor_y: 0,
            cursor_style: CursorStyle::Default,
            default_cursor_style: CursorStyle::Default,
            cursor_colour: Colour::Unset,
            default_cursor_colour: Colour::Unset,
            scroll_upper: 0,
            scroll_lower: 0,
            mode: ScreenMode::empty(),
            default_mode: ScreenMode::empty(),
            saved_cursor_x: 0,
            saved_cursor_y: 0,
            saved_grid: None,
            saved_cell: Cell::ZEROED,
            saved_grid_flags: GridFlags::empty(),
            tab_stops: TabStops::default(),
            sel: None,
            write_list: Vec::new(),
            hyperlinks: None,
            progress_bar: progress_bar {
                state: progress_bar_state::PROGRESS_BAR_HIDDEN,
                progress: 0,
            },
        }
    }
}
impl Screen {
    /// The link registry as a pointer, for the tty style context and the
    /// pointer-taking hyperlink functions; null for a released screen.
    ///
    /// Transitional adapter: retire once those take a reference.
    pub fn hyperlinks_ptr(&mut self) -> *mut Hyperlinks {
        self.hyperlinks
            .as_mut()
            .map_or(ptr::null_mut(), ptr::from_mut)
    }
}
/// The columns a screen's tabs stop at (tmux's `tabs` bit string), one flag
/// per column of the grid.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabStops {
    stops: Vec<bool>,
}
impl TabStops {
    /// A stop every eight columns across `width` columns, as a terminal starts.
    pub fn reset(&mut self, width: u32) {
        self.stops = (0..width)
            .map(|column| column != 0 && column % 8 == 0)
            .collect();
    }
    /// Whether a tab stops at `column`; never past the width.
    #[inline]
    pub fn contains(&self, column: u32) -> bool {
        self.stops
            .get(column as usize)
            .copied()
            .unwrap_or(false)
    }
    /// Adds a stop at `column` (HTS); a column past the width has none to set.
    pub fn set(&mut self, column: u32) {
        if let Some(stop) = self
            .stops
            .get_mut(column as usize)
        {
            *stop = true;
        }
    }
    /// Removes the stop at `column` (TBC 0).
    pub fn clear(&mut self, column: u32) {
        if let Some(stop) = self
            .stops
            .get_mut(column as usize)
        {
            *stop = false;
        }
    }
    /// Removes every stop (TBC 3).
    pub fn clear_all(&mut self) {
        self.stops
            .fill(false);
    }
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct progress_bar {
    pub state: progress_bar_state,
    pub progress: i32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct progress_bar_state(pub u32);
impl progress_bar_state {
    pub const PROGRESS_BAR_HIDDEN: Self = Self(0);
    pub const PROGRESS_BAR_NORMAL: Self = Self(1);
    pub const PROGRESS_BAR_ERROR: Self = Self(2);
    pub const PROGRESS_BAR_INDETERMINATE: Self = Self(3);
    pub const PROGRESS_BAR_PAUSED: Self = Self(4);
}
/// The key table copy mode uses (the `mode-keys` option), which decides whether
/// a selection covers the cell under the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeKeys {
    Emacs,
    Vi,
}
impl From<i32> for ModeKeys {
    /// tmux's `MODEKEY_*` value: 0 is emacs and anything else behaves as vi,
    /// as the C selection checks only compare against `MODEKEY_EMACS`.
    fn from(value: i32) -> Self {
        if value == 0 { Self::Emacs } else { Self::Vi }
    }
}
/// The selected area of a screen (tmux `struct screen_sel`): which cells copy
/// mode draws selected, and the cell they are drawn with.
#[derive(Clone, Copy)]
pub struct Selection {
    /// Kept but not drawn, as when both ends scroll off the same side of the view.
    pub hidden: bool,
    pub rectangle: bool,
    pub mode_keys: ModeKeys,
    /// Where the selection was started (tmux `sx`, `sy`).
    pub start_x: u32,
    pub start_y: u32,
    /// The other end, where the cursor is (tmux `ex`, `ey`).
    pub end_x: u32,
    pub end_y: u32,
    /// First selectable column: the columns left of it hold copy mode's line numbers.
    pub clip_x: u32,
    /// The style selected cells are drawn with.
    pub cell: Cell,
}
impl Selection {
    /// Whether the cell at (`x`, `y`) is drawn selected (tmux `screen_check_selection`).
    pub fn contains(&self, x: u32, y: u32) -> bool {
        if self.hidden || x < self.clip_x {
            return false;
        }
        if self.rectangle {
            self.rectangle_contains(x, y)
        } else {
            self.stream_contains(x, y)
        }
    }

    /// `src` as drawn inside the selection, or `None` while the selection is hidden
    /// (tmux `screen_select_cell`): the selection style, keeping `src`'s character
    /// and flags, and its colours where the style leaves them default.
    pub fn selected_cell(&self, src: &Cell) -> Option<Cell> {
        if self.hidden {
            return None;
        }
        let mut cell = self.cell;
        if cell
            .foreground
            .is_default_or_terminal()
        {
            cell.foreground = src.foreground;
        }
        if cell
            .background
            .is_default_or_terminal()
        {
            cell.background = src.background;
        }
        // SAFETY: both are references to live characters.
        unsafe { utf8_copy(&mut cell.character, &src.character) };
        cell.flags = src.flags;
        if cell
            .attributes
            .contains(CellAttributes::NO_ATTRIBUTES)
        {
            cell.attributes
                .insert(src.attributes & CellAttributes::CHARSET);
        } else {
            cell.attributes
                .insert(src.attributes);
        }
        Some(cell)
    }

    /// Every cell between the two ends' rows and columns, both ends included.
    fn rectangle_contains(&self, x: u32, y: u32) -> bool {
        let rows = self
            .start_y
            .min(self.end_y)
            ..=self
                .start_y
                .max(self.end_y);
        let columns = self
            .start_x
            .min(self.end_x)
            ..=self
                .start_x
                .max(self.end_x);
        rows.contains(&y) && columns.contains(&x)
    }

    /// Every cell in reading order from the top-left end to the bottom-right one,
    /// whichever of them the cursor is at.
    fn stream_contains(&self, x: u32, y: u32) -> bool {
        match self
            .start_y
            .cmp(&self.end_y)
        {
            Ordering::Less => {
                (self.start_y..=self.end_y).contains(&y)
                    && !(y == self.start_y && x < self.start_x)
                    && !(y == self.end_y && x > self.last_column(self.end_x))
            }
            Ordering::Greater => {
                // As in tmux, a start at column 0 selects nothing on its row in
                // either key mode, not only where emacs' `sx - 1` would wrap.
                (self.end_y..=self.start_y).contains(&y)
                    && !(y == self.end_y && x < self.end_x)
                    && !(y == self.start_y && (self.start_x == 0 || x > self.last_column(self.start_x)))
            }
            Ordering::Equal => {
                let (first, last) = if self.end_x < self.start_x {
                    (self.end_x, self.last_column(self.start_x))
                } else {
                    (self.start_x, self.last_column(self.end_x))
                };
                y == self.start_y && (first..=last).contains(&x)
            }
        }
    }

    /// The last column covered on the row that ends at `column`: vi selects the
    /// cell there, emacs stops before it.
    fn last_column(&self, column: u32) -> u32 {
        match self.mode_keys {
            ModeKeys::Emacs => column.saturating_sub(1),
            ModeKeys::Vi => column,
        }
    }
}
/// A cursor shape (tmux `enum screen_cursor_style`); whether it blinks is the
/// separate [`ScreenMode::CURSOR_BLINKING`] bit.
///
/// `repr(u8)` keeps all-zero memory [`Default`](CursorStyle::Default), as in C:
/// the tty and prompt structs that hold one are still allocated zeroed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum CursorStyle {
    /// Whatever the outer terminal (or, on a screen, the option) uses.
    #[default]
    Default,
    Block,
    Underline,
    Bar,
}
/// How many titles `CSI 22 t` keeps; pushing another drops the oldest.
const TITLE_STACK_LIMIT: usize = 10;
pub use crate::platform::libc_bindings::UINT_MAX;
bitflags::bitflags! {
    /// Terminal modes a screen is in (tmux `MODE_*`), set by escape sequences
    /// in pane output; a tty keeps the same bits for what the outer terminal
    /// was last told.
    ///
    /// The bit values are tmux's; they are logged and compared as integers.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct ScreenMode: u32 {
        /// The cursor is shown.
        const CURSOR = 0x1;
        /// Printed characters are inserted rather than overwriting (IRM).
        const INSERT = 0x2;
        /// Cursor keys send application sequences (DECCKM; tmux `KCURSOR`).
        const CURSOR_KEYS = 0x4;
        /// The keypad sends application sequences (DECKPAM; tmux `KKEYPAD`).
        const KEYPAD = 0x8;
        /// Printing past the last column wraps to the next line (DECAWM).
        const WRAP = 0x10;
        const MOUSE_STANDARD = 0x20;
        const MOUSE_BUTTON = 0x40;
        const CURSOR_BLINKING = 0x80;
        const MOUSE_UTF8 = 0x100;
        const MOUSE_SGR = 0x200;
        const BRACKET_PASTE = 0x400;
        /// Focus in and out are reported (tmux `FOCUSON`).
        const FOCUS_EVENTS = 0x800;
        const MOUSE_ALL = 0x1000;
        const ORIGIN = 0x2000;
        /// A line feed also returns the cursor to the first column.
        const CRLF = 0x4000;
        /// Extended keys, mode 1 (tmux `KEYS_EXTENDED`).
        const EXTENDED_KEYS = 0x8000;
        const CURSOR_VERY_VISIBLE = 0x10000;
        /// `CURSOR_BLINKING` was set by the application, not the default.
        const CURSOR_BLINKING_SET = 0x20000;
        /// Extended keys, mode 2 (tmux `KEYS_EXTENDED_2`).
        const EXTENDED_KEYS_2 = 0x40000;
        const THEME_UPDATES = 0x80000;
        /// Synchronized output is in progress.
        const SYNC = 0x100000;
    }
}
impl ScreenMode {
    /// tmux `ALL_MODES`: every bit including unassigned ones, so a tty that
    /// holds it differs from any real mode and resends everything.
    pub const ALL_MODES: Self = Self::from_bits_retain(0xffffff);
    pub const ALL_MOUSE_MODES: Self = Self::MOUSE_STANDARD
        .union(Self::MOUSE_BUTTON)
        .union(Self::MOUSE_ALL);
    /// Mouse modes that report motion.
    pub const MOTION_MOUSE_MODES: Self = Self::MOUSE_BUTTON.union(Self::MOUSE_ALL);
    /// The modes that decide how the cursor looks.
    pub const CURSOR_MODES: Self = Self::CURSOR
        .union(Self::CURSOR_BLINKING)
        .union(Self::CURSOR_VERY_VISIBLE);
    pub const EXTENDED_KEY_MODES: Self = Self::EXTENDED_KEYS.union(Self::EXTENDED_KEYS_2);
}
/// The names tmux logs modes by, in its order (not bit order).
const MODE_NAMES: [(ScreenMode, &str); 21] = [
    (ScreenMode::CURSOR, "CURSOR"),
    (ScreenMode::INSERT, "INSERT"),
    (ScreenMode::CURSOR_KEYS, "KCURSOR"),
    (ScreenMode::KEYPAD, "KKEYPAD"),
    (ScreenMode::WRAP, "WRAP"),
    (ScreenMode::MOUSE_STANDARD, "MOUSE_STANDARD"),
    (ScreenMode::MOUSE_BUTTON, "MOUSE_BUTTON"),
    (ScreenMode::CURSOR_BLINKING, "CURSOR_BLINKING"),
    (ScreenMode::CURSOR_VERY_VISIBLE, "CURSOR_VERY_VISIBLE"),
    (ScreenMode::CURSOR_BLINKING_SET, "CURSOR_BLINKING_SET"),
    (ScreenMode::MOUSE_UTF8, "MOUSE_UTF8"),
    (ScreenMode::MOUSE_SGR, "MOUSE_SGR"),
    (ScreenMode::BRACKET_PASTE, "BRACKETPASTE"),
    (ScreenMode::FOCUS_EVENTS, "FOCUSON"),
    (ScreenMode::MOUSE_ALL, "MOUSE_ALL"),
    (ScreenMode::ORIGIN, "ORIGIN"),
    (ScreenMode::CRLF, "CRLF"),
    (ScreenMode::EXTENDED_KEYS, "KEYS_EXTENDED"),
    (ScreenMode::EXTENDED_KEYS_2, "KEYS_EXTENDED_2"),
    (ScreenMode::THEME_UPDATES, "THEME_UPDATES"),
    (ScreenMode::SYNC, "SYNC"),
];
impl fmt::Display for ScreenMode {
    /// tmux's `screen_mode_to_string` text for the logs: `NONE`, `ALL`, or the
    /// names of the set modes joined by commas (empty when only unassigned
    /// bits are set).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            return f.write_str("NONE");
        }
        if *self == Self::ALL_MODES {
            return f.write_str("ALL");
        }
        let mut separator = "";
        for (mode, name) in MODE_NAMES {
            if self.contains(mode) {
                f.write_str(separator)?;
                f.write_str(name)?;
                separator = ",";
            }
        }
        Ok(())
    }
}
impl From<ScreenMode> for CString {
    /// The [`Display`](fmt::Display) text, for the C-format logs that print it
    /// with `%s`.
    fn from(mode: ScreenMode) -> CString {
        CString::new(mode.to_string()).expect("mode names have no NUL")
    }
}
/// Makes `*s` a new, empty `width` by `height` screen keeping up to
/// `history_limit` history lines.
///
/// # Safety
/// `s` is valid to write. Whatever it held is overwritten, not released: it
/// may be uninitialised or zeroed memory from a C-style owner.
pub unsafe fn screen_init(s: *mut Screen, width: u32, height: u32, history_limit: u32) {
    ptr::write(
        s,
        Screen {
            grid: grid_create(width, height, history_limit),
            mode: ScreenMode::CURSOR,
            ..Screen::default()
        },
    );
    screen_reinit(s, true);
}
/// Resets `*s` to a terminal's starting state, leaving the alternate screen
/// and clearing the visible lines. `check_clear` asks for tmux's debug check
/// that they were already clear, which non-debug builds skip.
///
/// # Safety
/// `s` points to a screen [`screen_init`] made and not yet freed.
pub unsafe fn screen_reinit(s: *mut Screen, check_clear: bool) {
    // SAFETY: the function contract guarantees exclusive access to this live screen.
    let screen = &mut *s;
    screen.cursor_x = 0;
    screen.cursor_y = 0;
    screen.scroll_upper = 0;
    let grid = &mut *screen.grid;
    // Status-off screens have zero rows and keep C's UINT_MAX scroll bound.
    screen.scroll_lower = grid
        .height
        .wrapping_sub(1);
    screen.mode = ScreenMode::CURSOR | ScreenMode::WRAP | screen.mode & ScreenMode::CRLF;
    // `extended-keys always` turns mode 1 on for every new screen.
    if options_get_number(global_options, c"extended-keys".as_ptr()) == 2 {
        screen.mode = screen
            .mode
            .difference(ScreenMode::EXTENDED_KEY_MODES)
            | ScreenMode::EXTENDED_KEYS;
    }
    if screen
        .saved_grid
        .is_some()
    {
        screen_alternate_off(screen, ptr::null_mut(), false);
    }
    screen.saved_cursor_x = UINT_MAX;
    screen.saved_cursor_y = UINT_MAX;
    screen_reset_tabs(screen);
    let grid = &mut *screen.grid;
    if check_clear {
        grid_check_is_clear(grid);
    }
    grid_clear_lines(grid, grid.history_size, grid.height, Colour::Default);
    screen.sel = None;
    screen
        .title_stack
        .clear();
    screen_set_progress_bar(screen, progress_bar_state::PROGRESS_BAR_HIDDEN, 0);
    screen_reset_hyperlinks(screen);
}
/// Empties the link registry of `*s`, making one if it has none.
///
/// # Safety
/// `s` points to a live screen.
pub unsafe fn screen_reset_hyperlinks(s: *mut Screen) {
    match &(*s).hyperlinks {
        Some(links) => links.reset(),
        None => (*s).hyperlinks = Some(Hyperlinks::new()),
    }
}
/// Releases everything `*s` owns and leaves the empty [`Default`] screen.
///
/// # Safety
/// `s` points to a screen [`screen_init`] made and not yet freed.
pub unsafe fn screen_free(s: *mut Screen) {
    grid_destroy((*s).grid);
    // The owned fields go with the value this replaces.
    *s = Screen::default();
}
/// Puts the tab stops of `*s` back to every eighth column of its width.
///
/// # Safety
/// `s` points to a screen [`screen_init`] made and not yet freed.
pub unsafe fn screen_reset_tabs(s: *mut Screen) {
    // SAFETY: the function contract guarantees exclusive access to this live screen.
    let screen = &mut *s;
    let grid = &*screen.grid;
    screen
        .tab_stops
        .reset(grid.width);
}
/// Takes the default cursor colour and style of `*s` from `options`.
///
/// # Safety
/// `s` points to a live screen and `options` to a live option store.
pub unsafe fn screen_set_default_cursor(s: *mut Screen, options: *mut OptionStore) {
    (*s).default_cursor_colour = style_cursor_colour(options, c"cursor-colour".as_ptr());
    // cursor-style is a bounded choice option (0..=6), not a free-form integer.
    let style = options_get_number(options, c"cursor-style".as_ptr()) as u32;
    (*s).default_mode = ScreenMode::empty();
    screen_set_cursor_style(style, &mut (*s).default_cursor_style, &mut (*s).default_mode);
}
/// Applies cursor style `style` (DECSCUSR's 0 to 6) to a cursor shape and its
/// blinking bit in `mode`; any other value changes neither.
pub fn screen_set_cursor_style(style: u32, cursor_style: &mut CursorStyle, mode: &mut ScreenMode) {
    let shape = match style {
        0 => {
            // The default shape leaves blinking as it was.
            *cursor_style = CursorStyle::Default;
            return;
        }
        1 | 2 => CursorStyle::Block,
        3 | 4 => CursorStyle::Underline,
        5 | 6 => CursorStyle::Bar,
        _ => return,
    };
    *cursor_style = shape;
    // Odd styles blink, even ones are steady.
    mode.set(ScreenMode::CURSOR_BLINKING, style % 2 == 1);
}
/// Sets the cursor colour OSC 12 chose; [`Colour::Unset`] goes back to the
/// default.
///
/// # Safety
/// `s` points to a live screen.
pub unsafe fn screen_set_cursor_colour(s: *mut Screen, colour: Colour) {
    (*s).cursor_colour = colour;
}
/// `name` as `clean_name` cleans it, or `None` when it is not valid UTF-8.
///
/// # Safety
/// `name` is NUL-terminated.
unsafe fn cleaned_name(name: *const ::core::ffi::c_char, untrusted: bool) -> Option<CString> {
    let cleaned = clean_name(name, untrusted.into());
    if cleaned.is_null() {
        return None;
    }
    let owned = CStr::from_ptr(cleaned).to_owned();
    free(cleaned.cast());
    Some(owned)
}
/// Sets the title of `*s` to `title` as `clean_name` cleans it, with `#(`
/// defused when `untrusted`; false, keeping the title, when `title` is not
/// valid UTF-8.
///
/// # Safety
/// `s` points to a live screen and `title` is NUL-terminated.
pub unsafe fn screen_set_title(s: *mut Screen, title: *const ::core::ffi::c_char, untrusted: bool) -> bool {
    let Some(title) = cleaned_name(title, untrusted) else {
        return false;
    };
    (*s).title = title.into_bytes();
    true
}
/// Sets the path of `*s` as [`screen_set_title`] sets the title.
///
/// # Safety
/// `s` points to a live screen and `path` is NUL-terminated.
pub unsafe fn screen_set_path(s: *mut Screen, path: *const ::core::ffi::c_char, untrusted: bool) -> bool {
    let Some(path) = cleaned_name(path, untrusted) else {
        return false;
    };
    (*s).path = Some(path);
    true
}
/// Saves the title of `*s` (`CSI 22 t`), dropping the oldest saved one when
/// the stack is full.
///
/// # Safety
/// `s` points to a live screen.
pub unsafe fn screen_push_title(s: *mut Screen) {
    let stack = &mut (*s).title_stack;
    crate::log_debug!("screen_push_title: {}", stack.len());
    while stack.len() >= TITLE_STACK_LIMIT {
        stack.remove(0);
    }
    stack.push(
        (*s).title
            .clone(),
    );
}
/// Restores the newest saved title of `*s` (`CSI 23 t`), if any.
///
/// # Safety
/// `s` points to a live screen.
pub unsafe fn screen_pop_title(s: *mut Screen) {
    crate::log_debug!(
        "screen_pop_title: {}",
        (*s).title_stack
            .len()
    );
    if let Some(title) = (*s)
        .title_stack
        .pop()
    {
        (*s).title = title;
    }
}
/// Sets the progress bar of `*s` (OSC 9;4); a negative `progress`, or any
/// with the indeterminate state, keeps the last one.
///
/// # Safety
/// `s` points to a live screen.
pub unsafe fn screen_set_progress_bar(s: *mut Screen, state: progress_bar_state, progress: i32) {
    (*s).progress_bar
        .state = state;
    if progress >= 0 && state != progress_bar_state::PROGRESS_BAR_INDETERMINATE {
        (*s).progress_bar
            .progress = progress;
    }
}
/// Resizes `*s` to `width` by `height` (at least one of each), rewrapping
/// lines to the new width when `reflow`. Lines lost to a shrink come from
/// below the cursor first when `eat_empty`. A rewrap keeps the cursor on the
/// character it was on with `keep_cursor`, and otherwise moves it to the top
/// left.
///
/// # Safety
/// `s` points to a screen [`screen_init`] made and not yet freed.
pub unsafe fn screen_resize_cursor(
    s: *mut Screen,
    width: u32,
    height: u32,
    reflow: bool,
    eat_empty: bool,
    keep_cursor: bool,
) {
    // SAFETY: the function contract guarantees exclusive access to this live screen.
    let screen = &mut *s;
    let grid = &mut *screen.grid;
    // The cursor as an absolute position, counting history lines.
    // TODO(wrap): screen_write can assign wrapped cursor_y directly; resizing
    // must preserve its modulo-2^32 absolute coordinate until that producer is converted.
    let mut cursor_x = screen.cursor_x;
    let mut cursor_y = grid
        .history_size
        .wrapping_add(screen.cursor_y);
    // What was collected does not survive a resize; a screen that had line
    // lists gets new ones for its new height.
    let had_write_list = !screen
        .write_list
        .is_empty();
    screen
        .write_list
        .clear();
    crate::log_debug!(
        "screen_resize_cursor: new size {}x{}, now {}x{} (cursor {},{} = {},{})",
        width,
        height,
        grid.width,
        grid.height,
        screen.cursor_x,
        screen.cursor_y,
        cursor_x,
        cursor_y,
    );
    let width = width.max(1);
    let height = height.max(1);

    // Only a new width has anything to rewrap.
    let mut reflow = reflow;
    if width != grid.width {
        grid.width = width;
        screen
            .tab_stops
            .reset(width);
    } else {
        reflow = false;
    }
    if height != grid.height {
        let deleted_above_cursor = screen_resize_y(screen, height, eat_empty);
        // TODO(wrap): screen_write's wrapped cursor_y may precede the deleted rows.
        cursor_y = cursor_y.wrapping_sub(deleted_above_cursor);
    }
    if reflow {
        (cursor_x, cursor_y) = screen_reflow(screen, width, cursor_x, cursor_y, keep_cursor);
    }

    // A cursor left in history goes to the top left of the view.
    let grid = &*screen.grid;
    if cursor_y >= grid.history_size {
        screen.cursor_x = cursor_x;
        // TODO(wrap): a wrapped absolute cursor can subtract history modulo 2^32.
        screen.cursor_y = cursor_y.wrapping_sub(grid.history_size);
    } else {
        screen.cursor_x = 0;
        screen.cursor_y = 0;
    }
    crate::log_debug!(
        "screen_resize_cursor: cursor finished at {},{} = {},{}",
        screen.cursor_x,
        screen.cursor_y,
        cursor_x,
        cursor_y,
    );
    if had_write_list {
        screen_write_make_list(screen);
    }
}
/// Resizes `*s` keeping the cursor on its character, as a pane resize does;
/// see [`screen_resize_cursor`].
///
/// # Safety
/// `s` points to a screen [`screen_init`] made and not yet freed.
pub unsafe fn screen_resize(s: *mut Screen, width: u32, height: u32, reflow: bool) {
    screen_resize_cursor(s, width, height, reflow, true, true);
}
/// Changes the height of `*s` to `height`. A shrink first deletes the lines
/// below the cursor (when `eat_empty`), then pushes lines from the top into
/// history, or deletes them if the grid keeps none; a growth pulls lines back
/// from history before adding empty ones at the bottom.
///
/// Returns how many lines above the cursor were deleted, which moves it up.
unsafe fn screen_resize_y(screen: &mut Screen, height: u32, eat_empty: bool) -> u32 {
    let grid = &mut *screen.grid;
    if height == 0 {
        crate::fatalx!("zero size");
    }
    let old_height = grid.height;
    let mut deleted_above_cursor = 0;
    if height < old_height {
        let mut needed = old_height - height;
        if eat_empty {
            // An out-of-range cursor leaves every line eligible to be eaten.
            let below_cursor = (old_height - 1)
                .checked_sub(screen.cursor_y)
                .unwrap_or(needed);
            let deleted = below_cursor.min(needed);
            if deleted > 0 {
                grid_view_delete_lines(grid, old_height - deleted, deleted, Colour::Default);
            }
            needed -= deleted;
        }
        let above_cursor = screen.cursor_y;
        if grid
            .flags
            .contains(GridFlags::HISTORY)
        {
            grid.history_scrolled += needed;
            grid.history_size += needed;
        } else if needed > 0 && above_cursor > 0 {
            deleted_above_cursor = above_cursor.min(needed);
            grid_view_delete_lines(grid, 0, deleted_above_cursor, Colour::Default);
        }
    }
    grid_adjust_lines(grid, grid.history_size + height);
    if height > old_height {
        let mut needed = height - old_height;
        if grid
            .flags
            .contains(GridFlags::HISTORY)
        {
            let restored = grid
                .history_scrolled
                .min(needed);
            grid.history_scrolled -= restored;
            grid.history_size -= restored;
            needed -= restored;
        }
        let end = grid.history_size + height;
        for y in end - needed..end {
            grid_empty_line(grid, y, Colour::Default);
        }
    }
    grid.height = height;
    screen.scroll_upper = 0;
    // `height` is at least 1: the caller clamps, and zero is fatal above.
    screen.scroll_lower = height - 1;
    deleted_above_cursor
}
/// Whether the cell at (`px`, `py`) of `s` is drawn selected.
///
/// # Safety
/// `s` must point to an initialised screen.
pub unsafe fn screen_check_selection(s: *const Screen, px: u32, py: u32) -> bool {
    unsafe {
        (*s).sel
            .as_ref()
    }
    .is_some_and(|selection| selection.contains(px, py))
}
/// Writes `src` as the selection of `s` draws it to `dst`; returns false, leaving
/// `dst` alone, when `s` shows no selection.
///
/// # Safety
/// `s` must point to an initialised screen, `src` must be valid to read and `dst`
/// valid to write.
pub unsafe fn screen_select_cell(s: *const Screen, dst: *mut Cell, src: *const Cell) -> bool {
    let selected = unsafe {
        (*s).sel
            .as_ref()
    }
    .and_then(|selection| {
        // SAFETY: the caller guarantees `src` is readable.
        selection.selected_cell(unsafe { &*src })
    });
    let Some(cell) = selected else {
        return false;
    };
    unsafe { *dst = cell };
    true
}
/// Rewraps the lines of `*s` to `width` columns and returns where the cursor
/// at (`cursor_x`, `cursor_y`), counting history lines, ends up: on the same
/// character with `keep_cursor`, else at the top left of the view.
unsafe fn screen_reflow(
    screen: &mut Screen,
    width: u32,
    cursor_x: u32,
    cursor_y: u32,
    keep_cursor: bool,
) -> (u32, u32) {
    let grid = &mut *screen.grid;
    if !keep_cursor {
        grid_reflow(grid, width);
        return (0, grid.history_size);
    }
    // The cursor's place in the unwrapped text survives the rewrap.
    let (mut wrapped_x, mut wrapped_y) = (0, 0);
    grid_wrap_position(grid, cursor_x, cursor_y, &mut wrapped_x, &mut wrapped_y);
    crate::log_debug!("screen_reflow: cursor {},{} is {},{}", cursor_x, cursor_y, wrapped_x, wrapped_y,);
    grid_reflow(grid, width);
    let (mut new_x, mut new_y) = (cursor_x, cursor_y);
    grid_unwrap_position(grid, &mut new_x, &mut new_y, wrapped_x, wrapped_y);
    crate::log_debug!("screen_reflow: new cursor is {},{}", new_x, new_y);
    (new_x, new_y)
}
/// Switches `*s` to the alternate screen: saves the visible lines, the cell
/// `*gc` and (with `save_cursor`) the cursor, then clears the view and stops
/// history. Returns false if it was already on.
///
/// # Safety
/// `s` points to a live screen and `gc` is valid to read.
pub unsafe fn screen_alternate_on(s: *mut Screen, gc: *mut Cell, save_cursor: bool) -> bool {
    // SAFETY: the function contract guarantees exclusive access to this live screen.
    let screen = &mut *s;
    if screen
        .saved_grid
        .is_some()
    {
        return false;
    }
    let grid = &mut *screen.grid;
    let width = grid.width;
    let height = grid.height;
    let saved_grid = grid_create(width, height, 0);
    grid_duplicate_lines(saved_grid, 0, grid, grid.history_size, height);
    screen.saved_grid = Some(Box::from_raw(saved_grid));
    if save_cursor {
        screen.saved_cursor_x = screen.cursor_x;
        screen.saved_cursor_y = screen.cursor_y;
    }
    screen.saved_cell = *gc;
    grid_view_clear(grid, 0, 0, width, height, Colour::Default);
    screen.saved_grid_flags = grid.flags;
    grid.flags
        .remove(GridFlags::HISTORY);
    true
}
/// An empty grid axis has no last cell; C's unsigned maximum leaves its cursor unchanged.
fn screen_clamp_cursor_to_grid(screen: &mut Screen, width: u32, height: u32) {
    if let Some(last_column) = width.checked_sub(1) {
        screen.cursor_x = screen
            .cursor_x
            .min(last_column);
    }
    if let Some(last_row) = height.checked_sub(1) {
        screen.cursor_y = screen
            .cursor_y
            .min(last_row);
    }
}
/// Switches `*s` back from the alternate screen, restoring the saved lines at
/// the current size and (with `save_cursor`) the cursor and, when `gc` is not
/// null, the saved cell. Returns false, only keeping the cursor inside the
/// view, if it was not on.
///
/// # Safety
/// `s` points to a live screen and `gc` is null or valid to write.
pub unsafe fn screen_alternate_off(s: *mut Screen, gc: *mut Cell, save_cursor: bool) -> bool {
    // SAFETY: the function contract guarantees exclusive access to this live screen.
    let screen = &mut *s;
    let grid = &*screen.grid;
    let width = grid.width;
    let height = grid.height;
    if let Some(saved) = &screen.saved_grid {
        let (saved_sx, saved_sy) = (saved.width, saved.height);
        screen_resize(screen, saved_sx, saved_sy, false);
    }
    if save_cursor && screen.saved_cursor_x != UINT_MAX && screen.saved_cursor_y != UINT_MAX {
        screen.cursor_x = screen.saved_cursor_x;
        screen.cursor_y = screen.saved_cursor_y;
        if !gc.is_null() {
            *gc = screen.saved_cell;
        }
    }
    let Some(saved_grid) = screen
        .saved_grid
        .as_deref_mut()
    else {
        screen_clamp_cursor_to_grid(screen, width, height);
        return false;
    };
    let saved_sy = saved_grid.height;
    let grid = &mut *screen.grid;
    let main_hsize = grid.history_size;
    grid_duplicate_lines(grid, main_hsize, saved_grid, 0, saved_sy);
    if screen
        .saved_grid_flags
        .contains(GridFlags::HISTORY)
    {
        grid.flags
            .insert(GridFlags::HISTORY);
    }
    screen_resize(screen, width, height, true);
    screen.saved_grid = None;
    let grid = &*screen.grid;
    screen_clamp_cursor_to_grid(screen, grid.width, grid.height);
    true
}
/// The size of the buffer tmux's `screen_print` fills, NUL included; the
/// output stops at the first piece that would not fit.
const SCREEN_PRINT_LIMIT: usize = 16384;
/// The lines of `*s`, history first, as debugging text (tmux `screen_print`):
/// `NNNN "text"` and a newline for each, or only for line `only_line`.
///
/// # Safety
/// `s` points to a screen [`screen_init`] made and not yet freed.
pub unsafe fn screen_print(s: *const Screen, only_line: Option<u32>) -> Vec<u8> {
    // SAFETY: the function contract guarantees that the screen and its grid are live for this read.
    let screen = &*s;
    let grid = &*screen.grid;
    let mut printed = Vec::new();
    // Each piece must leave room for the NUL after it, except the line
    // number, which tmux's `snprintf` may end right at the limit.
    let fits = |printed: &Vec<u8>, piece: &[u8]| printed.len() + piece.len() + 1 < SCREEN_PRINT_LIMIT;
    for y in 0..grid.history_size + grid.height {
        if only_line.is_some_and(|line| line != y) {
            continue;
        }
        let number = format!("{y:04} \"");
        if printed.len() + number.len() >= SCREEN_PRINT_LIMIT {
            break;
        }
        printed.extend_from_slice(number.as_bytes());
        let line = grid.line(y);
        for x in 0..line.used_cell_count() {
            let text = printed_cell_text(line, line.packed_cell(x));
            let Some(text) = text.filter(|text| !text.is_empty()) else {
                continue;
            };
            if !fits(&printed, text.as_bytes()) {
                return printed;
            }
            printed.extend_from_slice(text.as_bytes());
        }
        if !fits(&printed, b"\"\n") {
            break;
        }
        printed.extend_from_slice(b"\"\n");
    }
    printed
}
/// What [`screen_print`] shows for `cell` of `line`: nothing for the padding
/// after a wide character, a tab for a tab cell.
fn printed_cell_text(line: &Line, cell: &PackedCell) -> Option<Utf8Char> {
    let flags = cell.flags();
    if flags.contains(CellFlags::PADDING) {
        return None;
    }
    if !cell.is_extended() {
        return Some(Utf8Char::from_byte(*cell.character()));
    }
    if flags.contains(CellFlags::TAB) {
        return Some(Utf8Char::from_byte(b'\t'));
    }
    // tmux has one more case here, printing line-drawing characters, but it
    // tests `GRID_ATTR_CHARSET` against the flags, where that bit is the tab
    // flag handled above, so it never runs.
    let mut character = Utf8Char::EMPTY;
    // SAFETY: `character` is a live local to write.
    unsafe { utf8_to_data(line.extended_character(cell), &mut character) };
    Some(character)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::colour::AnsiColour;
    use std::mem;

    const COLUMNS: u32 = 6;
    const ROWS: u32 = 3;

    /// A screen made by `screen_init` over uninitialised memory, as C-style
    /// owners hand it over, with the server options `screen_reinit` reads.
    mod lifecycle {
        use super::*;
        use crate::app::server::tests::message::MessageLog;
        use crate::config::options::{
            options_create, options_default, options_free, options_search, options_set_number,
            options_set_string_value,
        };
        use crate::terminal::grid_view::{grid_view_get_cell, grid_view_set_cell};
        use core::mem::MaybeUninit;

        const WIDTH: u32 = 20;
        const HEIGHT: u32 = 4;

        struct Fixture {
            screen: Box<MaybeUninit<Screen>>,
            _options: MessageLog,
        }

        impl Fixture {
            fn new() -> Self {
                Self::sized(WIDTH, HEIGHT, 0)
            }

            fn sized(width: u32, height: u32, history_limit: u32) -> Self {
                // SAFETY: the guard serialises the process-global options the
                // screen reads, and the screen is initialised before any use.
                unsafe {
                    let options = MessageLog::new(1000, 0);
                    let entry = options_search(c"extended-keys".as_ptr());
                    assert!(!options_default(global_options, entry).is_null());
                    let mut screen = Box::new(MaybeUninit::<Screen>::uninit());
                    screen_init(screen.as_mut_ptr(), width, height, history_limit);
                    Self {
                        screen,
                        _options: options,
                    }
                }
            }

            fn ptr(&mut self) -> *mut Screen {
                self.screen
                    .as_mut_ptr()
            }

            fn get(&mut self) -> &mut Screen {
                // SAFETY: `new` initialised it and only `drop` releases it.
                unsafe {
                    self.screen
                        .assume_init_mut()
                }
            }

            fn set_title(&mut self, title: &CStr) {
                assert!(unsafe { screen_set_title(self.ptr(), title.as_ptr(), false) });
            }

            fn character_at(&mut self, x: u32, y: u32) -> Vec<u8> {
                let mut cell = Cell::default();
                unsafe {
                    grid_view_get_cell(
                        self.get()
                            .grid,
                        x,
                        y,
                        &mut cell,
                    )
                };
                cell.character
                    .as_bytes()
                    .to_vec()
            }
        }

        impl Drop for Fixture {
            fn drop(&mut self) {
                unsafe { screen_free(self.ptr()) };
            }
        }

        #[test]
        fn init_starts_a_fresh_screen_and_free_leaves_one_owning_nothing() {
            let mut fixture = Fixture::new();
            let s = fixture.get();
            assert!(
                !s.grid
                    .is_null()
            );
            assert!(
                s.title
                    .is_empty()
                    && s.path
                        .is_none()
                    && s.title_stack
                        .is_empty()
            );
            assert_eq!((s.cursor_x, s.cursor_y, s.scroll_upper, s.scroll_lower), (0, 0, 0, HEIGHT - 1));
            assert_eq!(s.mode, ScreenMode::CURSOR | ScreenMode::WRAP);
            assert_eq!(s.cursor_style, CursorStyle::Default);
            assert_eq!(s.cursor_colour, Colour::Unset);
            assert_eq!(s.default_cursor_colour, Colour::Unset);
            assert!(
                s.saved_grid
                    .is_none()
                    && s.hyperlinks
                        .is_some()
            );
            assert!((s.saved_cursor_x, s.saved_cursor_y) == (UINT_MAX, UINT_MAX));

            unsafe { screen_free(fixture.ptr()) };
            let released = fixture.get();
            assert!(
                released
                    .grid
                    .is_null()
            );
            assert!(
                released
                    .hyperlinks
                    .is_none()
                    && released
                        .saved_grid
                        .is_none()
            );
            assert_eq!(released.tab_stops, TabStops::default());
            // The fixture frees again on drop, so give it a live screen.
            unsafe { screen_init(fixture.ptr(), WIDTH, HEIGHT, 0) };
        }

        #[test]
        fn title_stack_restores_titles_newest_first_and_keeps_ten() {
            let mut fixture = Fixture::new();
            for index in 0..12 {
                let title = CString::new(format!("title {index}")).unwrap();
                fixture.set_title(&title);
                unsafe { screen_push_title(fixture.ptr()) };
            }
            assert_eq!(
                fixture
                    .get()
                    .title_stack
                    .len(),
                TITLE_STACK_LIMIT
            );
            fixture.set_title(c"current");

            unsafe { screen_pop_title(fixture.ptr()) };
            assert_eq!(
                fixture
                    .get()
                    .title,
                b"title 11"
            );
            for _ in 0..TITLE_STACK_LIMIT - 1 {
                unsafe { screen_pop_title(fixture.ptr()) };
            }
            // The two oldest were dropped, so the stack ends at the third.
            assert_eq!(
                fixture
                    .get()
                    .title,
                b"title 2"
            );
            unsafe { screen_pop_title(fixture.ptr()) };
            assert_eq!(
                fixture
                    .get()
                    .title,
                b"title 2",
                "an empty stack keeps the title"
            );

            unsafe { screen_push_title(fixture.ptr()) };
            unsafe { screen_reinit(fixture.ptr(), false) };
            assert!(
                fixture
                    .get()
                    .title_stack
                    .is_empty()
            );
        }

        #[test]
        fn titles_and_paths_are_cleaned_and_invalid_ones_ignored() {
            let mut fixture = Fixture::new();
            let s = fixture.ptr();
            unsafe {
                assert!(screen_set_title(s, c"#(date) x".as_ptr(), true));
                assert_eq!((*s).title, b"_(date) x");
                assert!(!screen_set_title(s, c"bad\n".as_ptr(), false));
                assert_eq!((*s).title, b"_(date) x");
                assert!(screen_set_path(s, c"/tmp/x".as_ptr(), false));
                assert_eq!(
                    (*s).path
                        .as_deref(),
                    Some(c"/tmp/x")
                );
            }
        }

        #[test]
        fn alternate_screen_saves_and_restores_lines_cursor_and_cell() {
            let mut fixture = Fixture::new();
            let s = fixture.ptr();
            let main_cell = Cell {
                character: Utf8Char::from_byte(b'm'),
                ..Cell::default()
            };
            unsafe {
                grid_view_set_cell((*s).grid, 1, 2, &main_cell);
                (*s).cursor_x = 5;
                (*s).cursor_y = 2;
                let mut cell = main_cell;
                assert!(screen_alternate_on(s, &mut cell, true));
                assert!(!screen_alternate_on(s, &mut cell, true), "already on");
            }
            assert!(
                fixture
                    .get()
                    .saved_grid
                    .is_some()
            );
            assert_eq!(fixture.character_at(1, 2), b" ", "the alternate screen starts clear");

            let mut restored = Cell::default();
            unsafe {
                (*s).cursor_x = 0;
                (*s).cursor_y = 0;
                assert!(screen_alternate_off(s, &mut restored, true));
            }
            assert!(
                fixture
                    .get()
                    .saved_grid
                    .is_none()
            );
            assert_eq!(
                (
                    fixture
                        .get()
                        .cursor_x,
                    fixture
                        .get()
                        .cursor_y
                ),
                (5, 2)
            );
            assert_eq!(
                restored
                    .character
                    .as_bytes(),
                b"m"
            );
            assert_eq!(fixture.character_at(1, 2), b"m");
            assert!(!unsafe { screen_alternate_off(s, &mut restored, true) });
        }

        #[test]
        fn leaving_alternate_screen_without_a_saved_grid_keeps_cursor_on_empty_axes() {
            for ((width, height), expected) in [((0, 0), (7, 9)), ((4, 0), (3, 9)), ((4, 2), (3, 1))] {
                let mut fixture = Fixture::sized(width, height, 0);
                let screen = fixture.ptr();
                unsafe {
                    (*screen).cursor_x = 7;
                    (*screen).cursor_y = 9;
                    assert!(!screen_alternate_off(screen, ptr::null_mut(), false));
                    assert_eq!(((*screen).cursor_x, (*screen).cursor_y), expected);
                }
            }
        }

        #[test]
        fn tab_stops_follow_the_screen_width() {
            let mut fixture = Fixture::new();
            let stops = |s: &Screen| {
                (0..s
                    .tab_stops
                    .stops
                    .len() as u32)
                    .filter(|&column| {
                        s.tab_stops
                            .contains(column)
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(stops(fixture.get()), [8, 16]);

            unsafe { screen_resize(fixture.ptr(), 30, HEIGHT, false) };
            assert_eq!(stops(fixture.get()), [8, 16, 24]);
            fixture
                .get()
                .tab_stops
                .set(3);
            unsafe { screen_resize(fixture.ptr(), 30, HEIGHT + 1, false) };
            assert_eq!(stops(fixture.get()), [3, 8, 16, 24], "same width keeps stops");
        }

        #[test]
        fn default_cursor_comes_from_the_options() {
            let mut fixture = Fixture::new();
            let s = fixture.ptr();
            unsafe {
                let options = options_create(None);
                for name in [c"cursor-colour", c"cursor-style"] {
                    assert!(!options_default(options, options_search(name.as_ptr())).is_null());
                }
                options_set_string_value(options, c"cursor-colour", false, b"red");
                options_set_number(options, c"cursor-style".as_ptr(), 5);
                screen_set_default_cursor(s, options);
                options_free(options);
            }
            let s = fixture.get();
            assert_eq!(s.default_cursor_colour, Colour::Basic(AnsiColour::Red));
            assert_eq!(s.default_cursor_style, CursorStyle::Bar);
            assert_eq!(s.default_mode, ScreenMode::CURSOR_BLINKING);
        }

        /// Puts `text` at the start of each visible row, one character a row.
        fn mark_rows(fixture: &mut Fixture, text: &[u8]) {
            let s = fixture.ptr();
            for (y, &byte) in text
                .iter()
                .enumerate()
            {
                let cell = Cell {
                    character: Utf8Char::from_byte(byte),
                    ..Cell::default()
                };
                unsafe { grid_view_set_cell((*s).grid, 0, y as u32, &cell) };
            }
        }

        fn first_column(fixture: &mut Fixture) -> Vec<u8> {
            let height = unsafe {
                (*fixture
                    .get()
                    .grid)
                    .height
            };
            (0..height)
                .flat_map(|y| fixture.character_at(0, y))
                .collect()
        }

        #[test]
        fn shrinking_without_history_deletes_lines_above_the_cursor() {
            let mut fixture = Fixture::new();
            mark_rows(&mut fixture, b"abcd");
            (
                fixture
                    .get()
                    .cursor_x,
                fixture
                    .get()
                    .cursor_y,
            ) = (3, 3);
            unsafe { screen_resize(fixture.ptr(), WIDTH, 2, false) };
            assert_eq!(first_column(&mut fixture), b"cd");
            assert_eq!(
                (
                    fixture
                        .get()
                        .cursor_x,
                    fixture
                        .get()
                        .cursor_y
                ),
                (3, 1)
            );
            assert_eq!(
                (
                    fixture
                        .get()
                        .scroll_upper,
                    fixture
                        .get()
                        .scroll_lower
                ),
                (0, 1)
            );
        }

        #[test]
        fn shrinking_eats_the_lines_below_the_cursor_first() {
            let mut fixture = Fixture::new();
            mark_rows(&mut fixture, b"abcd");
            (
                fixture
                    .get()
                    .cursor_x,
                fixture
                    .get()
                    .cursor_y,
            ) = (3, 1);
            unsafe { screen_resize(fixture.ptr(), WIDTH, 2, false) };
            assert_eq!(first_column(&mut fixture), b"ab");
            assert_eq!(
                (
                    fixture
                        .get()
                        .cursor_x,
                    fixture
                        .get()
                        .cursor_y
                ),
                (3, 1)
            );
        }

        #[test]
        fn shrinking_with_wrapped_cursor_eats_from_below() {
            let mut fixture = Fixture::new();
            mark_rows(&mut fixture, b"abcd");
            fixture
                .get()
                .cursor_y = u32::MAX;
            unsafe { screen_resize(fixture.ptr(), WIDTH, 2, false) };
            assert_eq!(first_column(&mut fixture), b"ab");
            assert_eq!(
                fixture
                    .get()
                    .cursor_y,
                u32::MAX
            );
        }

        #[test]
        fn shrinking_without_eating_deletes_from_the_top_up_to_the_cursor() {
            let mut fixture = Fixture::new();
            mark_rows(&mut fixture, b"abcd");
            (
                fixture
                    .get()
                    .cursor_x,
                fixture
                    .get()
                    .cursor_y,
            ) = (3, 1);
            unsafe { screen_resize_cursor(fixture.ptr(), WIDTH, 2, false, false, true) };
            // Only the one line above the cursor can go; the grid keeps the
            // rest below the view.
            assert_eq!(first_column(&mut fixture), b"bc");
            assert_eq!(
                (
                    fixture
                        .get()
                        .cursor_x,
                    fixture
                        .get()
                        .cursor_y
                ),
                (3, 0)
            );
        }

        #[test]
        fn shrinking_with_history_keeps_lines_to_restore_on_growth() {
            let mut fixture = Fixture::sized(WIDTH, HEIGHT, 10);
            mark_rows(&mut fixture, b"abcd");
            (
                fixture
                    .get()
                    .cursor_x,
                fixture
                    .get()
                    .cursor_y,
            ) = (3, 3);
            unsafe { screen_resize(fixture.ptr(), WIDTH, 2, false) };
            assert_eq!(first_column(&mut fixture), b"cd");
            assert_eq!(
                unsafe {
                    (*fixture
                        .get()
                        .grid)
                        .history_size
                },
                2
            );
            assert_eq!(
                (
                    fixture
                        .get()
                        .cursor_x,
                    fixture
                        .get()
                        .cursor_y
                ),
                (3, 1)
            );

            unsafe { screen_resize(fixture.ptr(), WIDTH, 5, false) };
            assert_eq!(first_column(&mut fixture), b"abcd ");
            assert_eq!(
                unsafe {
                    (*fixture
                        .get()
                        .grid)
                        .history_size
                },
                0
            );
            assert_eq!(
                (
                    fixture
                        .get()
                        .cursor_x,
                    fixture
                        .get()
                        .cursor_y
                ),
                (3, 3)
            );
        }

        #[test]
        fn reflow_keeps_the_cursor_on_its_character_unless_asked_not_to() {
            for keep_cursor in [true, false] {
                let mut fixture = Fixture::new();
                let s = fixture.ptr();
                for (x, byte) in (0..).zip(b"abcdefghij") {
                    let cell = Cell {
                        character: Utf8Char::from_byte(*byte),
                        ..Cell::default()
                    };
                    unsafe { grid_view_set_cell((*s).grid, x, 0, &cell) };
                }
                (
                    fixture
                        .get()
                        .cursor_x,
                    fixture
                        .get()
                        .cursor_y,
                ) = (8, 0);
                unsafe { screen_resize_cursor(s, 5, HEIGHT, true, true, keep_cursor) };
                let (x, y) = (
                    fixture
                        .get()
                        .cursor_x,
                    fixture
                        .get()
                        .cursor_y,
                );
                if keep_cursor {
                    assert_eq!(fixture.character_at(x, y), b"i");
                } else {
                    assert_eq!((x, y), (0, 0));
                }
            }
        }

        #[test]
        fn print_shows_each_line_with_its_number_and_text() {
            let mut fixture = Fixture::sized(8, 2, 0);
            let s = fixture.ptr();
            let cells = [
                Cell {
                    character: Utf8Char::from_byte(b'a'),
                    ..Cell::default()
                },
                Cell {
                    character: Utf8Char::from_parts("中".as_bytes(), 2),
                    ..Cell::default()
                },
                Cell {
                    flags: CellFlags::PADDING,
                    ..Cell::default()
                },
                Cell {
                    character: Utf8Char::from_parts(&[b' '; 4], 4),
                    flags: CellFlags::TAB,
                    ..Cell::default()
                },
                Cell {
                    character: Utf8Char::from_parts("é".as_bytes(), 1),
                    ..Cell::default()
                },
            ];
            for (x, cell) in (0..).zip(&cells) {
                unsafe { grid_view_set_cell((*s).grid, x, 1, cell) };
            }
            let all = unsafe { screen_print(s, None) };
            assert_eq!(all, "0000 \"\"\n0001 \"a中\té\"\n".as_bytes());
            assert_eq!(unsafe { screen_print(s, Some(1)) }, "0001 \"a中\té\"\n".as_bytes());
            assert_eq!(unsafe { screen_print(s, Some(2)) }, b"");
        }

        #[test]
        fn print_stops_at_the_first_piece_past_tmuxs_buffer() {
            // 200 rows of 100 columns overflow the 16 KiB buffer on row 151.
            let mut fixture = Fixture::sized(100, 200, 0);
            let s = fixture.ptr();
            let cell = Cell {
                character: Utf8Char::from_byte(b'x'),
                ..Cell::default()
            };
            for y in 0..200 {
                for x in 0..100 {
                    unsafe { grid_view_set_cell((*s).grid, x, y, &cell) };
                }
            }
            let printed = unsafe { screen_print(s, None) };
            // Each full row is `NNNN "` + 100 cells + `"\n`: 108 bytes. Row 151
            // gets its number and the cells that leave two bytes spare.
            assert_eq!(printed.len(), 16382);
            assert!(printed.starts_with(b"0000 \"xxx"));
            assert!(printed[108 * 151..].starts_with(b"0151 \"xx"));
        }
    }

    #[test]
    fn tab_stops_are_set_and_cleared_within_the_width_only() {
        let mut tabs = TabStops::default();
        tabs.reset(12);
        assert!(tabs.contains(8) && !tabs.contains(0) && !tabs.contains(7));
        tabs.set(2);
        tabs.clear(8);
        assert!(tabs.contains(2) && !tabs.contains(8));
        tabs.set(40);
        assert!(!tabs.contains(40), "no stop past the width");
        tabs.clear_all();
        assert!((0..12).all(|column| !tabs.contains(column)));
    }

    #[test]
    fn cursor_style_values_set_the_shape_and_blinking() {
        let expected = [
            (0, CursorStyle::Default, None),
            (1, CursorStyle::Block, Some(true)),
            (2, CursorStyle::Block, Some(false)),
            (3, CursorStyle::Underline, Some(true)),
            (4, CursorStyle::Underline, Some(false)),
            (5, CursorStyle::Bar, Some(true)),
            (6, CursorStyle::Bar, Some(false)),
        ];
        for (value, style, blinking) in expected {
            for start in [ScreenMode::empty(), ScreenMode::CURSOR_BLINKING] {
                let mut shape = CursorStyle::Underline;
                let mut mode = start;
                screen_set_cursor_style(value, &mut shape, &mut mode);
                assert_eq!(shape, style, "style {value}");
                let blinks = match blinking {
                    Some(blinks) => blinks,
                    None => !start.is_empty(),
                };
                assert_eq!(mode.contains(ScreenMode::CURSOR_BLINKING), blinks, "style {value}");
            }
        }
        let mut shape = CursorStyle::Bar;
        let mut mode = ScreenMode::CURSOR_BLINKING;
        screen_set_cursor_style(7, &mut shape, &mut mode);
        assert_eq!((shape, mode), (CursorStyle::Bar, ScreenMode::CURSOR_BLINKING));
    }

    #[test]
    fn screen_mode_bits_are_tmuxs() {
        let bits = [
            (ScreenMode::CURSOR, 0x1),
            (ScreenMode::INSERT, 0x2),
            (ScreenMode::CURSOR_KEYS, 0x4),
            (ScreenMode::KEYPAD, 0x8),
            (ScreenMode::WRAP, 0x10),
            (ScreenMode::MOUSE_STANDARD, 0x20),
            (ScreenMode::MOUSE_BUTTON, 0x40),
            (ScreenMode::CURSOR_BLINKING, 0x80),
            (ScreenMode::MOUSE_UTF8, 0x100),
            (ScreenMode::MOUSE_SGR, 0x200),
            (ScreenMode::BRACKET_PASTE, 0x400),
            (ScreenMode::FOCUS_EVENTS, 0x800),
            (ScreenMode::MOUSE_ALL, 0x1000),
            (ScreenMode::ORIGIN, 0x2000),
            (ScreenMode::CRLF, 0x4000),
            (ScreenMode::EXTENDED_KEYS, 0x8000),
            (ScreenMode::CURSOR_VERY_VISIBLE, 0x10000),
            (ScreenMode::CURSOR_BLINKING_SET, 0x20000),
            (ScreenMode::EXTENDED_KEYS_2, 0x40000),
            (ScreenMode::THEME_UPDATES, 0x80000),
            (ScreenMode::SYNC, 0x100000),
        ];
        for (mode, value) in bits {
            assert_eq!(mode.bits(), value, "{mode:?}");
        }
        assert_eq!(ScreenMode::ALL_MODES.bits(), 0xffffff);
        assert_eq!(ScreenMode::ALL_MOUSE_MODES.bits(), 0x20 | 0x40 | 0x1000);
        assert_eq!(ScreenMode::MOTION_MOUSE_MODES.bits(), 0x40 | 0x1000);
        assert_eq!(ScreenMode::CURSOR_MODES.bits(), 0x1 | 0x80 | 0x10000);
        assert_eq!(ScreenMode::EXTENDED_KEY_MODES.bits(), 0x8000 | 0x40000);
    }

    #[test]
    fn modes_are_logged_by_tmuxs_names_in_its_order() {
        let name = |bits| ScreenMode::from_bits_retain(bits).to_string();
        assert_eq!(name(0), "NONE");
        assert_eq!(name(0xffffff), "ALL");
        assert_eq!(name(0x1), "CURSOR");
        assert_eq!(name(0x1 | 0x10 | 0x4000), "CURSOR,WRAP,CRLF");
        // Not bit order: the cursor modes come before MOUSE_UTF8 (0x100).
        assert_eq!(
            name(0x100 | 0x80 | 0x10000 | 0x20000),
            "CURSOR_BLINKING,CURSOR_VERY_VISIBLE,CURSOR_BLINKING_SET,MOUSE_UTF8"
        );
        assert_eq!(
            name(0x4 | 0x8 | 0x400 | 0x800 | 0x8000 | 0x40000),
            "KCURSOR,KKEYPAD,BRACKETPASTE,FOCUSON,KEYS_EXTENDED,KEYS_EXTENDED_2"
        );
        assert_eq!(
            name(0x1fffff)
                .split(',')
                .count(),
            MODE_NAMES.len()
        );
        assert_eq!(name(0x200000), "", "only unassigned bits have no names");
        assert_eq!(name(0x200001), "CURSOR");
        assert_eq!(CString::from(ScreenMode::SYNC).as_bytes(), b"SYNC");
    }

    #[test]
    fn cursor_colour_is_stored_as_set_and_printed_as_formats_show_it() {
        let mut target = Screen::default();
        unsafe { screen_set_cursor_colour(&mut target, Colour::Rgb(0xff, 0, 0x10)) };
        assert_eq!(CString::from(target.cursor_colour).as_bytes(), b"#ff0010");
        unsafe { screen_set_cursor_colour(&mut target, Colour::Unset) };
        assert_eq!(target.cursor_colour, Colour::Unset);
        assert_eq!(CString::from(target.default_cursor_colour).as_bytes(), b"none");
    }

    #[test]
    fn cursor_style_zeroed_is_default() {
        let zeroed: CursorStyle = unsafe { mem::zeroed() };
        assert_eq!(zeroed, CursorStyle::Default);
    }

    /// A visible stream selection from `start` to `end`, as (column, row).
    fn stream(start: (u32, u32), end: (u32, u32), mode_keys: ModeKeys) -> Selection {
        Selection {
            hidden: false,
            rectangle: false,
            mode_keys,
            start_x: start.0,
            start_y: start.1,
            end_x: end.0,
            end_y: end.1,
            clip_x: 0,
            cell: Cell::default(),
        }
    }

    /// Which cells of a small grid the selection covers, a row per string, `#`
    /// for a selected cell.
    fn drawn(selection: &Selection) -> Vec<String> {
        (0..ROWS)
            .map(|y| {
                (0..COLUMNS)
                    .map(|x| if selection.contains(x, y) { '#' } else { '.' })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn mode_keys_follow_the_c_values() {
        assert_eq!(ModeKeys::from(0), ModeKeys::Emacs);
        assert_eq!(ModeKeys::from(1), ModeKeys::Vi);
    }

    #[test]
    fn stream_selection_ends_on_the_cursor_in_vi_and_before_it_in_emacs() {
        let forward_vi = stream((2, 0), (3, 2), ModeKeys::Vi);
        assert_eq!(drawn(&forward_vi), ["..####", "######", "####.."]);
        let forward_emacs = stream((2, 0), (3, 2), ModeKeys::Emacs);
        assert_eq!(drawn(&forward_emacs), ["..####", "######", "###..."]);

        let backward_vi = stream((3, 2), (2, 0), ModeKeys::Vi);
        assert_eq!(drawn(&backward_vi), ["..####", "######", "####.."]);
        let backward_emacs = stream((3, 2), (2, 0), ModeKeys::Emacs);
        assert_eq!(drawn(&backward_emacs), ["..####", "######", "###..."]);
    }

    #[test]
    fn backward_selection_started_at_column_zero_skips_its_start_row() {
        for mode_keys in [ModeKeys::Vi, ModeKeys::Emacs] {
            let selection = stream((0, 2), (2, 0), mode_keys);
            assert_eq!(drawn(&selection), ["..####", "######", "......"]);
        }
    }

    #[test]
    fn single_row_selection_reads_the_same_in_either_direction() {
        for (start, end) in [((1, 1), (4, 1)), ((4, 1), (1, 1))] {
            let vi = stream(start, end, ModeKeys::Vi);
            assert_eq!(drawn(&vi), ["......", ".####.", "......"]);
            let emacs = stream(start, end, ModeKeys::Emacs);
            assert_eq!(drawn(&emacs), ["......", ".###..", "......"]);
        }
    }

    #[test]
    fn rectangle_selection_covers_both_ends_in_any_order_and_key_mode() {
        for mode_keys in [ModeKeys::Vi, ModeKeys::Emacs] {
            for (start, end) in [((1, 0), (4, 2)), ((4, 2), (1, 0)), ((1, 2), (4, 0))] {
                let selection = Selection {
                    rectangle: true,
                    ..stream(start, end, mode_keys)
                };
                assert_eq!(drawn(&selection), [".####.", ".####.", ".####."]);
            }
        }
    }

    #[test]
    fn columns_left_of_the_clip_are_never_selected() {
        let stream_selection = Selection {
            clip_x: 2,
            ..stream((0, 0), (5, 2), ModeKeys::Vi)
        };
        assert_eq!(drawn(&stream_selection), ["..####", "..####", "..####"]);
        let rectangle_selection = Selection {
            rectangle: true,
            ..stream_selection
        };
        assert_eq!(drawn(&rectangle_selection), ["..####", "..####", "..####"]);
    }

    #[test]
    fn hidden_selection_selects_and_styles_nothing() {
        let selection = Selection {
            hidden: true,
            ..stream((0, 0), (5, 2), ModeKeys::Vi)
        };
        assert_eq!(drawn(&selection), ["......", "......", "......"]);
        assert!(
            selection
                .selected_cell(&Cell::default())
                .is_none()
        );
    }

    #[test]
    fn selected_cell_keeps_the_source_text_and_fills_default_colours() {
        let source = Cell {
            character: Utf8Char::from_byte(b'x'),
            attributes: CellAttributes::BRIGHT | CellAttributes::CHARSET,
            flags: CellFlags::SELECTED,
            foreground: Colour::Basic(AnsiColour::Red),
            background: Colour::Basic(AnsiColour::Blue),
            ..Cell::default()
        };
        let style = Cell {
            foreground: Colour::Default,
            background: Colour::Basic(AnsiColour::Yellow),
            attributes: CellAttributes::UNDERSCORE,
            ..Cell::default()
        };
        let selection = Selection {
            cell: style,
            ..stream((0, 0), (0, 0), ModeKeys::Vi)
        };

        let drawn = selection
            .selected_cell(&source)
            .expect("visible selection");
        assert_eq!(
            drawn
                .character
                .as_bytes(),
            b"x"
        );
        assert_eq!(drawn.flags, CellFlags::SELECTED);
        assert_eq!(drawn.foreground, Colour::Basic(AnsiColour::Red));
        assert_eq!(drawn.background, Colour::Basic(AnsiColour::Yellow));
        assert_eq!(
            drawn.attributes,
            CellAttributes::UNDERSCORE | CellAttributes::BRIGHT | CellAttributes::CHARSET
        );

        // A `noattr` selection style keeps only the source's character set.
        let plain = Selection {
            cell: Cell {
                attributes: CellAttributes::NO_ATTRIBUTES,
                ..style
            },
            ..selection
        };
        let drawn = plain
            .selected_cell(&source)
            .expect("visible selection");
        assert_eq!(drawn.attributes, CellAttributes::NO_ATTRIBUTES | CellAttributes::CHARSET);
    }

    #[test]
    fn screen_draws_its_selection_only_while_shown() {
        let mut target = Screen::default();
        let source = Cell {
            character: Utf8Char::from_byte(b'x'),
            ..Cell::default()
        };
        let untouched = Cell {
            character: Utf8Char::from_byte(b'-'),
            ..Cell::default()
        };
        let mut drawn = untouched;

        target.sel = None;
        assert!(!unsafe { screen_check_selection(&target, 0, 0) });
        assert!(!unsafe { screen_select_cell(&target, &mut drawn, &source) });
        assert_eq!(
            drawn
                .character
                .as_bytes(),
            b"-"
        );

        target.sel = Some(stream((0, 0), (5, 2), ModeKeys::Vi));
        assert!(unsafe { screen_check_selection(&target, 0, 0) });
        assert!(unsafe { screen_select_cell(&target, &mut drawn, &source) });
        assert_eq!(
            drawn
                .character
                .as_bytes(),
            b"x"
        );

        if let Some(selection) = &mut target.sel {
            selection.hidden = true;
        }
        drawn = untouched;
        assert!(!unsafe { screen_check_selection(&target, 0, 0) });
        assert!(!unsafe { screen_select_cell(&target, &mut drawn, &source) });
        assert_eq!(
            drawn
                .character
                .as_bytes(),
            b"-"
        );
    }
}
