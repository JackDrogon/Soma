use crate::app::core::CoreState;
use crate::config::options::OptionView;
use crate::terminal::colour::Colour;
pub use crate::terminal::grid::{Cell, Grid};
use crate::terminal::grid::{CellAttributes, GridFlags};
use crate::terminal::style::style_cursor_colour_bytes;

use crate::app::tmux::clean_name;
pub use crate::terminal::hyperlinks::Hyperlinks;
use crate::terminal::screen_write::WriteLine;
use bstr::BString;
use core::{cmp::Ordering, fmt};
use std::{ffi::CString, rc::Rc};

/// Cursor defaults captured before borrowing a pane or mode screen.
pub(crate) struct DefaultCursor {
    colour: Colour,
    // cursor-style is a bounded choice option (0..=6), not a free-form integer.
    style: u32,
}

impl DefaultCursor {
    pub(crate) fn read(options: OptionView<'_>) -> Self {
        Self {
            colour: style_cursor_colour_bytes(options, b"cursor-colour"),
            style: options.number(b"cursor-style") as u32,
        }
    }
}

/// A terminal screen (tmux `struct screen`): a grid plus the cursor, modes,
/// titles and tab stops that output written to it sets.
///
/// Owners embed screens by value. [`Screen::free`] releases its resources and
/// leaves the empty [`Default`] screen.
pub struct Screen {
    /// Set by OSC 0 and 2, cleaned as `clean_name` does; empty until then.
    title: Vec<u8>,
    /// Set by OSC 7, cleaned likewise; `None` until then.
    path: Option<BString>,
    /// Titles saved by `CSI 22 t`, newest last (tmux's `titles` list).
    title_stack: Vec<Vec<u8>>,
    /// Boxed so grid references remain stable when the screen moves.
    grid_owner: Option<Box<Grid>>,
    cursor_x: u32,
    cursor_y: u32,
    /// Set by DECSCUSR; [`CursorStyle::Default`] uses `default_cursor_style`.
    cursor_style: CursorStyle,
    /// From the `cursor-style` option.
    default_cursor_style: CursorStyle,
    /// Set by OSC 12; [`Colour::Unset`] uses `default_cursor_colour`.
    cursor_colour: Colour,
    /// From the `cursor-colour` option.
    default_cursor_colour: Colour,
    scroll_upper: u32,
    scroll_lower: u32,
    mode: ScreenMode,
    /// Only `CURSOR_BLINKING`, from the cursor style option.
    default_mode: ScreenMode,
    saved_cursor_x: u32,
    saved_cursor_y: u32,
    /// The main screen's lines while the alternate screen is on.
    saved_grid: Option<Box<Grid>>,
    saved_cell: Cell,
    /// Grid flags saved while the alternate screen is on.
    saved_grid_flags: GridFlags,
    tab_stops: TabStops,
    /// Copy mode's selection, drawn over the grid.
    sel: Option<Selection>,
    /// What the writers collected for each visible line, flushed when a
    /// writer finishes; empty until the first writer starts.
    write_list: Vec<WriteLine>,
    /// The registry the links of this screen's cells live in, shared with the
    /// copy-mode and popup screens that show those cells. Present from
    /// [`Screen::init`] to [`Screen::free`].
    hyperlinks: Option<Hyperlinks>,
    progress_bar: ProgressBar,
}
impl Default for Screen {
    /// The released screen [`Screen::free`] leaves, which owns nothing.
    fn default() -> Self {
        Self {
            title: Vec::new(),
            path: None,
            title_stack: Vec::new(),
            grid_owner: None,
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
            progress_bar: ProgressBar {
                state: ProgressBarState::PROGRESS_BAR_HIDDEN,
                progress: 0,
            },
        }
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
pub struct ProgressBar {
    pub state: ProgressBarState,
    pub progress: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgressBarState(u32);
impl ProgressBarState {
    pub const PROGRESS_BAR_HIDDEN: Self = Self(0);
    pub const PROGRESS_BAR_NORMAL: Self = Self(1);
    pub const PROGRESS_BAR_ERROR: Self = Self(2);
    pub const PROGRESS_BAR_INDETERMINATE: Self = Self(3);
    pub const PROGRESS_BAR_PAUSED: Self = Self(4);

    /// The OSC 9;4 state parameter passed to the terminal's progress capability.
    pub fn osc_parameter(self) -> i32 {
        self.0 as i32
    }
}

impl TryFrom<u32> for ProgressBarState {
    type Error = u32;

    /// Accepts only defined OSC 9;4 states, returning an unknown number unchanged.
    fn try_from(value: u32) -> Result<Self, Self::Error> {
        if value > Self::PROGRESS_BAR_PAUSED.0 {
            return Err(value);
        }
        Ok(Self(value))
    }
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
        Self::from(i64::from(value))
    }
}
impl From<i64> for ModeKeys {
    /// Reads the stored `mode-keys` choice without narrowing through a C integer.
    fn from(value: i64) -> Self {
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
        cell.character
            .copy_from(&src.character);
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
impl Screen {
    pub(crate) fn cursor(&self) -> crate::geometry::Point {
        crate::geometry::Point {
            x: self.cursor_x,
            y: self.cursor_y,
        }
    }

    pub(crate) fn cursor_x(&self) -> u32 {
        self.cursor_x
    }

    pub(crate) fn cursor_y(&self) -> u32 {
        self.cursor_y
    }

    pub(crate) fn set_cursor(&mut self, cursor: crate::geometry::Point) {
        self.cursor_x = cursor.x;
        self.cursor_y = cursor.y;
    }

    pub(crate) fn set_cursor_x(&mut self, x: u32) {
        self.cursor_x = x;
    }

    pub(crate) fn set_cursor_y(&mut self, y: u32) {
        self.cursor_y = y;
    }

    /// Where `CSI s`/DECSC saved the cursor.
    pub(crate) fn saved_cursor(&self) -> crate::geometry::Point {
        crate::geometry::Point {
            x: self.saved_cursor_x,
            y: self.saved_cursor_y,
        }
    }

    pub(crate) fn mode(&self) -> ScreenMode {
        self.mode
    }

    pub(crate) fn insert_mode(&mut self, mode: ScreenMode) {
        self.mode
            .insert(mode);
    }

    pub(crate) fn remove_mode(&mut self, mode: ScreenMode) {
        self.mode
            .remove(mode);
    }

    /// Replaces every mode bit (a preview copying its source, a writer's reset).
    pub(crate) fn set_mode(&mut self, mode: ScreenMode) {
        self.mode = mode;
    }

    /// The `cursor-style` option's blinking bit, the only default mode.
    pub(crate) fn default_mode(&self) -> ScreenMode {
        self.default_mode
    }

    /// The scroll region as `(upper, lower)` rows.
    pub(crate) fn scroll_region(&self) -> (u32, u32) {
        (self.scroll_upper, self.scroll_lower)
    }

    /// The inclusive scroll-region height, or zero for a screen without rows.
    pub(crate) fn scroll_region_rows(&self) -> u32 {
        if self
            .grid()
            .height()
            == 0
        {
            0
        } else {
            self.scroll_lower - self.scroll_upper + 1
        }
    }

    pub(crate) fn set_scroll_region(&mut self, upper: u32, lower: u32) {
        self.scroll_upper = upper;
        self.scroll_lower = lower;
    }

    pub(crate) fn selection(&self) -> Option<&Selection> {
        self.sel
            .as_ref()
    }

    pub(crate) fn selection_mut(&mut self) -> Option<&mut Selection> {
        self.sel
            .as_mut()
    }

    pub(crate) fn set_selection(&mut self, selection: Option<Selection>) {
        self.sel = selection;
    }

    pub(crate) fn hyperlinks(&self) -> Option<&Hyperlinks> {
        self.hyperlinks
            .as_ref()
    }

    /// Shares another screen's link registry, so copied cells keep resolving their links.
    pub(crate) fn set_hyperlinks(&mut self, hyperlinks: Option<Hyperlinks>) {
        self.hyperlinks = hyperlinks;
    }

    pub(crate) fn cursor_style(&self) -> CursorStyle {
        self.cursor_style
    }

    pub(crate) fn set_cursor_style(&mut self, style: CursorStyle) {
        self.cursor_style = style;
    }

    pub(crate) fn default_cursor_style(&self) -> CursorStyle {
        self.default_cursor_style
    }

    pub(crate) fn cursor_colour(&self) -> Colour {
        self.cursor_colour
    }

    pub(crate) fn default_cursor_colour(&self) -> Colour {
        self.default_cursor_colour
    }

    /// Installs the cursor defaults the `cursor-style`/`cursor-colour` options resolve to.
    pub(crate) fn set_cursor_defaults(&mut self, style: CursorStyle, mode: ScreenMode, colour: Colour) {
        self.default_cursor_style = style;
        self.default_mode = mode;
        self.default_cursor_colour = colour;
    }

    pub(crate) fn title(&self) -> &[u8] {
        &self.title
    }

    pub(crate) fn path(&self) -> Option<&bstr::BStr> {
        self.path
            .as_ref()
            .map(|path| bstr::BStr::new(path.as_slice()))
    }

    pub(crate) fn progress_bar(&self) -> ProgressBar {
        self.progress_bar
    }

    /// The main screen's grid while the alternate screen is on.
    pub(crate) fn saved_grid(&self) -> Option<&Grid> {
        self.saved_grid
            .as_deref()
    }

    pub(crate) fn tab_stops(&self) -> &TabStops {
        &self.tab_stops
    }

    pub(crate) fn tab_stops_mut(&mut self) -> &mut TabStops {
        &mut self.tab_stops
    }

    pub(crate) fn write_list(&self) -> &[WriteLine] {
        &self.write_list
    }

    pub(crate) fn write_list_mut(&mut self) -> &mut [WriteLine] {
        &mut self.write_list
    }

    /// The initialized screen's grid.
    pub fn grid(&self) -> &Grid {
        self.grid_owner
            .as_deref()
            .expect("screen grid is initialized")
    }

    /// The initialized screen's grid.
    pub fn grid_mut(&mut self) -> &mut Grid {
        self.grid_owner
            .as_deref_mut()
            .expect("screen grid is initialized")
    }

    /// The grid and one writer line, whose storage is disjoint.
    pub(crate) fn grid_and_write_line_mut(&mut self, y: u32) -> (&mut Grid, &mut WriteLine) {
        let grid = self
            .grid_owner
            .as_deref_mut()
            .expect("screen grid is initialized");
        (grid, &mut self.write_list[y as usize])
    }

    /// What writers collected for visible line `y`.
    pub(crate) fn write_line_mut(&mut self, y: u32) -> &mut WriteLine {
        &mut self.write_list[y as usize]
    }

    /// Replaces collected output with one empty writer line per visible row.
    pub(crate) fn reset_write_lines(&mut self) {
        let lines = self
            .grid()
            .height() as usize;
        self.write_list = std::iter::repeat_with(WriteLine::default)
            .take(lines)
            .collect();
    }

    /// Makes this a new, empty `width` by `height` screen keeping up to
    /// `history_limit` history lines.
    pub fn init(&mut self, core: &CoreState, width: u32, height: u32, history_limit: u32) {
        let utf8 = Rc::clone(core.utf8());
        let grid_owner = Box::new(Grid::new(utf8, width, height, history_limit));
        *self = Screen {
            grid_owner: Some(grid_owner),
            mode: ScreenMode::CURSOR,
            ..Screen::default()
        };
        self.reinit(core, true);
    }

    /// Resets this to a terminal's starting state, leaving the alternate screen
    /// and clearing the visible lines. `check_clear` asks for tmux's debug check
    /// that they were already clear, which non-debug builds skip.
    pub fn reinit(&mut self, core: &CoreState, check_clear: bool) {
        self.cursor_x = 0;
        self.cursor_y = 0;
        self.scroll_upper = 0;
        // Status-off screens have zero rows and keep C's UINT_MAX scroll bound.
        self.scroll_lower = self
            .grid()
            .height()
            .wrapping_sub(1);
        self.mode = ScreenMode::CURSOR | ScreenMode::WRAP | self.mode & ScreenMode::CRLF;
        // `extended-keys always` turns mode 1 on for every new screen.
        let extended_keys = core
            .options(crate::config::options::OptionOwner::Global)
            .number(b"extended-keys");
        if extended_keys == 2 {
            self.mode = self
                .mode
                .difference(ScreenMode::EXTENDED_KEY_MODES)
                | ScreenMode::EXTENDED_KEYS;
        }
        if self
            .saved_grid
            .is_some()
        {
            self.alternate_off(None, false);
        }
        self.saved_cursor_x = u32::MAX;
        self.saved_cursor_y = u32::MAX;
        self.reset_tabs();
        {
            let grid = self.grid_mut();
            if check_clear {
                grid.check_is_clear();
            }
            grid.clear_lines(grid.history_size(), grid.height(), Colour::Default);
        }
        self.sel = None;
        self.title_stack
            .clear();
        self.set_progress_bar(ProgressBarState::PROGRESS_BAR_HIDDEN, 0);
        self.reset_hyperlinks(core);
    }

    /// Empties the link registry, making one if this screen has none.
    pub fn reset_hyperlinks(&mut self, core: &CoreState) {
        match &self.hyperlinks {
            Some(links) => links.reset(),
            None => self.hyperlinks = Some(Hyperlinks::for_core(core)),
        }
    }

    /// Releases everything this screen owns and leaves the empty [`Default`] screen.
    pub fn free(&mut self) {
        *self = Screen::default();
    }

    /// Puts the tab stops back to every eighth column of this screen's width.
    pub fn reset_tabs(&mut self) {
        let width = self
            .grid()
            .width();
        self.tab_stops
            .reset(width);
    }

    /// Applies captured defaults without reading options while this screen is borrowed.
    pub(crate) fn apply_default_cursor(&mut self, cursor: DefaultCursor) {
        self.default_cursor_colour = cursor.colour;
        self.default_mode = ScreenMode::empty();
        screen_set_cursor_style(cursor.style, &mut self.default_cursor_style, &mut self.default_mode);
    }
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
impl Screen {
    /// Sets the cursor colour OSC 12 chose; [`Colour::Unset`] goes back to the default.
    pub fn set_cursor_colour(&mut self, colour: Colour) {
        self.cursor_colour = colour;
    }

    /// Sets the title as `clean_name` cleans it, with `#(` defused when
    /// `untrusted`; false, keeping the title, when `title` is not valid UTF-8.
    pub fn set_title(&mut self, title: &[u8], untrusted: bool) -> bool {
        let Some(title) = clean_name(
            self.grid()
                .utf8(),
            title,
            untrusted,
        ) else {
            return false;
        };
        self.title = title.into();
        true
    }

    /// Sets the path as [`Screen::set_title`] sets the title.
    pub fn set_path(&mut self, path: &[u8], untrusted: bool) -> bool {
        let Some(path) = clean_name(
            self.grid()
                .utf8(),
            path,
            untrusted,
        ) else {
            return false;
        };
        self.path = Some(path);
        true
    }

    /// Saves the title (`CSI 22 t`), dropping the oldest saved one when the stack is full.
    pub fn push_title(&mut self) {
        crate::log_debug!(
            "screen_push_title: {}",
            self.title_stack
                .len()
        );
        while self
            .title_stack
            .len()
            >= TITLE_STACK_LIMIT
        {
            self.title_stack
                .remove(0);
        }
        self.title_stack
            .push(
                self.title
                    .clone(),
            );
    }

    /// Restores the newest saved title (`CSI 23 t`), if any.
    pub fn pop_title(&mut self) {
        crate::log_debug!(
            "screen_pop_title: {}",
            self.title_stack
                .len()
        );
        if let Some(title) = self
            .title_stack
            .pop()
        {
            self.title = title;
        }
    }

    /// Sets the progress bar (OSC 9;4); a negative `progress`, or any with the
    /// indeterminate state, keeps the last one.
    pub fn set_progress_bar(&mut self, state: ProgressBarState, progress: i32) {
        self.progress_bar
            .state = state;
        if progress >= 0 && state != ProgressBarState::PROGRESS_BAR_INDETERMINATE {
            self.progress_bar
                .progress = progress;
        }
    }
    /// Resizes this screen to `width` by `height` (at least one of each), rewrapping
    /// lines to the new width when `reflow`. Lines lost to a shrink come from
    /// below the cursor first when `eat_empty`. A rewrap keeps the cursor on the
    /// character it was on with `keep_cursor`, and otherwise moves it to the top
    /// left.
    pub fn resize_cursor(&mut self, width: u32, height: u32, reflow: bool, eat_empty: bool, keep_cursor: bool) {
        // The cursor as an absolute position, counting history lines.
        // A cursor moved above the top row can be UINT_MAX; C adds history modulo u32.
        let mut cursor_x = self.cursor_x;
        let mut cursor_y = self
            .grid()
            .history_size()
            .wrapping_add(self.cursor_y);
        // What was collected does not survive a resize; a screen that had line
        // lists gets new ones for its new height.
        let had_write_list = !self
            .write_list
            .is_empty();
        self.write_list
            .clear();
        let (old_width, old_height) = {
            let grid = self.grid();
            (grid.width(), grid.height())
        };
        crate::log_debug!(
            "screen_resize_cursor: new size {}x{}, now {}x{} (cursor {},{} = {},{})",
            width,
            height,
            old_width,
            old_height,
            self.cursor_x,
            self.cursor_y,
            cursor_x,
            cursor_y,
        );
        let width = width.max(1);
        let height = height.max(1);

        // Only a new width has anything to rewrap.
        let mut reflow = reflow;
        if width != old_width {
            self.grid_mut()
                .set_width(width);
            self.tab_stops
                .reset(width);
        } else {
            reflow = false;
        }
        if height != old_height {
            let deleted_above_cursor = self.resize_y(height, eat_empty);
            // A wrapped cursor row can precede the rows removed during shrinking.
            cursor_y = cursor_y.wrapping_sub(deleted_above_cursor);
        }
        if reflow {
            (cursor_x, cursor_y) = self.reflow(width, cursor_x, cursor_y, keep_cursor);
        }

        // A cursor left in history goes to the top left of the view.
        let history_size = self
            .grid()
            .history_size();
        if cursor_y >= history_size {
            self.cursor_x = cursor_x;
            self.cursor_y = cursor_y - history_size;
        } else {
            self.cursor_x = 0;
            self.cursor_y = 0;
        }
        crate::log_debug!(
            "screen_resize_cursor: cursor finished at {},{} = {},{}",
            self.cursor_x,
            self.cursor_y,
            cursor_x,
            cursor_y,
        );
        if had_write_list {
            self.reset_write_lines();
        }
    }

    /// Resizes this screen keeping the cursor on its character, as a pane resize does;
    /// see [`Screen::resize_cursor`].
    pub fn resize(&mut self, width: u32, height: u32, reflow: bool) {
        self.resize_cursor(width, height, reflow, true, true);
    }

    /// Changes the height to `height`. A shrink first deletes the lines
    /// below the cursor (when `eat_empty`), then pushes lines from the top into
    /// history, or deletes them if the grid keeps none; a growth pulls lines back
    /// from history before adding empty ones at the bottom.
    ///
    /// Returns how many lines above the cursor were deleted, which moves it up.
    fn resize_y(&mut self, height: u32, eat_empty: bool) -> u32 {
        if height == 0 {
            crate::fatalx!("zero size");
        }
        let old_height = self
            .grid()
            .height();
        let mut deleted_above_cursor = 0;
        if height < old_height {
            let mut needed = old_height - height;
            if eat_empty {
                // An out-of-range cursor leaves every line eligible to be eaten.
                let below_cursor = (old_height - 1)
                    .checked_sub(self.cursor_y)
                    .unwrap_or(needed);
                let deleted = below_cursor.min(needed);
                if deleted > 0 {
                    self.grid_mut()
                        .view_delete_lines(old_height - deleted, deleted, Colour::Default);
                }
                needed -= deleted;
            }
            let above_cursor = self.cursor_y;
            if self
                .grid()
                .grid_flags()
                .contains(GridFlags::HISTORY)
            {
                let grid = self.grid_mut();
                grid.set_history_scrolled(grid.history_scrolled() + needed);
                grid.set_history_size(grid.history_size() + needed);
            } else if needed > 0 && above_cursor > 0 {
                deleted_above_cursor = above_cursor.min(needed);
                self.grid_mut()
                    .view_delete_lines(0, deleted_above_cursor, Colour::Default);
            }
        }
        let line_count = self
            .grid()
            .history_size()
            + height;
        self.grid_mut()
            .set_line_count(line_count);
        if height > old_height {
            let mut needed = height - old_height;
            if self
                .grid()
                .grid_flags()
                .contains(GridFlags::HISTORY)
            {
                let grid = self.grid_mut();
                let restored = grid
                    .history_scrolled()
                    .min(needed);
                grid.set_history_scrolled(grid.history_scrolled() - restored);
                grid.set_history_size(grid.history_size() - restored);
                needed -= restored;
            }
            let end = self
                .grid()
                .history_size()
                + height;
            for y in end - needed..end {
                self.grid_mut()
                    .empty_line(y, Colour::Default);
            }
        }
        self.grid_mut()
            .set_height(height);
        self.scroll_upper = 0;
        // `height` is at least 1: the caller clamps, and zero is fatal above.
        self.scroll_lower = height - 1;
        deleted_above_cursor
    }

    /// Whether the cell at (`x`, `y`) is drawn selected.
    pub fn check_selection(&self, x: u32, y: u32) -> bool {
        self.sel
            .as_ref()
            .is_some_and(|selection| selection.contains(x, y))
    }

    /// Writes `source` as the selection draws it to `destination`; returns false,
    /// leaving `destination` alone, when this screen shows no selection.
    pub fn select_cell(&self, destination: &mut Cell, source: &Cell) -> bool {
        let selected = self
            .sel
            .as_ref()
            .and_then(|selection| selection.selected_cell(source));
        let Some(cell) = selected else {
            return false;
        };
        *destination = cell;
        true
    }

    /// Rewraps the lines to `width` columns and returns where the cursor
    /// at (`cursor_x`, `cursor_y`), counting history lines, ends up: on the same
    /// character with `keep_cursor`, else at the top left of the view.
    fn reflow(&mut self, width: u32, cursor_x: u32, cursor_y: u32, keep_cursor: bool) -> (u32, u32) {
        let grid = self.grid_mut();
        if !keep_cursor {
            grid.reflow(width);
            return (0, grid.history_size());
        }
        // The cursor's place in the unwrapped text survives the rewrap.
        let (wrapped_x, wrapped_y) = grid.wrap_position(cursor_x, cursor_y);
        crate::log_debug!(
            "screen_reflow: cursor {},{} is {},{}",
            cursor_x,
            cursor_y,
            wrapped_x.unwrap_or(u32::MAX),
            wrapped_y,
        );
        grid.reflow(width);
        let (new_x, new_y) = grid.unwrap_position(wrapped_x, wrapped_y);
        crate::log_debug!("screen_reflow: new cursor is {},{}", new_x, new_y);
        (new_x, new_y)
    }

    /// Switches to the alternate screen: saves the visible lines, `cell`
    /// and (with `save_cursor`) the cursor, then clears the view and stops
    /// history. Returns false if it was already on.
    pub fn alternate_on(&mut self, cell: &Cell, save_cursor: bool) -> bool {
        if self
            .saved_grid
            .is_some()
        {
            return false;
        }
        let grid = self.grid();
        let (width, height) = (grid.width(), grid.height());
        let mut saved_grid = Box::new(Grid::new(Rc::clone(grid.utf8()), width, height, 0));
        saved_grid.duplicate_lines(0, grid, grid.history_size(), height);
        self.saved_grid = Some(saved_grid);
        if save_cursor {
            self.saved_cursor_x = self.cursor_x;
            self.saved_cursor_y = self.cursor_y;
        }
        self.saved_cell = *cell;
        self.saved_grid_flags = {
            let grid = self.grid_mut();
            grid.view_clear(0, 0, width, height, Colour::Default);
            let flags = grid.grid_flags();
            grid.remove_grid_flags(GridFlags::HISTORY);
            flags
        };
        true
    }

    /// An empty grid axis has no last cell; C's unsigned maximum leaves its cursor unchanged.
    fn clamp_cursor_to_grid(&mut self, width: u32, height: u32) {
        if let Some(last_column) = width.checked_sub(1) {
            self.cursor_x = self
                .cursor_x
                .min(last_column);
        }
        if let Some(last_row) = height.checked_sub(1) {
            self.cursor_y = self
                .cursor_y
                .min(last_row);
        }
    }

    /// Switches back from the alternate screen, restoring the saved lines
    /// at the current size and (with `save_cursor`) the cursor and, when `cell` is
    /// present, the saved cell. Returns false, only keeping the cursor inside the
    /// view, if it was not on.
    pub fn alternate_off(&mut self, cell: Option<&mut Cell>, save_cursor: bool) -> bool {
        let (width, height) = {
            let grid = self.grid();
            (grid.width(), grid.height())
        };
        if let Some(saved) = &self.saved_grid {
            let (saved_sx, saved_sy) = (saved.width(), saved.height());
            self.resize(saved_sx, saved_sy, false);
        }
        if save_cursor && self.saved_cursor_x != u32::MAX && self.saved_cursor_y != u32::MAX {
            self.cursor_x = self.saved_cursor_x;
            self.cursor_y = self.saved_cursor_y;
            if let Some(cell) = cell {
                *cell = self.saved_cell;
            }
        }
        let Some(saved_grid) = self
            .saved_grid
            .take()
        else {
            self.clamp_cursor_to_grid(width, height);
            return false;
        };
        let saved_sy = saved_grid.height();
        {
            let restore_history = self
                .saved_grid_flags
                .contains(GridFlags::HISTORY);
            let grid = self.grid_mut();
            let main_history_size = grid.history_size();
            grid.duplicate_lines(main_history_size, &saved_grid, 0, saved_sy);
            if restore_history {
                grid.insert_grid_flags(GridFlags::HISTORY);
            }
        }
        self.resize(width, height, true);
        let (width, height) = {
            let grid = self.grid();
            (grid.width(), grid.height())
        };
        self.clamp_cursor_to_grid(width, height);
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Point;
    use crate::terminal::colour::AnsiColour;
    use crate::terminal::grid::CellFlags;
    use crate::terminal::utf8::Utf8Char;
    use std::ptr;

    const COLUMNS: u32 = 6;
    const ROWS: u32 = 3;

    mod progress_states {
        use super::*;

        /// Given OSC progress states, when encoded, then the terminal parameter keeps the fixed state numbers.
        #[test]
        fn state_numbers_match_osc_9_4() {
            for (number, state) in [
                ProgressBarState::PROGRESS_BAR_HIDDEN,
                ProgressBarState::PROGRESS_BAR_NORMAL,
                ProgressBarState::PROGRESS_BAR_ERROR,
                ProgressBarState::PROGRESS_BAR_INDETERMINATE,
                ProgressBarState::PROGRESS_BAR_PAUSED,
            ]
            .into_iter()
            .enumerate()
            {
                assert_eq!(state.osc_parameter(), number as i32);
                assert_eq!(ProgressBarState::try_from(number as u32), Ok(state));
            }
            for unknown in [5, 9, 255, u32::MAX] {
                assert_eq!(ProgressBarState::try_from(unknown), Err(unknown));
            }
        }
    }

    /// A screen with the server options [`Screen::reinit`] reads.
    mod lifecycle {
        use super::*;
        use crate::app::server::tests::message::MessageLog;
        use crate::config::options::OptionDef;
        use std::ffi::CStr;

        const WIDTH: u32 = 20;
        const HEIGHT: u32 = 4;

        struct Fixture {
            screen: Box<Screen>,
            _options: MessageLog,
        }

        impl Fixture {
            fn new() -> Self {
                Self::sized(WIDTH, HEIGHT, 0)
            }

            fn sized(width: u32, height: u32, history_limit: u32) -> Self {
                let options = MessageLog::new(1000);
                let definition = OptionDef::find(b"extended-keys").expect("extended-keys is in the schema");
                let global_options = options
                    .core()
                    .global_options();
                global_options
                    .borrow_mut()
                    .set_default(options.core(), definition);
                let mut screen = Box::new(Screen::default());
                screen.init(options.core(), width, height, history_limit);
                Self {
                    screen,
                    _options: options,
                }
            }

            fn get(&mut self) -> &mut Screen {
                self.screen
                    .as_mut()
            }

            fn set_title(&mut self, title: &CStr) {
                assert!(
                    self.get()
                        .set_title(title.to_bytes(), false)
                );
            }

            fn character_at(&mut self, x: u32, y: u32) -> Vec<u8> {
                let cell = self
                    .get()
                    .grid()
                    .view_cell(x, y);
                cell.character
                    .as_bytes()
                    .to_vec()
            }
        }

        impl Drop for Fixture {
            fn drop(&mut self) {
                self.screen
                    .as_mut()
                    .free();
            }
        }

        mod history_resize {
            use super::*;

            /// Given a cursor on the bottom row, when shrinking then growing, then history and cursor restore.
            #[test]
            fn growth_restores_the_row_saved_by_shrinking() {
                // Given
                let mut fixture = Fixture::sized(4, 3, 10);
                let screen = fixture.get();
                for (row, byte) in b"abc"
                    .iter()
                    .enumerate()
                {
                    screen
                        .grid_mut()
                        .view_set_cells(0, row as u32, &crate::terminal::grid::GRID_DEFAULT_CELL, &[*byte]);
                }
                screen.set_cursor(Point {
                    x: 1,
                    y: 2,
                });

                // When / Then
                screen.resize(4, 2, false);
                assert_eq!(
                    screen
                        .grid()
                        .history_size(),
                    1,
                    "top row did not enter history"
                );
                assert_eq!(
                    screen
                        .grid()
                        .history_scrolled(),
                    1,
                    "resize lost its scroll count"
                );
                assert_eq!(
                    screen.cursor(),
                    Point {
                        x: 1,
                        y: 1
                    },
                    "cursor did not follow the visible row"
                );
                screen.resize(4, 3, false);
                assert_eq!(
                    screen
                        .grid()
                        .history_size(),
                    0,
                    "history row was not restored"
                );
                assert_eq!(
                    screen
                        .grid()
                        .history_scrolled(),
                    0,
                    "restored row stayed counted"
                );
                assert_eq!(
                    screen.cursor(),
                    Point {
                        x: 1,
                        y: 2
                    },
                    "cursor did not return to its row"
                );
                assert_eq!(
                    screen
                        .grid()
                        .view_string_cells(0, 0, 1),
                    b"a",
                    "restored row changed"
                );
            }
        }

        /// Given long characters, when the alternate screen and reflow run, then bytes and widths survive.
        #[test]
        fn long_characters_survive_alternate_screen_and_reflow() {
            // Given
            let mut fixture = Fixture::sized(8, 2, 10);
            let screen = fixture.get();
            let characters = [(0, "😀", 2), (2, "e\u{301}\u{302}", 1)];
            for (column, text, width) in characters {
                let cell = Cell {
                    character: Utf8Char::from_parts(text.as_bytes(), width),
                    ..crate::terminal::grid::GRID_DEFAULT_CELL
                };
                screen
                    .grid_mut()
                    .set_cell(column, 0, &cell);
            }
            let assert_characters = |screen: &Screen| {
                for (column, text, width) in characters {
                    let cell = screen
                        .grid()
                        .cell(column, 0);
                    assert_eq!(
                        cell.character
                            .as_bytes(),
                        text.as_bytes(),
                        "column {column}"
                    );
                    assert_eq!(
                        cell.character
                            .width(),
                        width,
                        "column {column}"
                    );
                }
            };

            // When / Then
            assert_characters(screen);
            assert!(screen.alternate_on(&crate::terminal::grid::GRID_DEFAULT_CELL, true));
            assert!(screen.alternate_off(None, true));
            assert_characters(screen);
            screen.reflow(4, 0, 0, false);
            assert_characters(screen);
        }

        mod reinitialization {
            use super::*;

            /// Given a screen with links and CRLF, when reset under always-extended keys,
            /// then links are forgotten while CRLF and the configured key mode survive.
            #[test]
            fn reset_keeps_crlf_and_configured_keys_but_forgets_links() {
                // Given
                let mut fixture = Fixture::new();
                fixture
                    ._options
                    .core()
                    .global_options()
                    .borrow_mut()
                    .set_number(b"extended-keys", 2);
                let screen = fixture
                    .screen
                    .as_mut();
                screen
                    .mode
                    .insert(ScreenMode::CRLF | ScreenMode::INSERT);
                let links = screen
                    .hyperlinks
                    .as_ref()
                    .unwrap();
                let link = links
                    .put(b"https://example.invalid/", Some(b"reset"))
                    .unwrap();
                let shared = links.clone();

                // When
                screen.reinit(
                    fixture
                        ._options
                        .core(),
                    false,
                );

                // Then
                assert_eq!(
                    screen.mode,
                    ScreenMode::CURSOR | ScreenMode::WRAP | ScreenMode::CRLF | ScreenMode::EXTENDED_KEYS
                );
                assert!(
                    shared
                        .get(link)
                        .is_none(),
                    "reset retained an old hyperlink"
                );
                assert_eq!((screen.cursor_x, screen.cursor_y), (0, 0));
            }
        }

        #[test]
        fn init_starts_a_fresh_screen_and_free_leaves_one_owning_nothing() {
            let mut fixture = Fixture::new();
            let s = fixture.get();
            assert!(
                s.grid_owner
                    .is_some()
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
            assert!((s.saved_cursor_x, s.saved_cursor_y) == (u32::MAX, u32::MAX));

            fixture
                .get()
                .free();
            let released = fixture.get();
            assert!(
                released
                    .grid_owner
                    .is_none()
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
            fixture
                .screen
                .init(
                    fixture
                        ._options
                        .core(),
                    WIDTH,
                    HEIGHT,
                    0,
                );
        }

        #[test]
        fn title_stack_restores_titles_newest_first_and_keeps_ten() {
            let mut fixture = Fixture::new();
            for index in 0..12 {
                let title = CString::new(format!("title {index}")).unwrap();
                fixture.set_title(&title);
                fixture
                    .get()
                    .push_title();
            }
            assert_eq!(
                fixture
                    .get()
                    .title_stack
                    .len(),
                TITLE_STACK_LIMIT
            );
            fixture.set_title(c"current");

            fixture
                .get()
                .pop_title();
            assert_eq!(
                fixture
                    .get()
                    .title,
                b"title 11"
            );
            for _ in 0..TITLE_STACK_LIMIT - 1 {
                fixture
                    .get()
                    .pop_title();
            }
            // The two oldest were dropped, so the stack ends at the third.
            assert_eq!(
                fixture
                    .get()
                    .title,
                b"title 2"
            );
            fixture
                .get()
                .pop_title();
            assert_eq!(
                fixture
                    .get()
                    .title,
                b"title 2",
                "an empty stack keeps the title"
            );

            fixture
                .get()
                .push_title();
            fixture
                .screen
                .reinit(
                    fixture
                        ._options
                        .core(),
                    false,
                );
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
            let screen = fixture.get();
            assert!(screen.set_title(b"#(date) x", true));
            assert_eq!(screen.title, b"_(date) x");
            assert!(!screen.set_title(b"bad\n", false));
            assert_eq!(screen.title, b"_(date) x");
            assert!(screen.set_path(b"/tmp/x", false));
            assert_eq!(
                screen
                    .path
                    .as_ref()
                    .unwrap()
                    .as_slice(),
                b"/tmp/x"
            );
        }

        #[test]
        fn alternate_screen_saves_and_restores_lines_cursor_and_cell() {
            let mut fixture = Fixture::new();
            let main_grid = ptr::from_ref(
                fixture
                    .get()
                    .grid(),
            );
            let main_cell = Cell {
                character: Utf8Char::from_byte(b'm'),
                ..Cell::default()
            };
            {
                let screen = fixture.get();
                screen
                    .grid_mut()
                    .view_set_cell(1, 2, &main_cell);
                screen.cursor_x = 5;
                screen.cursor_y = 2;
                assert!(screen.alternate_on(&main_cell, true));
                assert!(!screen.alternate_on(&main_cell, true), "already on");
            }
            assert!(
                fixture
                    .get()
                    .saved_grid
                    .is_some()
            );
            assert_eq!(
                ptr::from_ref(
                    fixture
                        .get()
                        .grid()
                ),
                main_grid
            );
            assert_eq!(fixture.character_at(1, 2), b" ", "the alternate screen starts clear");

            let mut restored = Cell::default();
            {
                let screen = fixture.get();
                screen.cursor_x = 0;
                screen.cursor_y = 0;
                assert!(screen.alternate_off(Some(&mut restored), true));
            }
            assert!(
                fixture
                    .get()
                    .saved_grid
                    .is_none()
            );
            assert_eq!(
                ptr::from_ref(
                    fixture
                        .get()
                        .grid()
                ),
                main_grid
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
            assert!(
                !fixture
                    .get()
                    .alternate_off(Some(&mut restored), true)
            );
        }

        #[test]
        fn leaving_alternate_screen_without_a_saved_grid_keeps_cursor_on_empty_axes() {
            for ((width, height), expected) in [((0, 0), (7, 9)), ((4, 0), (3, 9)), ((4, 2), (3, 1))] {
                let mut fixture = Fixture::sized(width, height, 0);
                let screen = fixture.get();
                screen.cursor_x = 7;
                screen.cursor_y = 9;
                assert!(!screen.alternate_off(None, false));
                assert_eq!((screen.cursor_x, screen.cursor_y), expected);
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

            fixture
                .get()
                .resize(30, HEIGHT, false);
            assert_eq!(stops(fixture.get()), [8, 16, 24]);
            fixture
                .get()
                .tab_stops
                .set(3);
            fixture
                .get()
                .resize(30, HEIGHT + 1, false);
            assert_eq!(stops(fixture.get()), [3, 8, 16, 24], "same width keeps stops");
        }

        #[test]
        fn default_cursor_comes_from_the_options() {
            let mut fixture = Fixture::new();
            {
                let core = fixture
                    ._options
                    .core();
                {
                    let mut options = core
                        .global_window_options()
                        .borrow_mut();
                    for name in [c"cursor-colour", c"cursor-style"] {
                        let definition =
                            OptionDef::find(name.to_bytes()).expect("cursor option is in the schema");
                        options.set_default(core, definition);
                    }
                    options.set_string(b"cursor-colour", b"red", false);
                    options.set_number(b"cursor-style", 5);
                }
                fixture
                    .screen
                    .apply_default_cursor(DefaultCursor::read(
                        core.options(crate::config::options::OptionOwner::GlobalWindow),
                    ));
            }
            let s = fixture.get();
            assert_eq!(s.default_cursor_colour, Colour::Basic(AnsiColour::Red));
            assert_eq!(s.default_cursor_style, CursorStyle::Bar);
            assert_eq!(s.default_mode, ScreenMode::CURSOR_BLINKING);
        }

        /// Puts `text` at the start of each visible row, one character a row.
        fn mark_rows(fixture: &mut Fixture, text: &[u8]) {
            let screen = fixture.get();
            for (y, &byte) in text
                .iter()
                .enumerate()
            {
                let cell = Cell {
                    character: Utf8Char::from_byte(byte),
                    ..Cell::default()
                };
                screen
                    .grid_mut()
                    .view_set_cell(0, y as u32, &cell);
            }
        }

        fn first_column(fixture: &mut Fixture) -> Vec<u8> {
            let height = fixture
                .get()
                .grid()
                .height();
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
            fixture
                .get()
                .resize(WIDTH, 2, false);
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
            fixture
                .get()
                .resize(WIDTH, 2, false);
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
            fixture
                .get()
                .resize(WIDTH, 2, false);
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
            fixture
                .get()
                .resize_cursor(WIDTH, 2, false, false, true);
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
            fixture
                .get()
                .resize(WIDTH, 2, false);
            assert_eq!(first_column(&mut fixture), b"cd");
            assert_eq!(
                fixture
                    .get()
                    .grid()
                    .history_size(),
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

            fixture
                .get()
                .resize(WIDTH, 5, false);
            assert_eq!(first_column(&mut fixture), b"abcd ");
            assert_eq!(
                fixture
                    .get()
                    .grid()
                    .history_size(),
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
                let screen = fixture.get();
                for (x, byte) in (0..).zip(b"abcdefghij") {
                    let cell = Cell {
                        character: Utf8Char::from_byte(*byte),
                        ..Cell::default()
                    };
                    screen
                        .grid_mut()
                        .view_set_cell(x, 0, &cell);
                }
                (
                    fixture
                        .get()
                        .cursor_x,
                    fixture
                        .get()
                        .cursor_y,
                ) = (8, 0);
                fixture
                    .get()
                    .resize_cursor(5, HEIGHT, true, true, keep_cursor);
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
        target.set_cursor_colour(Colour::Rgb(0xff, 0, 0x10));
        assert_eq!(CString::from(target.cursor_colour).as_bytes(), b"#ff0010");
        target.set_cursor_colour(Colour::Unset);
        assert_eq!(target.cursor_colour, Colour::Unset);
        assert_eq!(CString::from(target.default_cursor_colour).as_bytes(), b"none");
    }

    #[test]
    fn cursor_style_default_is_the_c_zero() {
        assert_eq!(CursorStyle::default(), CursorStyle::Default);
        assert_eq!(CursorStyle::default() as u8, 0);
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
        assert!(!target.check_selection(0, 0));
        assert!(!target.select_cell(&mut drawn, &source));
        assert_eq!(
            drawn
                .character
                .as_bytes(),
            b"-"
        );

        target.sel = Some(stream((0, 0), (5, 2), ModeKeys::Vi));
        assert!(target.check_selection(0, 0));
        assert!(target.select_cell(&mut drawn, &source));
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
        assert!(!target.check_selection(0, 0));
        assert!(!target.select_cell(&mut drawn, &source));
        assert_eq!(
            drawn
                .character
                .as_bytes(),
            b"-"
        );
    }
}
