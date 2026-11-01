use std::ops;
use std::time::Duration;

use bstr::{BStr, BString, ByteSlice};
use soma_emulator::grid::grid::Grid;
use soma_emulator::grid::line::LineFlags;
use soma_emulator::screen::screen::Screen;
use soma_emulator::screen_write::message_units::screen_write_strlen;
use soma_emulator::screen_write::screen_writer::ScreenWriter;
use soma_kernel::cell::{CellFlags, GRID_DEFAULT_CELL};
use soma_kernel::geometry::Point;
use soma_kernel::option_choices::ModeKeys;
use soma_platform::osdep_linux::get_timer;
use soma_text::utf8::utf8_char::Utf8Char;

use super::copy_mode_state::CopyModeState;
use super::copy_search_pattern::CopySearchPattern;
use super::interaction::{CopySearchOrJump, SearchDirection};
use crate::mode::mode_ctx::ModeCtx;

/// Total mark-scan budget, after which highlighting is cleared and search is marked timed out.
const WINDOW_COPY_SEARCH_TIMEOUT: Duration = Duration::from_micros(10000);
/// History-counting budget before falling back to a visible-row scan with a partial count.
const WINDOW_COPY_SEARCH_ALL_TIMEOUT: Duration = Duration::from_micros(200);

/// Remembered search, incremental origin and visible match identities.
/// Owns text and a viewport-sized mark allocation; zero marks are unhighlighted and nonzero generations identify matches.
/// Mirrors the search fields of `struct window_copy_mode_data`; clearing marks retains text and incremental origin.
pub struct CopySearch {
    kind: CopySearchOrJump,
    direction: SearchDirection,
    regex: bool,
    text: Option<BString>,
    marks: Option<Box<[u8]>>,
    /// Exact count or a rounded lower bound when partial; `None` means no reportable count.
    count: Option<u32>,
    current_index: Option<usize>,
    /// Sorted absolute match starts; an empty allocation also records a completed partial scan.
    positions: Option<Vec<u32>>,
    more: bool,
    all: bool,
    /// Incremental-search starting viewport cursor and history offset, not absolute backing coordinates.
    origin: Option<(Point, u32)>,
    generation: u8,
    timed_out: bool,
}

impl Default for CopySearch {
    /// Preserve translated zero-state policy: no search/marks, zero origin and visible-only initial scan policy.
    /// Normal mode initialization uses `new` to clear the origin and request a first full-history scan.
    fn default() -> Self {
        Self {
            kind: CopySearchOrJump::Off,
            direction: SearchDirection::Backward,
            regex: false,
            text: None,
            marks: None,
            count: None,
            current_index: None,
            positions: None,
            more: false,
            all: false,
            origin: Some((Point::default(), 0)),
            generation: 0,
            timed_out: false,
        }
    }
}

/// Compare character bytes only after byte length and display width agree.
/// Case-insensitive single-byte matching lowers the candidate byte; the search byte must already be lowercase.
/// Character portion of `window_copy_search_compare()`; multibyte characters always compare raw bytes.
pub(super) fn window_copy_characters_match(
    character: &Utf8Char,
    search: &Utf8Char,
    case_insensitive: bool,
) -> bool {
    if character.len() != search.len() || character.width() != search.width() {
        return false;
    }
    if case_insensitive && character.len() == 1 {
        return character
            .first_byte()
            .to_ascii_lowercase()
            == search.first_byte();
    }
    character.as_bytes() == search.as_bytes()
}

/// Step one absolute backing cell left, crossing rows and optionally wrapping the grid's first cell to its last.
/// Without wrapping the first cell is unchanged; grid width must be positive. Port of `window_copy_move_left()`.
fn previous_search_cell(grid: &Grid, mut position: Point, wrap: bool) -> Point {
    if position.x == 0 {
        if position.y == 0 {
            if wrap {
                position.x = grid.width() - 1;
                // Trimming blank backing rows can leave an empty grid.
                position.y = (grid.history_size() + grid.height()).wrapping_sub(1);
            }
            return position;
        }
        position.x = grid.width() - 1;
        position.y -= 1;
    } else {
        position.x -= 1;
    }
    position
}
/// Step one absolute backing cell right, crossing rows and optionally wrapping the last cell to the origin.
/// Without wrapping the final cell is unchanged; grid width must be positive. Port of `window_copy_move_right()`.
fn next_search_cell(grid: &Grid, mut position: Point, wrap: bool) -> Point {
    if position.x == grid.width() - 1 {
        // Trimming blank backing rows can leave an empty grid.
        if position.y == (grid.history_size() + grid.height()).wrapping_sub(1) {
            if wrap {
                position = Point::default();
            }
            return position;
        }
        position.x = 0;
        position.y += 1;
    } else {
        position.x += 1;
    }
    position
}
/// Select the first search candidate under the key-mode rule without mutating cursor or marks.
/// Backward searches step left; forward Vi skips the current match, while Emacs starts at its cursor.
/// Candidate phase of `window_copy_search()`; returns the directional end row alongside the match.
pub fn initial_search_target(
    data: &CopyModeState,
    pattern: &mut CopySearchPattern<'_>,
    forward: bool,
    mode_keys: ModeKeys,
    wrap_search: bool,
) -> (u32, Option<(u32, u32)>) {
    let backing = data.backing();
    let grid = backing.grid();
    let mut column = data
        .position()
        .x;
    let mut row = grid.history_size() - data.history_offset()
        + data
            .position()
            .y;
    let end_line = if forward {
        if mode_keys == ModeKeys::Vi {
            if !data
                .search()
                .has_marks()
            {
                let position = next_search_cell(
                    grid,
                    Point {
                        x: column,
                        y: row,
                    },
                    wrap_search,
                );
                (column, row) = (position.x, position.y);
            } else {
                data.search()
                    .move_after_search_mark(grid, data.history_offset(), &mut column, &mut row, wrap_search);
            }
        }
        (grid.history_size() + grid.height()).wrapping_sub(1)
    } else {
        let position = previous_search_cell(
            grid,
            Point {
                x: column,
                y: row,
            },
            wrap_search,
        );
        (column, row) = (position.x, position.y);
        0
    };
    let target = pattern.jump(grid, (column, row), end_line, forward, wrap_search);
    (end_line, target)
}

/// Finalize the cursor and match index after marks and overlap retry have settled.
/// Requires resident backing and visible marks consistent with the viewport; does not draw or reenter.
/// Cursor-placement phase of `window_copy_search()`.
pub fn position_search_cursor(data: &mut CopyModeState, forward: bool, mode_keys: ModeKeys, wrap_search: bool) {
    let mut column = data
        .position()
        .x;
    let first_row = data
        .backing()
        .grid()
        .history_size()
        - data.history_offset();
    let mut row = first_row
        + data
            .position()
            .y;
    let grid_width = data
        .backing()
        .grid()
        .width();
    if forward {
        data.search_mut()
            .set_index(grid_width, column, row);
    }
    if forward && mode_keys == ModeKeys::Emacs {
        data.search()
            .move_after_search_mark(
                data.backing()
                    .grid(),
                data.history_offset(),
                &mut column,
                &mut row,
                wrap_search,
            );
        data.cursor_mut()
            .position_mut()
            .x = column;
        // An overlapping mark can move the result above the scrolled view.
        data.cursor_mut()
            .position_mut()
            .y = row.wrapping_sub(first_row);
    } else if !forward {
        position_reverse_search_cursor(data, column, row, first_row);
    }
    if !forward {
        let position = data.position();
        data.search_mut()
            .set_index(grid_width, position.x, first_row + position.y);
    }
}

/// Walk a reverse result to the beginning of its visible mark without wrapping through the grid origin.
/// Writes each accepted cell exactly as upstream does; the caller sets the final match index afterward.
/// Reverse-cursor phase of `window_copy_search()`; rows above the viewport retain the wrapping sentinel.
fn position_reverse_search_cursor(data: &mut CopyModeState, mut column: u32, mut row: u32, first_row: u32) {
    let Some(start) = CopySearch::mark_index(
        data.backing()
            .grid(),
        data.history_offset(),
        column,
        row,
    ) else {
        return;
    };
    while let Some(index) = CopySearch::mark_index(
        data.backing()
            .grid(),
        data.history_offset(),
        column,
        row,
    ) {
        if !data
            .search()
            .has_marks()
            || data
                .search()
                .mark_at(index as usize)
                != data
                    .search()
                    .mark_at(start as usize)
        {
            break;
        }
        data.cursor_mut()
            .position_mut()
            .x = column;
        // Reverse mark traversal can move the result above the scrolled view.
        data.cursor_mut()
            .position_mut()
            .y = row.wrapping_sub(first_row);
        if index == 0 {
            break;
        }
        let position = previous_search_cell(
            data.backing()
                .grid(),
            Point {
                x: column,
                y: row,
            },
            false,
        );
        (column, row) = (position.x, position.y);
    }
}
/// Clamp a flattened match span to the remaining visible cells; `start` must not exceed the total cell count.
/// Port of `window_copy_clip_width()`.
pub(super) fn window_copy_clip_width(width: u32, start: u32, columns: u32, rows: u32) -> u32 {
    width.min(columns * rows - start)
}
/// Rebuild visible highlights using an existing search screen or one constructed from remembered text.
/// Requires installed text; invalid regex releases marks and returns `false`, while valid scans return `true`
/// even if their time budget clears marks. Scan policy decides whether to update history counts.
/// Port of `window_copy_search_marks()`.
pub fn window_copy_search_marks_ctx(
    context: &mut ModeCtx<'_>,
    search_screen: Option<&Screen>,
    regex: bool,
    visible_only: bool,
) -> bool {
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let text = data
        .search()
        .text()
        .expect("search text initialized");
    let mut owned_search_screen = Screen::default();
    let search_screen = if let Some(search_screen) = search_screen {
        search_screen
    } else {
        let width = screen_write_strlen(
            context
                .input()
                .widths(),
            |out| out.bytes(text),
        ) as u32;
        owned_search_screen.init(
            context
                .ui()
                .screen_resources(),
            width,
            1,
            0,
        );
        context
            .ui()
            .with_writer(|borrow| {
                let mut writer = ScreenWriter::start(borrow, &mut owned_search_screen);
                writer.nputs_bytes(-1, &GRID_DEFAULT_CELL, text);
                writer.finish();
            });
        &owned_search_screen
    };
    let pattern = CopySearchPattern::new(search_screen.grid(), text, regex);
    drop(data);
    let mut data = state.borrow_mut();
    let Some(mut pattern) = pattern else {
        data.search_mut()
            .release_search_marks();
        return false;
    };
    data.scan_backing_search_marks(&mut pattern, visible_only);
    true
}
/// Clear highlights and count metadata without forgetting the search string or incremental origin.
/// Does not repaint. Port of `window_copy_clear_marks()`.
pub fn window_copy_clear_marks_ctx(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    state
        .borrow_mut()
        .search_mut()
        .clear_search_marks();
}

impl CopySearch {
    /// Commits direction and returns the next scan policy, rejecting an already timed-out search.
    pub fn prepare_search(&mut self, direction: SearchDirection, same_search: bool) -> Option<bool> {
        self.direction = direction;
        if self.timed_out() {
            return None;
        }
        let visible_only = !self.all
            && same_search
            && self
                .positions
                .is_some();
        if !visible_only {
            self.all = false;
        }
        if !visible_only && self.has_marks() {
            self.clear_search_marks();
        }
        Some(visible_only)
    }
    /// Initialize an active mode without incremental origin and with its first search scanning all history.
    pub(super) fn new() -> Self {
        Self {
            origin: None,
            all: true,
            ..Self::default()
        }
    }

    /// Borrow repeat-search text with its saved kind/direction, or `None` when no text is remembered.
    pub fn last_search(&self) -> Option<(&BStr, CopySearchOrJump, SearchDirection)> {
        Some((self.text()?, self.kind, self.direction))
    }

    /// Replace owned search text and repeat policy without changing marks, count or incremental origin.
    pub fn remember_search(
        &mut self,
        text: BString,
        kind: CopySearchOrJump,
        direction: SearchDirection,
        regex: bool,
    ) {
        self.text = Some(text);
        self.kind = kind;
        self.direction = direction;
        self.regex = regex;
    }

    /// Replace owned raw search bytes without changing repeat policy, marks, counts or incremental origin.
    pub fn replace_text(&mut self, text: Option<BString>) {
        self.text = text;
    }

    /// Borrow remembered raw search bytes, or `None` before a search string has been installed.
    pub fn text(&self) -> Option<&BStr> {
        self.text
            .as_ref()
            .map(|text| text.as_bstr())
    }

    /// Set search kind/regex policy and clear a previous timeout only when remembered text is present.
    /// Return `false` without mutation when no text exists.
    pub fn begin_search(&mut self, kind: CopySearchOrJump, regex: bool) -> bool {
        if self
            .text
            .is_none()
        {
            return false;
        }
        self.kind = kind;
        self.regex = regex;
        self.timed_out = false;
        true
    }

    /// Incremental origin as viewport-relative cursor plus rows scrolled back; `None` means not captured.
    pub(crate) fn origin(&self) -> Option<(Point, u32)> {
        self.origin
    }
    /// Capture the viewport cursor and history offset together before incremental text changes.
    pub(super) fn set_origin(&mut self, position: Point, offset: u32) {
        self.origin = Some((position, offset));
    }
    /// Forget the incremental restore point without changing current cursor, text or highlights.
    pub fn clear_origin(&mut self) {
        self.origin = None;
    }
    /// Remembered regex request for repeat searches; literal-only text may still bypass compilation.
    pub fn regex(&self) -> bool {
        self.regex
    }
    /// Direction of the last executed search, retained separately from its repeat kind.
    pub fn direction(&self) -> SearchDirection {
        self.direction
    }
    /// Whether the scan budget expired, blocking further searches until a new search resets it.
    pub(crate) fn timed_out(&self) -> bool {
        self.timed_out
    }
    /// Sets whether the search budget has expired without changing remembered text or marks.
    pub(crate) fn set_timed_out(&mut self, timed_out: bool) {
        self.timed_out = timed_out;
    }
    /// Returns the current one-based match index, if an exact match is selected.
    pub(crate) fn current_index(&self) -> Option<usize> {
        self.current_index
    }
    /// Restores the saved match index without rescanning or changing highlights.
    pub(crate) fn set_current_index(&mut self, current_index: Option<usize>) {
        self.current_index = current_index;
    }
    /// Whether viewport highlight storage exists, even when every stored identity is zero.
    pub fn has_marks(&self) -> bool {
        self.marks
            .is_some()
    }
    /// Borrow visible-cell identities, using an empty slice when marks are absent or temporarily lent to output.
    pub(super) fn marks(&self) -> &[u8] {
        self.marks
            .as_deref()
            .unwrap_or_default()
    }
    /// Read a flattened visible-cell identity; zero denotes no match.
    ///
    /// # Panics
    /// Panics unless marks are resident and `index` is within their viewport-sized allocation.
    pub(super) fn mark_at(&self, index: usize) -> u8 {
        self.marks()[index]
    }
    /// Check whether a nonempty, in-bounds inclusive mark range shares one identity, including identity zero.
    pub fn marks_cover(&self, range: ops::RangeInclusive<usize>) -> bool {
        let marks = self.marks();
        let mark = marks[*range.start()];
        marks[range]
            .iter()
            .all(|value| *value == mark)
    }
    /// Report an exact/rounded match count and whether history counting ended early.
    pub(crate) fn counts(&self) -> (Option<u32>, bool) {
        (self.count, self.more)
    }
    /// Supply the remembered regex policy for viewport rescans only while marks exist and search has not timed out.
    pub fn rescan_regex(&self) -> Option<bool> {
        (self.has_marks() && !self.timed_out).then_some(self.regex)
    }

    /// Transfer mark ownership to pane rendering so the state borrow can end before reentrant output.
    /// The caller must return the allocation afterward; text/count remain in the mode during the handoff.
    pub(super) fn take_marks(&mut self) -> Option<Box<[u8]>> {
        self.marks
            .take()
    }
    /// Return the allocation lent to rendering without changing identities, count or search policy.
    pub(super) fn restore_marks(&mut self, marks: Option<Box<[u8]>>) {
        self.marks = marks;
    }

    /// Release highlight storage alone, retaining count metadata and remembered search policy.
    pub(super) fn release_search_marks(&mut self) {
        self.marks = None;
    }

    /// Forget highlights and their reportable count, but preserve text, origin, direction and timeout state.
    /// State portion of `window_copy_clear_marks()`.
    pub(super) fn clear_search_marks(&mut self) {
        self.count = None;
        self.current_index = None;
        self.positions = None;
        self.more = false;
        self.release_search_marks();
    }

    /// Allocate/reuse one mark byte per visible cell, zero it and restart identities at one.
    /// Existing storage must match grid dimensions; resize callers clear marks before rescanning.
    fn reset_search_marks(&mut self, grid: &Grid) {
        let cells = (grid.width() * grid.height()) as usize;
        // Resizing clears the marks first; repeated scans reuse this visible-cell allocation.
        let marks = self
            .marks
            .get_or_insert_with(|| vec![0; cells].into_boxed_slice());
        marks.fill(0);
        self.generation = 1;
    }

    /// Store an exact count or partial lower bound of 10, 100 or 1000 using strictly exceeded thresholds.
    /// Partial counts of ten or fewer are unreportable; always store whether the scan was partial.
    fn set_search_count(&mut self, matches: u32, partial: bool) {
        self.count = match (partial, matches) {
            (false, _) => Some(matches),
            (true, 1001..) => Some(1000),
            (true, 101..) => Some(100),
            (true, 11..) => Some(10),
            (true, _) => None,
        };
        self.more = partial;
        if partial {
            self.current_index = None;
            if let Some(positions) = &mut self.positions {
                positions.clear();
                positions.shrink_to(1);
            }
        }
    }

    /// Append an absolute match start to the sorted history index, discarding the index on u32 overflow.
    /// Calls must arrive in row/column order; absent index storage disables recording for the remaining scan.
    /// Port of `window_copy_grow_searchpos()`; Vec owns capacity growth instead of manual reallocation.
    fn record_position(&mut self, width: u32, column: u32, row: u32) {
        let Some(positions) = &mut self.positions else { return };
        let Some(position) = row
            .checked_mul(width)
            .and_then(|position| position.checked_add(column))
        else {
            self.positions = None;
            return;
        };
        positions.push(position);
    }

    /// Select the one-based count index for an exact absolute match start, or clear it if absent/overflowed.
    /// Requires sorted recorded positions. Port of `window_copy_search_set_index()`.
    fn set_index(&mut self, width: u32, column: u32, row: u32) {
        self.current_index = None;
        let Some(position) = row
            .checked_mul(width)
            .and_then(|position| position.checked_add(column))
        else {
            return;
        };
        if let Some(positions) = &self.positions
            && let Ok(index) = positions.binary_search(&position)
        {
            self.current_index = Some(index + 1);
        }
    }

    /// Count matches and mark visible cells, preserving counts on visible-only rescans.
    /// Full-history counting has a short deadline before restarting over visible rows with a partial count;
    /// the overall timeout clears marks/counts and blocks further searches until explicitly reset.
    /// Reuse viewport-sized storage and nonzero generation IDs. Port of the scan in `window_copy_search_marks()`.
    pub(super) fn scan_search_marks(
        &mut self,
        grid: &Grid,
        pattern: &mut CopySearchPattern<'_>,
        visible_only: bool,
        offset: u32,
    ) {
        // Step 1: initialize count tracking and the short history budget without resetting the overall timer.
        let started = get_timer();
        let old_index = self.current_index;
        if !visible_only {
            self.current_index = None;
            self.positions = Some(Vec::with_capacity(64));
        }
        let regex = pattern
            .regex()
            .is_some();
        let (mut first_row, mut end_row, mut deadline) = if visible_only {
            let (first, end) = Self::visible_lines(grid, offset);
            (first, end, None)
        } else {
            (
                0,
                grid.history_size() + grid.height(),
                Some(Duration::from_micros(get_timer()) + WINDOW_COPY_SEARCH_ALL_TIMEOUT),
            )
        };
        let mut matches = 0;
        let mut partial = false;
        loop {
            // Step 2: mark complete rows before checking budgets, retaining counts across a visible retry.
            self.reset_search_marks(grid);
            for row in first_row..end_row {
                matches += self.scan_search_row(grid, pattern, row, offset, visible_only, regex);
                let now = get_timer();
                // A backwards realtime fallback jump expires the search deadline, like C.
                if Duration::from_micros(now.wrapping_sub(started)) > WINDOW_COPY_SEARCH_TIMEOUT {
                    self.timed_out = true;
                    break;
                }
                if deadline.is_some_and(|deadline| Duration::from_micros(now) > deadline) {
                    partial = true;
                    break;
                }
            }
            // Step 3: expire entirely or retry only visible context, then publish the count/index policy.
            if self.timed_out {
                self.clear_search_marks();
                return;
            }
            if partial && deadline.is_some() {
                (first_row, end_row) = Self::visible_lines(grid, offset);
                deadline = None;
                continue;
            }
            if !visible_only {
                self.set_search_count(matches, partial);
                if !partial {
                    self.current_index = old_index.filter(|index| *index > 0 && *index <= matches as usize);
                }
            }
            return;
        }
    }

    /// Count and highlight one backing row, advancing by marked widths so tab/regex spans keep upstream overlap rules.
    /// Requires initialized viewport marks and a consistent offset; offscreen matches still contribute to the count.
    /// Row-scan phase of `window_copy_search_marks()`; no allocations beyond the existing history index growth.
    fn scan_search_row(
        &mut self,
        grid: &Grid,
        pattern: &mut CopySearchPattern<'_>,
        row: u32,
        offset: u32,
        visible_only: bool,
        regex: bool,
    ) -> u32 {
        let mut matches = 0;
        let mut next_column = 0;
        while let Some((column, mut width)) = pattern.find(grid, row, next_column..grid.width(), false) {
            if regex {
                let cell = if column == 0 && width == 0 {
                    GRID_DEFAULT_CELL
                } else {
                    grid.cell(column + width - 1, row)
                };
                let character_width = cell
                    .character
                    .width();
                if character_width > 2 {
                    width += u32::from(character_width - 1);
                }
            }
            matches += 1;
            if !visible_only {
                self.record_position(grid.width(), column, row);
            }
            next_column = column + self.mark_search_match(grid, offset, column, row, width, regex);
        }
        matches
    }

    /// Compute the exclusive scan-row bounds for a viewport, extending upward across its wrapped logical line.
    /// Offset must be within history. Port of `window_copy_visible_lines()`.
    fn visible_lines(grid: &Grid, offset: u32) -> (u32, u32) {
        let first = grid.history_size() - offset;
        let mut start = first;
        while start > 0
            && grid
                .line(start - 1)
                .flags()
                .contains(LineFlags::WRAPPED)
        {
            start -= 1;
        }
        (start, first + grid.height())
    }

    /// Map a valid backing column and absolute row to a flattened visible mark index.
    /// Offset must be within history; offscreen rows or zero visible height return `None`.
    /// Port of `window_copy_search_mark_at()`.
    pub fn mark_index(grid: &Grid, offset: u32, x: u32, y: u32) -> Option<u32> {
        let first = grid.history_size() - offset;
        if y < first || grid.height() == 0 || y - first >= grid.height() {
            return None;
        }
        Some((y - first) * grid.width() + x)
    }

    /// Advance backing coordinates past their contiguous nonzero visible match identity.
    /// Requires initialized marks for visible cells; offscreen/unmarked positions are unchanged.
    /// Stop at the grid end without wrap. Port of `window_copy_move_after_search_mark()`.
    pub fn move_after_search_mark(&self, grid: &Grid, offset: u32, x: &mut u32, y: &mut u32, wrap: bool) {
        let Some(start) = Self::mark_index(grid, offset, *x, *y) else {
            return;
        };
        let mark = self.mark_at(start as usize);
        if mark == 0 {
            return;
        }
        while let Some(index) = Self::mark_index(grid, offset, *x, *y) {
            if self.mark_at(index as usize) != mark {
                break;
            }
            if !wrap && *x == grid.width() - 1 && *y == grid.history_size() + grid.height() - 1 {
                break;
            }
            let position = next_search_cell(
                grid,
                Point {
                    x: *x,
                    y: *y,
                },
                wrap,
            );
            (*x, *y) = (position.x, position.y);
        }
    }

    /// Mark a visible match with the next nonzero identity, preserving previously marked overlap cells.
    /// Requires initialized visible-cell storage; literal tabs extend spans and clipping keeps writes in bounds.
    /// Return marked/advance width, or original width for offscreen starts; generations wrap from 255 to one.
    /// Port of `window_copy_search_mark_match()`.
    fn mark_search_match(&mut self, grid: &Grid, offset: u32, x: u32, y: u32, width: u32, regex: bool) -> u32 {
        let Some(start) = Self::mark_index(grid, offset, x, y) else {
            return width;
        };
        let mut marked_width = window_copy_clip_width(width, start, grid.width(), grid.height());
        let mut index = start;
        let marks = self
            .marks
            .as_deref_mut()
            .expect("search marks initialized");
        while index < start + marked_width {
            if !regex {
                let cell = grid.cell(x + index - start, y);
                if cell
                    .flags
                    .contains(CellFlags::TAB)
                {
                    marked_width += u32::from(
                        cell.character
                            .width()
                            - 1,
                    );
                }
                marked_width = window_copy_clip_width(marked_width, start, grid.width(), grid.height());
            }
            if marks[index as usize] == 0 {
                marks[index as usize] = self.generation;
            }
            index += 1;
        }
        self.generation = if self.generation == u8::MAX {
            1
        } else {
            self.generation + 1
        };
        marked_width
    }

    /// Extract raw bytes for the contiguous match identity at a viewport cursor or its preceding cell.
    /// Preserve tabs and omit padding across rows; cursor/offset and marks must describe the same visible grid.
    /// Absent marks, offscreen/unmarked positions or byte-empty extraction return `None`.
    /// Port of `window_copy_match_at_cursor()`.
    pub(super) fn match_at_cursor(&self, grid: &Grid, position: Point, offset: u32) -> Option<BString> {
        let marks = self
            .marks
            .as_deref()?;
        let row = grid.history_size() - offset + position.y;
        let mut at = Self::mark_index(grid, offset, position.x, row)? as usize;
        if marks[at] == 0 {
            at = at.checked_sub(1)?;
            if marks[at] == 0 {
                return None;
            }
        }

        let mark = marks[at];
        let mut start = at;
        let mut end = at;
        while start > 0 && marks[start - 1] == mark {
            start -= 1;
        }
        while end + 1 < marks.len() && marks[end + 1] == mark {
            end += 1;
        }
        let mut bytes = Vec::new();
        for index in start..=end {
            let row = index as u32 / grid.width();
            let column = index as u32 % grid.width();
            let cell = grid.cell(column, grid.history_size() - offset + row);
            if cell
                .flags
                .contains(CellFlags::TAB)
            {
                bytes.push(b'\t');
            } else if !cell
                .flags
                .contains(CellFlags::PADDING)
            {
                bytes.extend_from_slice(
                    cell.character
                        .as_bytes(),
                );
            }
        }
        if bytes.is_empty() { None } else { Some(bytes.into()) }
    }
}

/// Exposes search-count and early-termination observations to other crates' copy-mode tests.
#[cfg(test)]
pub mod test_hooks {
    use super::CopySearch;

    /// The match count and whether history counting ended early.
    pub fn counts(search: &CopySearch) -> (Option<u32>, bool) {
        search.counts()
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::cell::Cell;

    use super::super::test_fixtures;
    use super::super::test_fixtures::{history_grid, text_grid, write_grid_cell};
    use super::*;

    #[test]
    fn full_scan_tracks_match_indexes_and_visible_scan_preserves_them() {
        let grid = text_grid(8, b"ab ab ab");
        let needle = text_grid(2, b"ab");
        let mut pattern = CopySearchPattern::new(&needle, b"ab", false).unwrap();
        let mut search = CopySearch::new();
        assert_eq!(search.counts(), (None, false));
        search.scan_search_marks(&grid, &mut pattern, false, 0);
        for (column, expected) in [(0, Some(1)), (3, Some(2)), (6, Some(3)), (7, None)] {
            search.set_index(8, column, 0);
            assert_eq!(search.current_index, expected);
        }
        search.set_index(8, 3, 0);
        search.scan_search_marks(&grid, &mut pattern, true, 0);
        assert_eq!(search.current_index, Some(2));
        search.scan_search_marks(&grid, &mut pattern, false, 0);
        assert_eq!(search.current_index, Some(2));
        search.set_search_count(120, true);
        assert_eq!(search.current_index, None);
        assert_eq!(search.positions, Some(Vec::new()));
        search.clear_search_marks();
        assert_eq!(search.positions, None);
    }

    #[test]
    fn flattened_search_positions_reject_overflow() {
        let mut search = CopySearch::new();
        search.positions = Some(Vec::new());
        search.record_position(2, 0, u32::MAX);
        assert_eq!(search.positions, None);
        search.set_index(2, 0, u32::MAX);
        assert_eq!(search.current_index, None);
    }

    mod construction {
        use super::*;

        /// Both constructors start without a remembered search, matches or timeout.
        fn assert_empty_search(search: &CopySearch) {
            assert_eq!(search.kind, CopySearchOrJump::Off);
            assert!(!search.regex);
            assert!(
                search
                    .text
                    .is_none()
            );
            assert_eq!(search.direction, SearchDirection::Backward);
            assert!(
                search
                    .marks
                    .is_none()
            );
            assert_eq!(search.counts(), (None, false));
            assert!(!search.timed_out);
            assert_eq!(search.generation, 0);
        }

        /// Given no mode initializer, when defaulted, then the origin and scan policy retain their zero values.
        #[test]
        fn default_keeps_zero_origin_and_visible_scan_policy() {
            // Given / When
            let search = CopySearch::default();

            // Then
            assert_empty_search(&search);
            assert_eq!(search.origin(), Some((Point::default(), 0)));
            assert!(!search.all);
        }

        /// Given mode initialization, when constructed, then the first scan includes history and has no origin.
        #[test]
        fn initialized_search_scans_all_rows_without_an_incremental_origin() {
            // Given / When
            let search = CopySearch::new();

            // Then
            assert_empty_search(&search);
            assert_eq!(search.origin(), None);
            assert!(search.all);
        }
    }

    mod search_steps {
        use super::*;

        /// Given history and visible rows, when stepping across an edge, then wrapping alone crosses the grid ends.
        #[test]
        fn steps_preserve_row_edges_and_optional_wrap() {
            // Given
            let grid = history_grid(4, 2, 1);
            for (forward, wrap, start, expected) in [
                (false, false, (0, 0), (0, 0)),
                (false, true, (0, 0), (3, 2)),
                (false, false, (0, 1), (3, 0)),
                (false, false, (2, 1), (1, 1)),
                (true, false, (3, 2), (3, 2)),
                (true, true, (3, 2), (0, 0)),
                (true, false, (3, 0), (0, 1)),
                (true, false, (1, 1), (2, 1)),
            ] {
                let position = Point {
                    x: start.0,
                    y: start.1,
                };
                // When
                let position = if forward {
                    next_search_cell(&grid, position, wrap)
                } else {
                    previous_search_cell(&grid, position, wrap)
                };
                // Then
                assert_eq!(
                    (position.x, position.y),
                    expected,
                    "forward={forward}, wrap={wrap}, start={start:?}"
                );
            }
        }

        /// Given repeated text across history, when jumping in either direction, then the grid edges bound the search.
        #[test]
        fn jumps_wrap_only_when_requested() {
            // Given
            let grid = text_grid(4, b"abxxxxxxabxx");
            let search = text_grid(2, b"ab");
            let mut pattern = CopySearchPattern::new(&search, b"ab", false).unwrap();
            // When / Then
            assert_eq!(pattern.jump(&grid, (2, 2), 2, true, false), None);
            assert_eq!(pattern.jump(&grid, (2, 2), 2, true, true), Some((0, 0)));
            assert_eq!(pattern.jump(&grid, (0, 0), 0, false, false), Some((0, 0)));
            assert_eq!(pattern.jump(&grid, (3, 1), 0, false, false), Some((0, 0)));
        }
    }

    mod search_state {
        use super::*;

        /// Given matches above and inside a scrolled view, when scanning all rows, then only visible cells
        /// carry marks while the count still includes history.
        #[test]
        fn history_matches_count_without_highlighting_offscreen_cells() {
            // Given
            let mut grid = text_grid(4, b"abxxabxxabxx");
            grid.set_history_size(1);
            grid.set_height(2);
            let search = text_grid(2, b"ab");
            let mut pattern = CopySearchPattern::new(&search, b"ab", false).unwrap();
            let mut state = CopySearch::default();

            // When
            state.scan_search_marks(&grid, &mut pattern, false, 0);

            // Then
            assert_eq!(state.counts(), (Some(3), false));
            assert_eq!(
                state
                    .marks
                    .as_deref(),
                Some([1, 1, 0, 0, 2, 2, 0, 0].as_slice())
            );
        }

        /// Given more than 255 matches, when assigning mark identities, then generation wraps to one,
        /// never to the unmarked identity zero.
        #[test]
        fn mark_generation_wraps_without_losing_a_match() {
            // Given
            let grid = text_grid(300, &[b'a'; 300]);
            let search = text_grid(1, b"a");
            let mut pattern = CopySearchPattern::new(&search, b"a", false).unwrap();
            let mut state = CopySearch::default();

            // When
            state.scan_search_marks(&grid, &mut pattern, false, 0);

            // Then
            let marks = state
                .marks
                .as_deref()
                .unwrap();
            assert_eq!(state.count, Some(300));
            assert_eq!((marks[254], marks[255], state.generation), (255, 1, 46));
            assert!(
                marks
                    .iter()
                    .all(|mark| *mark != 0),
                "all matches must stay highlighted"
            );
        }

        /// Given a remembered raw-byte search and marks, when clearing marks, then the search and its
        /// origin remain available for repeat and incremental commands.
        #[test]
        fn clearing_marks_preserves_repeat_search_and_origin() {
            // Given
            let mut state = CopySearch::default();
            state.remember_search(
                BString::from(b"a\xff".as_slice()),
                CopySearchOrJump::SearchDown,
                SearchDirection::Forward,
                true,
            );
            state.set_origin(
                Point {
                    x: 3,
                    y: 4,
                },
                5,
            );
            state.restore_marks(Some(vec![1, 1].into_boxed_slice()));
            (state.count, state.more) = (Some(1), true);

            // When
            state.clear_search_marks();

            // Then
            assert!(!state.has_marks());
            assert_eq!(state.counts(), (None, false));
            assert_eq!(state.text(), Some(b"a\xff".as_bstr()));
            assert_eq!(
                state
                    .last_search()
                    .map(|(_, kind, _)| kind),
                Some(CopySearchOrJump::SearchDown)
            );
            assert_eq!((state.direction(), state.regex()), (SearchDirection::Forward, true));
            assert_eq!(
                state.origin(),
                Some((
                    Point {
                        x: 3,
                        y: 4
                    },
                    5
                ))
            );
        }
    }

    /// Given repeated literal matches, when rescanning the visible rows, then counts and allocation stay intact.
    #[test]
    fn marks_scanning_keeps_counts_and_reuses_visible_storage() {
        // Given
        let grid = text_grid(8, b"ab ab ab");
        let search = text_grid(2, b"ab");
        let mut pattern = CopySearchPattern::new(&search, b"ab", false).unwrap();
        let mut state = CopySearch::default();
        // When / Then
        state.scan_search_marks(&grid, &mut pattern, false, 0);
        assert_eq!((state.count, state.more, state.generation), (Some(3), false, 4));
        assert_eq!(
            state
                .match_at_cursor(&grid, Point::default(), 0)
                .as_deref()
                .map(Vec::as_slice),
            Some(b"ab".as_slice())
        );
        let allocation = state
            .marks
            .as_deref()
            .unwrap()
            .as_ptr();
        state.scan_search_marks(&grid, &mut pattern, true, 0);
        assert_eq!(
            state
                .marks
                .as_deref()
                .unwrap()
                .as_ptr(),
            allocation
        );
        assert_eq!((state.count, state.more, state.generation), (Some(3), false, 4));
        state.clear_search_marks();
        assert!(
            state
                .marks
                .is_none()
        );
        assert_eq!(state.counts(), (None, false));
    }

    /// Given a partial search, when reporting its count, then thresholds are strictly greater than each bound.
    #[test]
    fn partial_search_counts_preserve_strict_thresholds() {
        // Given
        let mut state = CopySearch::default();
        for (matches, expected) in [
            (10, None),
            (11, Some(10)),
            (100, Some(10)),
            (101, Some(100)),
            (1000, Some(100)),
            (1001, Some(1000)),
        ] {
            // When / Then
            state.set_search_count(matches, true);
            assert_eq!(state.counts(), (expected, true));
        }
        state.set_search_count(42, false);
        assert_eq!(state.counts(), (Some(42), false));
    }

    #[test]
    fn incremental_search_restores_origin_only_when_text_changes() {
        let mut grid = history_grid(4, 4, 2);
        write_grid_cell(
            &mut grid,
            0,
            1,
            &Cell {
                character: Utf8Char::from_byte(b'x'),
                ..Cell::default()
            },
        );
        let (_core, mut state) = test_fixtures::backed_state(&grid);
        state
            .cursor_mut()
            .restore_view(
                Point {
                    x: 3,
                    y: 1,
                },
                2,
            );
        state
            .search_mut()
            .clear_origin();
        state
            .search_mut()
            .timed_out = true;
        assert!(!state.prepare_incremental_search(false, false));
        assert_eq!(
            state
                .search()
                .origin(),
            Some((
                Point {
                    x: 3,
                    y: 1
                },
                2
            ))
        );
        assert!(
            !state
                .search()
                .timed_out()
        );
        state
            .cursor_mut()
            .restore_view(
                Point {
                    x: 2,
                    y: 3,
                },
                0,
            );
        assert!(!state.prepare_incremental_search(false, true));
        assert_eq!(
            (
                state
                    .cursor()
                    .position()
                    .x,
                state
                    .cursor()
                    .position()
                    .y,
                state
                    .cursor()
                    .history_offset()
            ),
            (2, 3, 0)
        );
        assert!(state.prepare_incremental_search(true, true));
        assert_eq!(
            (
                state
                    .cursor()
                    .position()
                    .x,
                state
                    .cursor()
                    .position()
                    .y,
                state
                    .cursor()
                    .history_offset()
            ),
            (0, 1, 2)
        );
        assert!(state.prepare_incremental_search(true, false));
        assert_eq!(
            state
                .cursor()
                .position()
                .x,
            1
        );
    }

    #[test]
    fn search_mark_width_stops_at_view_boundary() {
        assert_eq!(window_copy_clip_width(4, 6, 4, 2), 2);
        assert_eq!(window_copy_clip_width(2, 4, 4, 2), 2);
    }

    #[test]
    fn search_character_comparison_preserves_raw_bytes() {
        let maximum = [0x80; Utf8Char::CAPACITY];
        for character in [
            Utf8Char::EMPTY,
            Utf8Char::from_byte(0),
            Utf8Char::from_parts(&[0xff], 1),
            Utf8Char::from_parts(&maximum, 1),
        ] {
            assert!(window_copy_characters_match(&character, &character, false));
        }
        assert!(!window_copy_characters_match(
            &Utf8Char::from_parts(&[0xff], 1),
            &Utf8Char::from_parts(&[0xfe], 1),
            false,
        ));
    }
}
