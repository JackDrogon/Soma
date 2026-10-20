//! Screen ownership, cursor and terminal modes, and lifecycle operations from tmux `screen.c`.
//! Selection, tab stops and progress values are owned components of the screen.

use super::{CursorStyle, DefaultCursor, ProgressBar, ProgressBarState, Selection, screen_set_cursor_style};

use crate::emulator::grid::Grid;
use crate::emulator::grid::GridFlags;
use crate::emulator::hyperlinks::{HyperlinkStore, Hyperlinks};
use crate::emulator::screen_resources::ScreenResources;
use crate::emulator::screen_write::collection::CollectItem;
use crate::kernel::cell::Cell;
use crate::kernel::colour::Colour;
use crate::kernel::geometry::Point;
use crate::platform::text_diagnostics::clean_name;
use bstr::BString;
use core::fmt;
use std::cell::RefCell;
use std::ffi::CString;
use std::ops::Range;
use std::rc::Rc;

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

/// The columns a screen's tabs stop at (tmux's `tabs` bit string), one flag
/// per column of the grid. The screen resets this owned storage when its width changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabStops {
    stops: Vec<bool>,
}
impl TabStops {
    /// Replaces all stops with one every eight columns across `width`, excluding column zero.
    /// Port of the tab storage reset in `screen_reset_tabs()`.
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
    /// Removes the stop at `column` (TBC 0); an out-of-width column changes nothing.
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

/// One line's reusable text storage and non-overlapping runs in column order.
/// Mirrors `struct screen_write_cline`; each ASCII byte is indexed by its screen column.
/// Clearing or emitting items keeps the byte allocation for later writes and scroll rotation.
#[derive(Debug, Default)]
pub struct WriteLine {
    data: Vec<u8>,
    items: Vec<CollectItem>,
}

impl WriteLine {
    /// Discards pending runs after emission or invalidation, retaining reusable ASCII byte storage.
    pub(in crate::emulator) fn clear(&mut self) {
        self.items
            .clear();
    }

    /// Pending non-overlapping runs in increasing screen-column order.
    pub(in crate::emulator) fn items(&self) -> &[CollectItem] {
        &self.items
    }

    /// Retires a run after emission without moving or clearing its backing text bytes.
    ///
    /// # Panics
    /// Panics if `index` is not a live run index.
    pub(in crate::emulator) fn remove(&mut self, index: usize) {
        self.items
            .remove(index);
    }

    /// Borrows ASCII bytes indexed by screen column; the slice must not survive a writer release.
    ///
    /// # Panics
    /// Panics if the range is reversed or exceeds this row's allocated byte storage.
    pub(in crate::emulator) fn text(&self, columns: Range<usize>) -> &[u8] {
        &self.data[columns]
    }

    /// Stores one collected ASCII byte at an in-bounds column, allocating the row only on first use.
    /// The writer provides the screen width and preserves the allocation until the write list is reset.
    /// Implements the byte-storage step of `screen_write_collect_add()`.
    pub(in crate::emulator) fn push_byte(&mut self, column: u32, columns: u32, byte: u8) {
        if self
            .data
            .is_empty()
        {
            self.data = vec![0; columns as usize];
        }
        self.data[column as usize] = byte;
    }

    /// Appends an already ordered, non-overlapping run; overlap trimming belongs to `insert()`.
    pub(in crate::emulator) fn push(&mut self, item: CollectItem) {
        self.items
            .push(item);
    }

    /// Inserts a nonempty run in column order, trimming overlaps and inheriting a displaced wrap.
    /// Returns the stored item with its final wrap attribution; byte storage is not moved or cleared.
    /// Port of `screen_write_collect_insert()`.
    pub(in crate::emulator) fn insert(&mut self, mut item: CollectItem) -> CollectItem {
        match self.trim(item.x, item.used, &mut item.wrapped) {
            Some(index) => self
                .items
                .insert(index, item),
            None => self
                .items
                .push(item),
        }
        item
    }

    /// Makes room for a nonempty span `start..start + used`, retaining column order and existing byte storage.
    /// Port of `screen_write_collect_trim()`: removes covered runs, cuts partial overlaps and splits
    /// a surrounding run. Returns the insertion index, or `None` to append; a displaced wrapped
    /// run starting at column zero transfers its wrap to the new item, never to a split suffix.
    fn trim(&mut self, start: u32, used: u32, wrapped: &mut bool) -> Option<usize> {
        // Step 1: form inclusive bounds so overlap decisions agree with the collected-run protocol.
        let items = &mut self.items;
        let end = start + used - 1;
        let mut index = 0;
        // Step 2: visit runs in order, trimming only intersections and retaining their log/retirement order.
        while index < items.len() {
            let item_start = items[index].x;
            let item_end = item_start + items[index].used - 1;
            let log_overlap = |how: &str| {
                crate::log_debug!(
                    "screen_write_collect_trim: {:p} {}-{} {} {}-{}",
                    &items[index],
                    item_start,
                    item_end,
                    how,
                    start,
                    end
                );
            };

            if item_end < start {
                log_overlap("before");
                index += 1;
            } else if item_start > end {
                log_overlap("after");
                return Some(index);
            } else if item_start >= start && item_end <= end {
                log_overlap("inside");
                let removed = items.remove(index);
                if item_start == 0 && removed.wrapped {
                    *wrapped = true;
                }
            } else if item_start < start && item_end >= start && item_end <= end {
                log_overlap("start");
                items[index].used = start - item_start;
                let item = &items[index];
                // The "now" log prints one past the end, as tmux does.
                crate::log_debug!(
                    "screen_write_collect_trim: {:p} now {}-{}",
                    item,
                    item.x,
                    item.x + item.used + 1
                );
                index += 1;
            } else if item_end > end && item_start >= start && item_start <= end {
                log_overlap("end");
                items[index].x = end + 1;
                items[index].used = item_end - end;
                let item = &items[index];
                crate::log_debug!(
                    "screen_write_collect_trim: {:p} now {}-{}",
                    item,
                    item.x,
                    item.x + item.used + 1
                );
                return Some(index);
            } else {
                // Step 3: a surrounding run becomes a prefix and suffix; only the prefix owns its wrap.
                log_overlap("under");
                // The part after the new item keeps the run's look but not its
                // wrap, which belongs to the run's first column.
                let tail = CollectItem {
                    x: end + 1,
                    used: item_end - end,
                    wrapped: false,
                    kind: items[index].kind,
                    cell: items[index].cell,
                };
                items[index].used = start - item_start;
                items.insert(index + 1, tail);
                let (head, tail) = (&items[index], &items[index + 1]);
                crate::log_debug!(
                    "screen_write_collect_trim: {:p} now {}-{} ({:p}) and {}-{} ({:p})",
                    head,
                    head.x,
                    head.x + head.used - 1,
                    head,
                    tail.x,
                    tail.x + tail.used - 1,
                    tail
                );
                return Some(index + 1);
            }
        }
        None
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
/// How many titles `CSI 22 t` keeps; pushing another drops the oldest.
const TITLE_STACK_LIMIT: usize = 10;
impl Screen {
    /// The cursor in visible-grid coordinates; it may be one column past the right edge after wrapping.
    pub fn cursor(&self) -> Point {
        Point {
            x: self.cursor_x,
            y: self.cursor_y,
        }
    }

    /// Zero-based cursor column; may equal grid width while a wrap is pending.
    pub fn cursor_x(&self) -> u32 {
        self.cursor_x
    }

    /// Zero-based visible cursor row, excluding history rows.
    pub fn cursor_y(&self) -> u32 {
        self.cursor_y
    }

    /// Installs visible-grid coordinates without clamping; writer motion rules validate them first.
    pub fn set_cursor(&mut self, cursor: Point) {
        self.cursor_x = cursor.x;
        self.cursor_y = cursor.y;
    }

    /// Sets the column without clamping, including the one-past-width pending-wrap position.
    pub fn set_cursor_x(&mut self, x: u32) {
        self.cursor_x = x;
    }

    /// Sets a visible row without clamping; callers preserve the initialized screen's bounds.
    pub fn set_cursor_y(&mut self, y: u32) {
        self.cursor_y = y;
    }

    /// Where `CSI s`/DECSC saved the cursor.
    pub fn saved_cursor(&self) -> Point {
        Point {
            x: self.saved_cursor_x,
            y: self.saved_cursor_y,
        }
    }

    /// Application terminal mode bits used by input encoding and screen writing.
    pub fn mode(&self) -> ScreenMode {
        self.mode
    }

    /// Enables selected screen bits only; flushing and terminal emission remain the writer's responsibility.
    pub fn insert_mode(&mut self, mode: ScreenMode) {
        self.mode
            .insert(mode);
    }

    /// Clears selected screen bits only, preserving all unrequested modes.
    pub fn remove_mode(&mut self, mode: ScreenMode) {
        self.mode
            .remove(mode);
    }

    /// Replaces every mode bit (a preview copying its source, a writer's reset).
    pub fn set_mode(&mut self, mode: ScreenMode) {
        self.mode = mode;
    }

    /// The `cursor-style` option's blinking bit, the only default mode.
    pub(crate) fn default_mode(&self) -> ScreenMode {
        self.default_mode
    }

    /// The scroll region as `(upper, lower)` rows.
    pub fn scroll_region(&self) -> (u32, u32) {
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

    /// Installs inclusive visible-row bounds, already validated by screen initialization or writer motion.
    pub(crate) fn set_scroll_region(&mut self, upper: u32, lower: u32) {
        self.scroll_upper = upper;
        self.scroll_lower = lower;
    }

    /// Copy-mode selection overlay, absent when no selection exists; does not modify stored grid cells.
    pub fn selection(&self) -> Option<&Selection> {
        self.sel
            .as_ref()
    }

    /// Borrows an existing copy-mode selection for cursor/visibility updates without creating one.
    pub fn selection_mut(&mut self) -> Option<&mut Selection> {
        self.sel
            .as_mut()
    }

    /// Replaces the owned selection overlay; `None` removes it without erasing grid contents.
    pub fn set_selection(&mut self, selection: Option<Selection>) {
        self.sel = selection;
    }

    /// Shared registry resolving this screen's cell links; present between initialization and release.
    pub fn hyperlinks(&self) -> Option<&Hyperlinks> {
        self.hyperlinks
            .as_ref()
    }

    /// Shares another screen's link registry, so copied cells keep resolving their links.
    pub fn set_hyperlinks(&mut self, hyperlinks: Option<Hyperlinks>) {
        self.hyperlinks = hyperlinks;
    }

    /// Application cursor shape; `Default` defers to the configured default shape.
    pub fn cursor_style(&self) -> CursorStyle {
        self.cursor_style
    }

    /// Sets the application's shape override without changing blinking mode or option defaults.
    pub(crate) fn set_cursor_style(&mut self, style: CursorStyle) {
        self.cursor_style = style;
    }

    /// Cursor shape resolved from the `cursor-style` option, used when the application selects default.
    pub(crate) fn default_cursor_style(&self) -> CursorStyle {
        self.default_cursor_style
    }

    /// OSC 12 cursor colour override; `Unset` selects the configured cursor colour.
    pub fn cursor_colour(&self) -> Colour {
        self.cursor_colour
    }

    /// Cursor colour resolved from options, independent of the application's OSC 12 override.
    pub fn default_cursor_colour(&self) -> Colour {
        self.default_cursor_colour
    }

    /// Installs the cursor defaults the `cursor-style`/`cursor-colour` options resolve to.
    /// Only replaces the defaults, leaving the application's explicit cursor settings alone.
    pub fn set_cursor_defaults(&mut self, style: CursorStyle, mode: ScreenMode, colour: Colour) {
        self.default_cursor_style = style;
        self.default_mode = mode;
        self.default_cursor_colour = colour;
    }

    /// Cleaned title bytes without a NUL terminator; empty until a title is accepted.
    pub fn title(&self) -> &[u8] {
        &self.title
    }

    /// Borrows the cleaned OSC 7 path, or `None` until an accepted path has been set.
    pub fn path(&self) -> Option<&bstr::BStr> {
        self.path
            .as_ref()
            .map(|path| bstr::BStr::new(path.as_slice()))
    }

    /// OSC 9;4 progress state and percentage, including its hidden/unspecified values.
    pub fn progress_bar(&self) -> ProgressBar {
        self.progress_bar
    }

    /// The main screen's grid while the alternate screen is on.
    pub fn saved_grid(&self) -> Option<&Grid> {
        self.saved_grid
            .as_deref()
    }

    /// Column-indexed tab stops for the current grid width.
    pub fn tab_stops(&self) -> &TabStops {
        &self.tab_stops
    }

    /// Borrows owned tab stops for HTS, TBC or width-reset operations.
    pub(crate) fn tab_stops_mut(&mut self) -> &mut TabStops {
        &mut self.tab_stops
    }

    /// Collected output indexed by visible row; empty until writer list initialization.
    pub(crate) fn write_list(&self) -> &[WriteLine] {
        &self.write_list
    }

    /// Borrows collected visible rows for trimming, flushing or scroll rotation without resizing the list.
    pub(crate) fn write_list_mut(&mut self) -> &mut [WriteLine] {
        &mut self.write_list
    }

    /// The initialized screen's grid.
    /// Panics for the released/default screen; callers must initialize it first.
    pub fn grid(&self) -> &Grid {
        self.grid_owner
            .as_deref()
            .expect("screen grid is initialized")
    }

    /// The initialized screen's grid.
    /// Panics for the released/default screen; callers must initialize it first.
    pub fn grid_mut(&mut self) -> &mut Grid {
        self.grid_owner
            .as_deref_mut()
            .expect("screen grid is initialized")
    }

    /// The grid and one writer line, whose storage is disjoint.
    /// Requires an initialized grid and a collected-output list containing visible row `y`.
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
    /// Requires an initialized grid; discards any previously collected runs.
    pub(crate) fn reset_write_lines(&mut self) {
        let lines = self
            .grid()
            .height() as usize;
        self.write_list = std::iter::repeat_with(WriteLine::default)
            .take(lines)
            .collect();
    }

    /// Makes this a new, empty `width` by `height` screen keeping up to
    /// `history_limit` history lines. Consumes the shared character and width tables,
    /// replaces prior resources, then resets terminal state. Port of `screen_init()`.
    pub fn init(&mut self, resources: ScreenResources, width: u32, height: u32, history_limit: u32) {
        let ScreenResources {
            widths,
            characters,
            hyperlink_store,
            extended_keys,
        } = resources;
        let grid_owner = Box::new(Grid::new(widths, characters, width, height, history_limit));
        *self = Screen {
            grid_owner: Some(grid_owner),
            mode: ScreenMode::CURSOR,
            ..Screen::default()
        };
        self.reinit(extended_keys, hyperlink_store, true);
    }

    /// Resets this to a terminal's starting state, leaving the alternate screen
    /// and clearing the visible lines. `check_clear` asks for tmux's debug check
    /// that they were already clear, which non-debug builds skip.
    /// Requires an initialized grid; preserves CRLF, applies the current extended-keys policy,
    /// and resets tabs, selection, saved titles, progress and hyperlinks in upstream order.
    /// Takes only reset resources so reinitialization never clones the grid's two tables.
    /// Port of `screen_reinit()`.
    pub fn reinit(
        &mut self,
        extended_keys: crate::kernel::option_choices::ExtendedKeys,
        hyperlink_store: Rc<RefCell<HyperlinkStore>>,
        check_clear: bool,
    ) {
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
        if extended_keys == crate::kernel::option_choices::ExtendedKeys::Always {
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
        self.reset_hyperlinks(hyperlink_store);
    }

    /// Empties the link registry, making one if this screen has none.
    /// Other screens sharing the registry also lose its links. Port of `screen_reset_hyperlinks()`.
    pub fn reset_hyperlinks(&mut self, store: Rc<RefCell<HyperlinkStore>>) {
        match &self.hyperlinks {
            Some(links) => links.reset(),
            None => self.hyperlinks = Some(Hyperlinks::new(store)),
        }
    }

    /// Releases everything this screen owns and leaves the empty [`Default`] screen.
    /// Port of `screen_free()`; shared hyperlink registries remain owned by their other handles.
    pub fn free(&mut self) {
        *self = Screen::default();
    }

    /// Puts the tab stops back to every eighth column of this screen's width.
    /// Requires an initialized grid. Port of `screen_reset_tabs()`.
    pub fn reset_tabs(&mut self) {
        let width = self
            .grid()
            .width();
        self.tab_stops
            .reset(width);
    }

    /// Applies captured defaults without reading options while this screen is borrowed.
    /// Clears default mode bits before deriving blinking from the style.
    /// Screen-update portion of `screen_set_default_cursor()`.
    pub fn apply_default_cursor(&mut self, cursor: DefaultCursor) {
        self.default_cursor_colour = cursor.colour;
        self.default_mode = ScreenMode::empty();
        screen_set_cursor_style(cursor.style, &mut self.default_cursor_style, &mut self.default_mode);
    }

    /// Sets the cursor colour OSC 12 chose; [`Colour::Unset`] goes back to the default.
    pub fn set_cursor_colour(&mut self, colour: Colour) {
        self.cursor_colour = colour;
    }

    /// Sets the title as `clean_name` cleans it, with `#(` defused when
    /// `untrusted`; false, keeping the title, when `title` is not valid UTF-8.
    /// Requires an initialized grid for its width table. Port of `screen_set_title()`.
    pub fn set_title(&mut self, title: &[u8], untrusted: bool) -> bool {
        let Some(title) = clean_name(
            self.grid()
                .widths(),
            title,
            untrusted,
        ) else {
            return false;
        };
        self.title = title.into();
        true
    }

    /// Sets the path as [`Screen::set_title`] sets the title.
    /// Requires an initialized grid; rejected paths leave the old path unchanged and return false.
    /// Port of `screen_set_path()`.
    pub fn set_path(&mut self, path: &[u8], untrusted: bool) -> bool {
        let Some(path) = clean_name(
            self.grid()
                .widths(),
            path,
            untrusted,
        ) else {
            return false;
        };
        self.path = Some(path);
        true
    }

    /// Saves the title (`CSI 22 t`), dropping the oldest saved one when the stack is full.
    /// Logs the previous stack length before mutation. Port of `screen_push_title()`.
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
    /// Logs the previous stack length; an empty stack leaves the title alone. Port of `screen_pop_title()`.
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
    /// Always updates the state before considering the amount. Port of `screen_set_progress_bar()`.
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
    /// Requires an initialized grid; clears collected output before resizing and recreates
    /// existing writer lines afterward. A width change resets tabs. Port of `screen_resize_cursor()`.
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
    /// Requires an initialized grid; zero height is fatal. Resets the scroll region after
    /// adjusting lines and history. Port of `screen_resize_y()`.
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
    /// Missing or hidden selections cover nothing. Port of `screen_check_selection()`.
    pub fn check_selection(&self, x: u32, y: u32) -> bool {
        self.sel
            .as_ref()
            .is_some_and(|selection| selection.contains(x, y))
    }

    /// Writes `source` as the selection draws it to `destination`; returns false,
    /// leaving `destination` alone, when this screen shows no selection.
    /// Does not test whether a coordinate lies inside the selection. Port of `screen_select_cell()`.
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
    /// Requires an initialized grid; captures the wrapped cursor position before reflow
    /// and resolves it afterward. Port of `screen_reflow()`.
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
    /// Requires an initialized grid; duplicates visible lines before clearing the main view.
    /// Port of `screen_alternate_on()`.
    pub fn alternate_on(&mut self, cell: &Cell, save_cursor: bool) -> bool {
        if self
            .saved_grid
            .is_some()
        {
            return false;
        }
        let grid = self.grid();
        let (width, height) = (grid.width(), grid.height());
        let mut saved_grid =
            Box::new(Grid::new(Rc::clone(grid.widths()), Rc::clone(grid.character_table()), width, height, 0));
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
    /// Requires an initialized grid; temporarily resizes to the saved dimensions before restoring
    /// lines, then reflows to the current size and clamps the cursor. Port of `screen_alternate_off()`.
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
    mod tab_stops {
        use super::super::TabStops;

        #[test]
        fn tab_stops_are_set_and_cleared_within_the_width_only() {
            let mut tabs = TabStops::default();
            tabs.reset(12);
            assert_eq!(
                tabs.stops
                    .len(),
                12
            );
            assert!(tabs.contains(8) && !tabs.contains(0) && !tabs.contains(7));
            tabs.set(2);
            tabs.clear(8);
            assert!(tabs.contains(2) && !tabs.contains(8));
            tabs.set(40);
            assert!(!tabs.contains(40), "no stop past the width");
            assert_eq!(
                tabs.stops
                    .len(),
                12,
                "setting an out-of-width stop does not grow storage"
            );
            tabs.clear_all();
            assert!((0..12).all(|column| !tabs.contains(column)));
        }
    }

    use super::*;
    use crate::kernel::colour::AnsiColour;
    use crate::kernel::geometry::Point;
    use crate::kernel::option_choices::ModeKeys;
    use crate::text::utf8::Utf8Char;
    use std::ffi::CString;
    use std::ptr;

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

    /// A screen with the server options [`Screen::reinit`] reads.
    mod lifecycle {
        use super::*;
        use crate::app::role::server::tests::message::MessageFixture;
        use crate::config::options::OptionDef;
        use crate::kernel::cell::GRID_DEFAULT_CELL;
        use std::ffi::CStr;

        const WIDTH: u32 = 20;
        const HEIGHT: u32 = 4;

        struct Fixture {
            screen: Box<Screen>,
            _options: MessageFixture,
        }

        impl Fixture {
            fn new() -> Self {
                Self::sized(WIDTH, HEIGHT, 0)
            }

            fn sized(width: u32, height: u32, history_limit: u32) -> Self {
                let options = MessageFixture::new(1000);
                let definition = OptionDef::find(b"extended-keys").expect("extended-keys is in the schema");
                let globals = options
                    .core()
                    .mux_borrow()
                    .globals();
                let global_options = globals.global_options();
                global_options
                    .borrow_mut()
                    .set_default(definition, None);
                let mut screen = Box::new(Screen::default());
                screen.init(
                    options
                        .core()
                        .ui_borrow()
                        .screen_resources(),
                    width,
                    height,
                    history_limit,
                );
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
            use crate::kernel::cell::GRID_DEFAULT_CELL;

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
                        .view_set_cells(0, row as u32, &GRID_DEFAULT_CELL, &[*byte]);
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
                    ..GRID_DEFAULT_CELL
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
            assert!(screen.alternate_on(&GRID_DEFAULT_CELL, true));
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
                let core = fixture
                    ._options
                    .core();
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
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
                crate::emulator::test_support::input::refresh_settings(core);
                screen.reinit(
                    core.server_borrow()
                        .with_input(None, |input| {
                            input
                                .emulator()
                                .settings()
                                .extended_keys
                        }),
                    Rc::clone(
                        core.ui_borrow()
                            .hyperlinks(),
                    ),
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
            let core = fixture
                ._options
                .core();
            fixture
                .screen
                .init(
                    core.ui_borrow()
                        .screen_resources(),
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
            let core = fixture
                ._options
                .core();
            fixture
                .screen
                .reinit(
                    core.server_borrow()
                        .with_input(None, |input| {
                            input
                                .emulator()
                                .settings()
                                .extended_keys
                        }),
                    Rc::clone(
                        core.ui_borrow()
                            .hyperlinks(),
                    ),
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
                    .grid()
                    .width())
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
                    let globals = core
                        .mux_borrow()
                        .globals();
                    let mut options = globals
                        .global_window_options()
                        .borrow_mut();
                    for name in [c"cursor-colour", c"cursor-style"] {
                        let definition =
                            OptionDef::find(name.to_bytes()).expect("cursor option is in the schema");
                        options.set_default(definition, None);
                    }
                    options.set_string(b"cursor-colour", b"red", false);
                    options.set_number(b"cursor-style", 5);
                }
                use crate::config::cursor_colour::{CURSOR_COLOUR, CURSOR_STYLE, default_cursor_values};
                let options = core.options(crate::config::options::OptionOwner::GlobalWindow);
                let colour = options.string(CURSOR_COLOUR);
                let (colour, style) = default_cursor_values(&colour, options.number(CURSOR_STYLE));
                fixture
                    .screen
                    .apply_default_cursor(DefaultCursor::new(colour, style));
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
    fn cursor_colour_is_stored_as_set_and_printed_as_formats_show_it() {
        let mut target = Screen::default();
        target.set_cursor_colour(Colour::Rgb(0xff, 0, 0x10));
        assert_eq!(CString::from(target.cursor_colour).as_bytes(), b"#ff0010");
        target.set_cursor_colour(Colour::Unset);
        assert_eq!(target.cursor_colour, Colour::Unset);
        assert_eq!(CString::from(target.default_cursor_colour).as_bytes(), b"none");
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

        target.sel = Some(Selection::new(false, ModeKeys::Vi, (0, 0), (5, 2), 0, Cell::default()));
        assert!(target.check_selection(0, 0));
        assert!(target.select_cell(&mut drawn, &source));
        assert_eq!(
            drawn
                .character
                .as_bytes(),
            b"x"
        );

        if let Some(selection) = &mut target.sel {
            selection.set_hidden(true);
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
