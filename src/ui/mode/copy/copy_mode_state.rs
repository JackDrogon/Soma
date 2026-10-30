use super::copy_cursor::{CopyCursor, CopyCursorMove, CopyCursorUpdate, CopyMotion, CopyVerticalMove};
use super::copy_jump::CopyJump;
use super::copy_search::CopySearch;
use super::copy_search_pattern::CopySearchPattern;
use super::copy_selection::{CopySelection, LineSelectionUpdate, MouseSelectionStart, VisibleSelection};
use super::grid_text::GridText;
use super::interaction::{CopyLineNumberOverride, CopyRecentreTarget, CopySearchOrJump};
use super::{CopyCursorDrag, CopyLineNumberMode, CopyLineSelection, CopyRecentreState, CopySelectionUnit};
use crate::emulator::GridReader;
use crate::emulator::drawing_context::DrawingContext;
use crate::emulator::grid::{Grid, GridFlags, LineFlags};
use crate::emulator::input::InputParserHandle;
use crate::emulator::input::input_parse_screen;
use crate::emulator::input_borrow::InputBorrow;
use crate::emulator::screen::{Screen, Selection};
use crate::emulator::screen_resources::ScreenResources;
use crate::emulator::screen_write::ScreenWriter;
use crate::emulator::screen_write::WriterTarget;
use crate::format::format_grid_word;
use crate::kernel::cell::{Cell, CellFlags, GRID_DEFAULT_CELL};
use crate::kernel::colour::Colour;
use crate::kernel::geometry::Point;
use crate::kernel::option_choices::ModeKeys;
use crate::mux::options::OptionView;
use crate::runtime::DeadlineDispatchOrder;
use crate::text::utf8::Utf8Char;
use crate::ui::mode::{id::ModeId, state::ModeStateScreen};
use bstr::BString;
use std::rc::Rc;

/// A copy-owned screen, shared read-only while pane output re-enters mode formats.
#[derive(Default)]
pub struct CopyBacking(Rc<Screen>);

impl CopyBacking {
    /// Retains the same screen across a render without borrowing mode state.
    pub(super) fn snapshot(&self) -> Rc<Screen> {
        Rc::clone(&self.0)
    }
}

impl std::ops::Deref for CopyBacking {
    type Target = Screen;

    fn deref(&self) -> &Screen {
        &self.0
    }
}

impl std::ops::DerefMut for CopyBacking {
    fn deref_mut(&mut self) -> &mut Screen {
        // Resize, refresh and parser writes cannot run inside a pane render callback.
        Rc::get_mut(&mut self.0).expect("copy backing mutation overlaps pane rendering")
    }
}

/// One copy/view instance's owned display, backing content and interaction state.
/// Mirrors `struct window_copy_mode_data`, composing cursor, selection, jump and search roles.
/// The display slot is temporarily empty while a writer owns it; display access requires its return.
/// Instance teardown cancels deadlines before freeing resources, even if an `Rc` keeps this allocation alive.
pub struct CopyModeState {
    /// Mode display, temporarily transferred to a writer through `ModeStateScreen`.
    screen: Option<Box<Screen>>,
    backing: CopyBacking,
    /// Zero until the first view-output line, then one; controls insertion of separating newlines.
    backing_written: i32,
    /// View-mode parser handle; copy mode has no paneless output parser.
    ictx: Option<InputParserHandle>,
    /// Source scroll counters captured after a successful refresh for incremental backing synchronization.
    sync_added: u32,
    sync_collected: u32,
    sync_generation: u32,
    viewmode: bool,
    cursor: CopyCursor,
    selection: CopySelection,
    modekeys: ModeKeys,
    scroll_exit: bool,
    hide_position: bool,
    line_numbers: CopyLineNumberOverride,
    recentre_state: CopyRecentreState,
    recentre_line: u32,
    jump: CopyJumpState,
    search: CopySearch,
    drag_deadline_order: Option<DeadlineDispatchOrder>,
    refresh_deadline_order: Option<DeadlineDispatchOrder>,
    refresh_active: bool,
}

/// The mode-owned character target, repeat kind and exchangeable absolute backing-grid mark.
/// Mirrors the jump and mark fields of `struct window_copy_mode_data`; a saved jump requires a target.
#[derive(Default)]
pub struct CopyJumpState {
    kind: CopySearchOrJump,
    target: Option<Box<Utf8Char>>,
    mark: Point,
    show_mark: bool,
}

impl CopyJumpState {
    /// Replace the saved character without reallocating an existing target slot.
    /// The mode retains the target until teardown; this does not change the repeat kind or move the cursor.
    pub(super) fn set_target(&mut self, character: Utf8Char) {
        // Repeated jumps overwrite the same owned slot.
        match &mut self.target {
            Some(target) => **target = character,
            None => self.target = Some(Box::new(character)),
        }
    }

    /// Save a jump kind and its owned character before any repeated movement is attempted.
    pub fn start(&mut self, jump: CopyJump, character: Utf8Char) {
        self.kind = jump.into();
        self.set_target(character);
    }

    /// Borrow the saved character after `start` or `set_target` has initialized it.
    /// Panics if no target is installed, including after resource teardown.
    pub fn target(&self) -> &Utf8Char {
        self.target
            .as_deref()
            .expect("saved jump has a target")
    }

    /// Release the target allocation during teardown without altering the saved kind.
    pub(super) fn clear_target(&mut self) {
        self.target = None;
    }

    /// Initialize the absolute mark without displaying it when the mode is first entered.
    pub(crate) fn initialize_mark(&mut self, position: Point) {
        self.mark = position;
        self.show_mark = false;
    }

    /// Save an absolute backing-grid mark and make it eligible for rendering.
    /// State portion of `window_copy_cmd_set_mark()`; the caller requests the repaint.
    pub(super) fn set_mark(&mut self, position: Point) {
        self.mark = position;
        self.show_mark = true;
    }

    /// Make the mark visible and swap it with the caller's absolute cursor, returning the previous mark.
    /// State portion of `window_copy_jump_to_mark()`; viewport repositioning remains the caller's work.
    pub(super) fn exchange_mark(&mut self, position: Point) -> Point {
        self.show_mark = true;
        std::mem::replace(&mut self.mark, position)
    }

    /// Saved mark in absolute backing-grid cells, meaningful even while its highlight is hidden.
    pub(super) fn mark(&self) -> Point {
        self.mark
    }

    /// Whether rendering should highlight the saved mark in the current viewport.
    pub(super) fn mark_visible(&self) -> bool {
        self.show_mark
    }

    /// Resolve a repeat direction without modifying the saved jump or character.
    /// Returns `None` when the saved kind is off or a search; `reverse` only reverses the returned jump.
    /// State portion of `window_copy_cmd_jump_again()` and `window_copy_cmd_jump_reverse()`.
    pub fn repeat(&self, reverse: bool) -> Option<CopyJump> {
        let jump = match self.kind {
            CopySearchOrJump::JumpForward => CopyJump::Forward,
            CopySearchOrJump::JumpBackward => CopyJump::Backward,
            CopySearchOrJump::JumpToForward => CopyJump::ToForward,
            CopySearchOrJump::JumpToBackward => CopyJump::ToBackward,
            CopySearchOrJump::Off | CopySearchOrJump::SearchUp | CopySearchOrJump::SearchDown => return None,
        };
        Some(if reverse { jump.reversed() } else { jump })
    }

    /// Find a character jump from valid absolute grid coordinates without mutating mode state.
    /// Scans through wrapped rows of the logical line; `None` means no target was found.
    /// To-jumps skip the adjacent cell before scanning and then stop beside the match; `one_more`
    /// permits the Emacs endpoint after a backward match. Port of `window_copy_cursor_jump()`,
    /// `window_copy_cursor_jump_back()`, `window_copy_cursor_jump_to()` and `window_copy_cursor_jump_to_back()`.
    pub(super) fn position(
        &self,
        grid: &Grid,
        cursor: Point,
        target: &Utf8Char,
        jump: CopyJump,
        one_more: bool,
    ) -> Option<(u32, u32)> {
        let row = cursor.y;
        let mut reader = GridReader::new(grid, cursor.x, row);
        let found = match jump {
            CopyJump::Forward | CopyJump::ToForward => {
                let offset = if jump == CopyJump::ToForward { 2 } else { 1 };
                reader = GridReader::new(grid, cursor.x + offset, row);
                reader.cursor_jump(target)
            }
            CopyJump::Backward | CopyJump::ToBackward => {
                reader.cursor_left(false);
                if jump == CopyJump::ToBackward {
                    reader.cursor_left(false);
                }
                reader.cursor_jump_back(target)
            }
        };
        if !found {
            return None;
        }
        match jump {
            CopyJump::ToForward => reader.cursor_left(true),
            CopyJump::ToBackward => reader.cursor_right(true, false, one_more),
            CopyJump::Forward | CopyJump::Backward => {}
        }
        Some(reader.cursor())
    }
}

impl Default for CopyModeState {
    /// Allocate empty screen/backing holders and inert interaction state without parser or deadline orders.
    /// Live mode initialization must supply screen dimensions, backing content and deadline orders separately.
    fn default() -> Self {
        Self {
            screen: Some(Box::default()),
            backing: CopyBacking::default(),
            backing_written: 0,
            ictx: None,
            sync_added: 0,
            sync_collected: 0,
            sync_generation: 0,
            viewmode: false,
            cursor: CopyCursor::default(),
            selection: CopySelection::default(),
            modekeys: ModeKeys::Emacs,
            scroll_exit: false,
            hide_position: false,
            line_numbers: CopyLineNumberOverride::default(),
            recentre_state: CopyRecentreState::default(),
            recentre_line: 0,
            jump: CopyJumpState::default(),
            search: CopySearch::default(),
            drag_deadline_order: None,
            refresh_deadline_order: None,
            refresh_active: false,
        }
    }
}

impl ModeStateScreen for CopyModeState {
    /// Project the resident display for a read callback; the display must not currently be with a writer.
    fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        read(self.screen())
    }

    /// Expose the owned display slot for the mode writer's transfer-and-return protocol.
    /// While the callback has taken the screen, ordinary display access is invalid until it is restored.
    fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
        access(&mut self.screen)
    }
}

impl CopyModeState {
    /// Installs the display and deadline orders with the common copy/view-mode search defaults.
    /// Takes ownership of `screen`; orders are drag then refresh and should be independently allocated.
    /// Backing/parser initialization follows in the mode-specific initializer; configured line numbers
    /// are enabled initially. State construction from `window_copy_common_init()`.
    pub(crate) fn new(
        screen: Screen,
        modekeys: ModeKeys,
        orders: [DeadlineDispatchOrder; 2],
        viewmode: bool,
    ) -> Self {
        let mut state = Self {
            modekeys,
            drag_deadline_order: Some(orders[0]),
            refresh_deadline_order: Some(orders[1]),
            search: CopySearch::new(),
            viewmode,
            line_numbers: CopyLineNumberOverride::Configured,
            ..Self::default()
        };
        // Reuse Default's screen allocation rather than allocating a second box in the struct update.
        *state.screen_mut() = screen;
        state
    }

    /// The first visible backing row and total history used by copy-mode scrollbars.
    /// Requires a history offset within the backing's history size; does not mutate state.
    /// State portion of `window_copy_get_current_offset()`.
    pub fn current_offset(&self) -> (u32, u32) {
        let history_size = self
            .backing
            .grid()
            .history_size();
        (history_size - self.history_offset(), history_size)
    }

    /// Map an absolute backing cursor into the initial viewport and initialize a hidden mark there.
    /// `visible_column` already includes any line-number gutter; `grid` is the newly cloned backing.
    /// Cursor-initialization portion of `window_copy_init()`.
    pub fn initialize_copy_cursor(
        &mut self,
        grid: &Grid,
        (column, absolute_row): (u32, u32),
        visible_column: u32,
    ) {
        self.cursor_mut()
            .position_mut()
            .x = column;
        if absolute_row < grid.history_size() {
            self.cursor_mut()
                .position_mut()
                .y = 0;
            self.scroll_to_offset(grid.history_size() - absolute_row);
        } else {
            self.cursor_mut()
                .position_mut()
                .y = absolute_row - grid.history_size();
            self.scroll_to_offset(0);
        }
        let cursor = Point {
            x: visible_column,
            y: self
                .position()
                .y,
        };
        self.screen_mut()
            .set_cursor(cursor);
        self.jump_mut()
            .initialize_mark(Point {
                x: column,
                y: absolute_row,
            });
    }

    /// Resize the display and reflow the owned backing while preserving the cursor's logical position.
    /// Captures wrapped coordinates before reflow, then recomputes history offset from the new grid.
    /// Selection/search invalidation and repaint follow in the caller. Port of `window_copy_resize()`.
    pub(super) fn resize_backing(&mut self, width: u32, height: u32) {
        self.screen_mut()
            .resize(width, height, false);
        let absolute_row = self
            .backing()
            .grid()
            .history_size()
            + self
                .position()
                .y;
        self.scroll_to_offset(
            self.history_offset()
                .min(absolute_row),
        );
        let mut cursor = (
            self.position()
                .x,
            absolute_row - self.history_offset(),
        );
        let grid = self
            .backing()
            .grid();
        let wrapped = if grid.width() != width {
            Some(grid.wrap_position(cursor.0, cursor.1))
        } else {
            None
        };
        self.backing_mut()
            .resize_cursor(width, height, true, false, false);
        if let Some((x, y)) = wrapped {
            cursor = self
                .backing()
                .grid()
                .unwrap_position(x, y);
        }
        self.cursor_mut()
            .position_mut()
            .x = cursor.0;
        let history_size = self
            .backing()
            .grid()
            .history_size();
        if cursor.1 < history_size {
            self.cursor_mut()
                .position_mut()
                .y = 0;
            self.scroll_to_offset(history_size - cursor.1);
        } else {
            self.cursor_mut()
                .position_mut()
                .y = cursor.1 - history_size;
            self.scroll_to_offset(0);
        }
    }

    /// Clear timeout and establish an incremental origin, or restore its viewport when search text changes.
    /// Returns whether the origin was restored; its cursor is clamped under Vi/Emacs rules.
    /// The caller maps this model change to the command's repaint policy.
    /// State portion of the `window_copy_cmd_search_forward_incremental()` and backward handlers.
    pub fn prepare_incremental_search(&mut self, changed: bool, vi_mode: bool) -> bool {
        self.search_mut()
            .set_timed_out(false);
        let Some((position, offset)) = self
            .search()
            .origin()
        else {
            let position = self.position();
            let offset = self.history_offset();
            self.search_mut()
                .set_origin(position, offset);
            return false;
        };
        if !changed {
            return false;
        }
        self.cursor_mut()
            .restore_view(position, offset);
        let grid = self
            .backing()
            .grid();
        let row = self.visible_row(grid, position.y);
        let column = self.cursor_limit(grid, row, false, vi_mode);
        self.cursor_mut()
            .position_mut()
            .x = column;
        true
    }

    /// Split backing/search borrows and scan highlights at the current history offset without output.
    /// Pattern lifetime must cover the scan; visible-only rescans preserve previously reported counts.
    pub fn scan_backing_search_marks(&mut self, pattern: &mut CopySearchPattern<'_>, visible_only: bool) {
        let offset = self.history_offset();
        let (backing, search) = self.search_parts();
        search.scan_search_marks(backing.grid(), pattern, visible_only, offset);
    }

    /// Compute the viewport redraw interval spanning the previous/current cursor rows.
    /// Return `(first_row, row_count)` without mutation; word updates request a full repaint separately.
    /// Range portion of `window_copy_redraw_selection()`.
    pub fn selection_redraw_rows(&self, old_y: u32) -> (u32, u32) {
        let start = old_y.min(
            self.position()
                .y,
        );
        let end = old_y.max(
            self.position()
                .y,
        );
        (start, end - start + 1)
    }

    /// Extract selected backing cells, or a marked search match when no selection is active.
    /// Requires endpoints and cursor to refer to this backing grid; rectangles use the fixed endpoint's column.
    /// Vi includes the final cell while Emacs excludes it; wrapped full rows omit line separators.
    /// Return `None` for absent/byte-empty extraction before final newline stripping, which may yield `Some([])`.
    /// Does not mutate state or perform output. Port of `window_copy_get_selection()`.
    ///
    /// # Panics
    /// Panics if the display is still detached with a writer rather than resident in mode state.
    pub fn selection_bytes(&self, grid: &Grid, keys: ModeKeys) -> Option<Vec<u8>> {
        // Step 1: use a marked match only when neither character nor whole-line selection exists.
        if self
            .screen()
            .selection()
            .is_none()
            && self
                .selection()
                .mode()
                .line
                == CopyLineSelection::None
        {
            return self
                .search_match_at_cursor(grid)
                .map(Vec::from);
        }
        // Step 2: order absolute endpoints before choosing rectangular or key-mode column bounds.
        let selection = self.selection();
        let start = selection.start();
        let end = selection.end();
        let (start, end) = if (end.y, end.x) < (start.y, start.x) {
            (end, start)
        } else {
            (start, end)
        };
        let (start_x, start_y, mut end_x, end_y) = (start.x, start.y, end.x, end.y);
        let (last_line_length, wrapped) = GridText::new(grid).copy_line_length(end_y);
        end_x = end_x.min(last_line_length);
        let (first_start, other_start, last_end, other_end) = self.selection_column_bounds(keys, start_x, end_x);
        // Step 3: append rows without wrapped separators, reserving cells but allowing multibyte growth.
        let columns = if start_y == end_y {
            last_end.saturating_sub(first_start)
        } else {
            other_end - other_start
        };
        let rows = (end_y - start_y + 1) as usize;
        let mut bytes = Vec::with_capacity(rows * (columns as usize + 1));
        for row in start_y..=end_y {
            GridText::new(grid).append_selected_line(
                &mut bytes,
                row,
                if row == start_y { first_start } else { other_start },
                if row == end_y { last_end } else { other_end },
            );
        }
        // Step 4: preserve the distinction between absent bytes and a present, stripped newline.
        if bytes.is_empty() {
            return None;
        }
        if (keys == ModeKeys::Emacs || last_end <= last_line_length)
            && (!wrapped || last_end != last_line_length)
        {
            bytes.pop();
        }
        // A selection consisting only of the stripped newline is still a present, empty buffer.
        Some(bytes)
    }

    /// Resolve first/remaining row starts and last/remaining row exclusive ends for selection extraction.
    /// Ordered character endpoints are already clamped to text; rectangles instead use the fixed column
    /// and cursor side, including the cursor cell only for Vi. Column phase of `window_copy_get_selection()`.
    ///
    /// # Panics
    /// Panics for nonrectangular extraction while the display is detached with a writer.
    fn selection_column_bounds(&self, keys: ModeKeys, start_x: u32, end_x: u32) -> (u32, u32, u32, u32) {
        let selection = self.selection();
        let cursor = self.position();
        if selection
            .mode()
            .rectangle
        {
            let fixed_x = if selection
                .mode()
                .dragging
                == CopyCursorDrag::EndSelection
            {
                selection
                    .start()
                    .x
            } else {
                selection
                    .end()
                    .x
            };
            if fixed_x < cursor.x {
                let end = if keys == ModeKeys::Emacs {
                    cursor.x
                } else {
                    cursor.x + 1
                };
                (fixed_x, fixed_x, end, end)
            } else {
                (cursor.x, cursor.x, fixed_x + 1, fixed_x + 1)
            }
        } else {
            let end = if keys == ModeKeys::Emacs { end_x } else { end_x + 1 };
            (
                start_x,
                0,
                end,
                self.screen()
                    .grid()
                    .width(),
            )
        }
    }

    /// Exclusive absolute range of shell output around the cursor, or all backing text for `all`.
    /// Requires an initialized backing grid; absent shell-output markers yield `None`.
    pub fn output_range(&self, all: bool) -> Option<(Point, Point)> {
        let grid = self
            .backing()
            .grid();
        if all {
            let y = grid.history_size() + grid.height() - 1;
            return Some((
                Point::default(),
                Point {
                    x: grid
                        .line(y)
                        .used_cell_count(),
                    y,
                },
            ));
        }
        let cursor = self.position();
        let y = grid.history_size() + cursor.y - self.history_offset();
        GridReader::new(grid, cursor.x, y).output_range()
    }

    /// Own the output range's raw bytes, preserving wrapped spaces and excluding prompt text.
    /// `None` denotes a missing or empty range; extraction does not change selection or the viewport.
    pub fn output_bytes(&self, all: bool) -> Option<Vec<u8>> {
        let (start, end) = self.output_range(all)?;
        GridText::new(
            self.backing()
                .grid(),
        )
        .range_bytes(start, end)
    }

    /// Decide whether scrolling left the cursor beyond the new row's usable preferred-column endpoint.
    /// Requires a backing-consistent viewport; an active rectangular screen selection suppresses correction.
    fn scroll_requires_line_end(&self, grid: &Grid) -> bool {
        if self
            .screen()
            .selection()
            .is_some()
            && self
                .selection()
                .mode()
                .rectangle
        {
            return false;
        }
        let line_length = grid.line_length(
            self.visible_row(
                grid,
                self.position()
                    .y,
            ),
        );
        self.position()
            .x
            >= self
                .cursor()
                .desired_column()
                .1
            && self
                .position()
                .x
                != line_length
            || self
                .position()
                .x
                > line_length
    }

    /// Apply a signed scrollbar delta, restore the preferred column and stop cursor-linked selection dragging.
    /// Positive deltas select older history; limits clamp the viewport and shift the cursor at history edges.
    /// Returns whether the caller must apply line-end correction; does not draw. State portion of `window_copy_scroll1()`.
    pub fn scrollbar_scroll(&mut self, delta: i32) -> bool {
        self.restore_scroll_column();
        let (history_size, height) = {
            let grid = self
                .backing()
                .grid();
            (grid.history_size(), grid.height())
        };
        let count = delta.unsigned_abs();
        if delta >= 0 {
            if count > history_size - self.history_offset() {
                self.scroll_to_offset(history_size);
                self.cursor_mut()
                    .position_mut()
                    .y = self
                    .position()
                    .y
                    .saturating_sub(count);
            } else {
                self.scroll_to_offset(self.history_offset() + count);
            }
        } else if self.history_offset() < count {
            self.scroll_to_offset(0);
            // A trimmed backing grid can have no visible rows, leaving cy at u32::MAX.
            self.cursor_mut()
                .position_mut()
                .y = if count
                >= height.wrapping_sub(
                    self.position()
                        .y,
                ) {
                height.wrapping_sub(1)
            } else {
                self.position()
                    .y
                    + count
            };
        } else {
            self.scroll_to_offset(self.history_offset() - count);
        }
        self.selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::None;
        self.scroll_requires_line_end(
            self.backing()
                .grid(),
        )
    }

    /// Plan viewport scrolling that places the current absolute cursor on `row` without moving state.
    /// Returns `(delete_lines, count)`, or `None` if already there or insufficient history exists in that direction.
    /// State portion of `window_copy_cmd_scroll_to()`.
    pub fn scroll_to_row(&self, grid: &Grid, row: u32) -> Option<(bool, u32)> {
        if self
            .position()
            .y
            > row
        {
            let count = self
                .position()
                .y
                - row;
            (self.history_offset() >= count).then_some((true, count))
        } else if self
            .position()
            .y
            < row
        {
            let count = row
                - self
                    .position()
                    .y;
            (grid.history_size() - self.history_offset() >= count).then_some((false, count))
        } else {
            None
        }
    }

    /// Clamp the current offset to backing history and capture its absolute top row before refresh.
    /// The returned row is later interpreted against the refreshed backing; does not draw or update selection.
    /// State portion of `window_copy_do_refresh()`.
    pub fn refresh_top(&mut self) -> u32 {
        let history_size = self
            .backing()
            .grid()
            .history_size();
        self.scroll_to_offset(
            self.history_offset()
                .min(history_size),
        );
        history_size - self.history_offset()
    }

    /// Reposition the viewport after backing refresh using the previously captured absolute top row.
    /// Following output moves to the live bottom and key-mode line end; otherwise preserves `top` when possible
    /// or clamps to oldest history. Requires positive display height; redraw/invalidation happens afterward.
    /// State portion of `window_copy_do_refresh()`.
    pub fn restore_after_refresh(&mut self, top: u32, follow: bool, vi_mode: bool) {
        let history_size = self
            .backing()
            .grid()
            .history_size();
        if follow {
            self.cursor_mut()
                .position_mut()
                .y = self
                .screen()
                .grid()
                .height()
                - 1;
            self.cursor_mut()
                .position_mut()
                .x = self.cursor_limit(
                self.backing()
                    .grid(),
                history_size
                    + self
                        .position()
                        .y,
                false,
                vi_mode,
            );
            self.scroll_to_offset(0);
        } else if top <= history_size {
            self.scroll_to_offset(history_size - top);
        } else {
            self.cursor_mut()
                .position_mut()
                .y = 0;
            self.scroll_to_offset(history_size);
        }
    }

    /// Determine whether refresh should follow new output: live viewport and cursor on its final row.
    /// Requires positive display height and does not mutate state. Policy used by `window_copy_do_refresh()`.
    pub fn refresh_follows_output(&self) -> bool {
        self.history_offset() == 0
            && self
                .position()
                .y
                == self
                    .screen()
                    .grid()
                    .height()
                    - 1
    }

    /// Decide whether unseen output can refresh without disturbing a selection or cursor-linked drag.
    /// Returns `Some(follow_output)` only for unseen changes with neither; `None` defers refresh without mutation.
    /// State policy from `window_copy_refresh_timer()`.
    pub fn auto_refresh(&self, unseen_changes: bool) -> Option<bool> {
        if unseen_changes
            && self
                .screen()
                .selection()
                .is_none()
            && self
                .selection()
                .mode()
                .dragging
                == CopyCursorDrag::None
        {
            Some(self.refresh_follows_output())
        } else {
            None
        }
    }

    /// Scroll one full or half page after restoring the preferred column, clamping at either history edge.
    /// Full pages retain two overlapping rows; displays of at most two rows move by one.
    /// Returns whether line-end correction is needed; selection and drawing remain the caller's work.
    /// State portions of `window_copy_pageup1()` and `window_copy_pagedown1()`.
    pub fn page_scroll(&mut self, upward: bool, half_page: bool) -> bool {
        self.restore_scroll_column();
        let (history_size, backing_height) = {
            let grid = self
                .backing()
                .grid();
            (grid.history_size(), grid.height())
        };
        let height = self
            .screen()
            .grid()
            .height();
        let count = if height <= 2 {
            1
        } else if half_page {
            height / 2
        } else {
            height - 2
        };
        if upward {
            if count > history_size - self.history_offset() {
                self.scroll_to_offset(history_size);
                self.cursor_mut()
                    .position_mut()
                    .y = self
                    .position()
                    .y
                    .saturating_sub(count);
            } else {
                self.scroll_to_offset(self.history_offset() + count);
            }
        } else if self.history_offset() < count {
            self.scroll_to_offset(0);
            self.cursor_mut()
                .position_mut()
                .y = if self
                .position()
                .y
                + count
                >= backing_height
            {
                // Copy-mode -s can trim every blank visible line from the backing grid.
                backing_height.wrapping_sub(1)
            } else {
                self.position()
                    .y
                    + count
            };
        } else {
            self.scroll_to_offset(self.history_offset() - count);
        }
        self.scroll_requires_line_end(
            self.backing()
                .grid(),
        )
    }

    /// Change the history offset by an available row count without moving the cursor or rendering.
    /// `delete_lines` scrolls toward live output; otherwise an oversized count beyond total history returns
    /// zero unchanged, and permitted counts clamp to remaining history. Returns the count actually applied.
    /// State portions of `window_copy_scroll_up()` and `window_copy_scroll_down()`.
    pub fn scroll_lines(&mut self, delete_lines: bool, count: u32) -> u32 {
        let grid = self
            .backing()
            .grid();
        let count = if delete_lines {
            count.min(self.history_offset())
        } else {
            if count > grid.history_size() {
                return 0;
            }
            count.min(grid.history_size() - self.history_offset())
        };
        if delete_lines {
            self.scroll_to_offset(self.history_offset() - count);
        } else {
            self.scroll_to_offset(self.history_offset() + count);
        }
        count
    }

    /// Borrow the resident mode display; panics while a writer has taken its screen slot.
    pub fn screen(&self) -> &Screen {
        self.screen
            .as_deref()
            .expect("mode screen is with its writer")
    }
    /// Mutably borrow the resident display; panics while a writer has taken its screen slot.
    /// This borrow must end before callbacks that need the display or reenter mode dispatch.
    pub fn screen_mut(&mut self) -> &mut Screen {
        self.screen
            .as_deref_mut()
            .expect("mode screen is with its writer")
    }
    /// Borrow the owned source-text snapshot, independent of the temporarily detached display.
    pub fn backing(&self) -> &CopyBacking {
        &self.backing
    }
    /// Shares the same backing screen without retaining a state borrow; release before any backing write.
    pub(crate) fn backing_screen(&self) -> Rc<Screen> {
        self.backing
            .snapshot()
    }
    /// Borrow backing ownership for synchronization; outstanding read snapshots prevent mutable grid access.
    pub(crate) fn backing_mut(&mut self) -> &mut CopyBacking {
        &mut self.backing
    }
    /// Install a newly cloned source snapshot, releasing the previous owner at this call.
    pub fn replace_backing(&mut self, backing: CopyBacking) {
        self.backing = backing;
    }
    /// Borrow remembered search text, match indexes and visible highlight marks.
    pub fn search(&self) -> &CopySearch {
        &self.search
    }
    /// Key mode captured for state-only selection and bracket rules at initialization.
    pub fn mode_keys(&self) -> ModeKeys {
        self.modekeys
    }
    /// Borrow search state for a synchronous update; release before mode-reentrant work.
    pub fn search_mut(&mut self) -> &mut CopySearch {
        &mut self.search
    }
    /// Split rendering access into the resident mutable display and read-only backing/search state.
    /// The display must have returned from any writer; callers must release these borrows before reentry.
    pub(super) fn render_parts(&mut self) -> (&mut Screen, &CopyBacking, &CopySearch) {
        (
            self.screen
                .as_deref_mut()
                .expect("mode screen is with its writer"),
            &self.backing,
            &self.search,
        )
    }
    /// Split read-only source text from mutable search indexes so mark scans need no backing clone.
    pub(super) fn search_parts(&mut self) -> (&CopyBacking, &mut CopySearch) {
        (&self.backing, &mut self.search)
    }
    /// Whether this instance receives view-mode output rather than copying a pane's live screen.
    pub fn is_view_mode(&self) -> bool {
        self.viewmode
    }
    /// Whether automatic refresh is enabled; this is not a test for an armed deadline.
    pub fn refresh_pending(&self) -> bool {
        self.refresh_active
    }
    /// Enable automatic refresh; the caller separately arms its instance deadline.
    pub fn start_refresh(&mut self) {
        self.refresh_active = true;
    }
    /// Disable automatic refresh before the caller disarms its instance deadline.
    pub fn finish_refresh(&mut self) {
        self.refresh_active = false;
    }
    /// Mode-local numbering override; `Default` defers to the live window option.
    pub fn line_numbers(&self) -> CopyLineNumberOverride {
        self.line_numbers
    }
    /// Change the local numbering override without repainting; the caller invalidates dependent drawing.
    pub fn set_line_numbers(&mut self, mode: CopyLineNumberOverride) {
        self.line_numbers = mode;
    }
    /// Whether the top-row copy-position indicator is suppressed.
    pub fn hides_position(&self) -> bool {
        self.hide_position
    }
    /// Change indicator visibility without repainting the top row.
    pub fn set_hide_position(&mut self, hide: bool) {
        self.hide_position = hide;
    }
    /// Installs the view initializer's parser; requires its newly created, empty parser slot.
    ///
    /// # Panics
    /// Does not panic.
    pub(crate) fn install_input_parser(&mut self, parser: InputParserHandle) {
        self.ictx = Some(parser);
    }
    /// Whether eligible downward scrolling cancels the mode upon reaching live output without selection.
    pub fn scroll_exit(&self) -> bool {
        self.scroll_exit
    }
    /// Change cancellation policy for subsequent scrolling without moving the viewport.
    pub fn set_scroll_exit(&mut self, exit: bool) {
        self.scroll_exit = exit;
    }
    /// Save the next recenter placement and the absolute backing row to which that cycle belongs.
    pub fn set_recentre(&mut self, state: CopyRecentreState, line: u32) {
        self.recentre_state = state;
        self.recentre_line = line;
    }
    /// Read the drag deadline's dispatch order, or `None` before live mode initialization.
    pub fn drag_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.drag_deadline_order
    }
    /// Read the refresh deadline's dispatch order, or `None` before live mode initialization.
    pub fn refresh_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.refresh_deadline_order
    }

    /// Release marks and jump target, then parser, saved search text, backing and resident display in that order.
    /// The caller must cancel the instance's deadlines first and ensure its display is not with a writer;
    /// the retained state is no longer usable after teardown. Resource portion of `window_copy_free()`.
    ///
    /// # Panics
    /// Panics if its parser is being dispatched or its display is still borrowed by a writer.
    pub(super) fn clear_resources(&mut self, input: crate::emulator::input_borrow::InputBorrow<'_>) {
        // Step 1: release search marks and jump state before the parser, preserving the free boundary.
        self.search
            .clear_search_marks();
        self.jump
            .clear_target();
        // Step 2: retire the parser before freeing the backing and resident display.
        if let Some(parser) = self
            .ictx
            .take()
        {
            parser.release(input);
        }
        self.search
            .replace_text(None);
        self.backing
            .free();
        self.screen_mut()
            .free();
    }

    /// Appends paneless view output, then adjusts the view for any trimmed history.
    /// Requires initialized view backing, a registered parser when `parse` is true, and this instance's ID.
    /// Inserts a newline before every line after the first, then parses escape sequences or writes literal
    /// cells. Returns old backing cursor row, new history size and new cursor row for later viewport/redraw work.
    /// Parser TTY callbacks are suppressed to avoid reentry while state is borrowed. Port of `window_copy_vadd()`.
    pub(crate) fn append_view_line(
        &mut self,
        input: InputBorrow<'_>,
        id: ModeId,
        message: &[u8],
        parse: bool,
    ) -> (u32, u32, u32) {
        let backing: &mut Screen = &mut self.backing;
        let old_history_size = backing
            .grid()
            .history_size();
        let old_cursor_y = backing.cursor_y();
        {
            let mut writer = ScreenWriter::start(input.writer(), &mut *backing);
            if self.backing_written != 0 {
                writer.carriage_return();
                writer.linefeed(false, Colour::Default);
            } else {
                self.backing_written = 1;
            }
            writer.finish();
        }
        // This paneless parser has no palette or client owner. Its initializer only clears TTY routes,
        // so these backing writes cannot re-enter the borrowed mode state.
        if parse {
            let owner = self
                .ictx
                .as_ref()
                .expect("view mode has no input parser")
                .owner();
            input
                .emulator()
                .with_input_parser(owner, |parser| {
                    input_parse_screen(
                        input,
                        parser,
                        &mut *backing,
                        Some(window_copy_init_ctx_cb),
                        WriterTarget::Mode(id.pane(), id.instance()),
                        message,
                    );
                })
                .expect("view parser is registered");
        } else {
            let mut writer = ScreenWriter::start(input.writer(), &mut *backing);
            writer.nputs_bytes(0, &GRID_DEFAULT_CELL, message);
            writer.finish();
        }
        // Parsed output may trim history past its old size while the view is open.
        let history_size = backing
            .grid()
            .history_size();
        let cursor_y = backing.cursor_y();
        let offset = self
            .history_offset()
            .wrapping_add(history_size.wrapping_sub(old_history_size));
        self.scroll_to_offset(offset);
        (old_cursor_y, history_size, cursor_y)
    }

    /// Copies the source grid, preserving the cursor mapping through trimming and reflow.
    /// Uses the resident display dimensions as the resize hint and does not mutate the source or this state.
    /// `trim` removes only unused trailing live rows; `track_cursor` remaps the returned absolute cursor through
    /// width reflow. Returns independently owned backing plus its captured cursor. Port of `window_copy_clone_screen()`.
    pub fn clone_backing(
        &self,
        resources: ScreenResources,
        source: &Screen,
        trim: bool,
        track_cursor: bool,
    ) -> (CopyBacking, (u32, u32)) {
        let source_grid = source.grid();
        let hint = self
            .screen()
            .grid();
        let mut rows = source_grid.history_size() + source_grid.height();
        if trim {
            while rows > source_grid.history_size() + 1 {
                let Some(line) = source_grid.peek_line(rows - 1) else {
                    break;
                };
                if line.used_cell_count() != 0 {
                    break;
                }
                rows -= 1;
            }
        }
        let mut destination = CopyBacking::default();
        destination.init(resources, source_grid.width(), rows, source_grid.history_limit());
        let height = rows - source_grid.history_size();
        {
            let grid = destination.grid_mut();
            grid.insert_grid_flags(GridFlags::HISTORY);
            grid.duplicate_lines(0, source_grid, 0, rows);
            grid.set_height(height);
            grid.set_history_size(source_grid.history_size());
            grid.set_history_scrolled(source_grid.history_scrolled());
        }
        if height > 0 && source.cursor_y() >= height {
            destination.set_cursor(Point {
                x: 0,
                y: height - 1,
            });
        } else {
            destination.set_cursor(source.cursor());
        }
        let position = destination.cursor();
        let mut cursor = (position.x, source_grid.history_size() + position.y);
        let wrapped = if track_cursor && hint.width() != source_grid.width() {
            Some(
                destination
                    .grid()
                    .wrap_position(cursor.0, cursor.1),
            )
        } else {
            None
        };
        destination.resize_cursor(hint.width(), hint.height(), true, false, false);
        if let Some((x, y)) = wrapped {
            cursor = destination
                .grid()
                .unwrap_position(x, y);
        }
        (destination, cursor)
    }

    /// Borrow viewport coordinates, history offset and the preferred vertical-motion column.
    pub(crate) fn cursor(&self) -> &CopyCursor {
        &self.cursor
    }

    /// Borrow cursor state; the caller maintains backing consistency and synchronizes selection/drawing.
    pub fn cursor_mut(&mut self) -> &mut CopyCursor {
        &mut self.cursor
    }

    /// Restore the preferred cursor column against owned backing before page or scrollbar scrolling.
    /// The viewport must be backing-consistent; the caller handles the post-scroll line-end correction.
    pub(crate) fn restore_scroll_column(&mut self) {
        self.cursor
            .restore_column(
                self.backing
                    .grid(),
            );
    }

    /// Cursor cell relative to the viewport, allowing the after-row column used by Emacs selection.
    pub fn position(&self) -> Point {
        self.cursor
            .position()
    }
    /// Rows scrolled back from live output; subtract from history size to locate the visible top row.
    pub fn history_offset(&self) -> u32 {
        self.cursor
            .history_offset()
    }

    /// Set rows scrolled back from live output without moving, validating or redrawing the cursor.
    /// The caller establishes backing consistency and performs dependent selection/search work.
    pub(super) fn scroll_to_offset(&mut self, offset: u32) {
        self.cursor
            .scroll_to_offset(offset);
    }

    /// Borrow absolute selection endpoints and the cursor-linked dragging/unit policy.
    pub fn selection(&self) -> &CopySelection {
        &self.selection
    }
    /// Borrow selection state; screen projection and redraw remain the caller's responsibility.
    pub fn selection_mut(&mut self) -> &mut CopySelection {
        &mut self.selection
    }

    /// Synchronize the cursor-linked absolute endpoint and project selection into the resident display.
    /// `no_reset` preserves unit anchors; entirely offscreen endpoints on the same side hide the selection
    /// and return `None`. Requires a resident display and backing-consistent viewport.
    /// State portion of `window_copy_update_selection_view()`.
    pub(super) fn synchronize_selection(&mut self, vi_mode: bool, no_reset: bool) -> Option<VisibleSelection> {
        self.selection
            .synchronize_selection(
                self.screen
                    .as_deref_mut()
                    .expect("mode screen is with its writer"),
                &self.cursor,
                self.backing
                    .grid(),
                vi_mode,
                no_reset,
            )
    }

    /// Install a visible screen selection using the mode's key/rectangle rules, style cell and gutter clipping.
    /// Coordinates must already be projected into the resident display. Returns a viewport `(start, count)`
    /// repaint range only for a rectangular selection when `may_redraw`; otherwise `None`.
    /// State portion of `window_copy_set_selection()`.
    pub(super) fn apply_selection(
        &mut self,
        visible: VisibleSelection,
        cell: Cell,
        clip_x: u32,
        may_redraw: bool,
    ) -> Option<(u32, u32)> {
        let selection = Selection::new(
            self.selection
                .mode()
                .rectangle,
            self.modekeys,
            visible.start,
            visible.end,
            clip_x,
            cell,
        );
        self.selection
            .apply_selection(
                self.screen
                    .as_deref_mut()
                    .expect("mode screen is with its writer"),
                &self.cursor,
                selection,
                may_redraw,
            )
    }

    /// Choose the mouse-selected endpoint and retain or reset unit selection for the supplied visible cursor.
    /// `position` describes the hit on an existing selection, or `None` for a new one; returns the cursor,
    /// retained unit and endpoint policy for the caller to apply. Does not start drawing or move the cursor.
    pub fn start_mouse_selection(
        &mut self,
        cursor: (u32, u32),
        position: Option<(bool, bool)>,
    ) -> MouseSelectionStart {
        self.selection
            .start_mouse_selection(
                self.backing
                    .grid(),
                &self.cursor,
                cursor,
                position,
            )
    }

    /// Compute the visible word-start cursor using saved separators, without mutation.
    /// Returns `None` if separators were never saved; a word on a preceding wrapped row retains its wrapped
    /// offscreen coordinate. Requires a viewport consistent with `grid`.
    pub fn word_drag_cursor(&self, grid: &Grid) -> Option<(u32, u32)> {
        self.selection
            .word_drag_cursor(&self.cursor, grid)
    }

    /// Choose automatic drag scrolling at a mouse top/bottom edge after the cursor has been updated.
    /// Returns `Some(true)` upward, `Some(false)` downward, or `None` away from edges and for purely
    /// horizontal movement; `old_cursor` is the pre-update visible position and height must be positive.
    pub fn drag_scroll_direction(&self, old_cursor: (u32, u32), mouse_y: u32, height: u32) -> Option<bool> {
        self.selection
            .drag_scroll_direction(&self.cursor, old_cursor, mouse_y, height)
    }

    /// Remove display selection and reset dragging, line mode and unit while retaining rectangle policy.
    /// Returns a visible cursor correction only if its column exceeds the new key-mode limit; the caller
    /// applies it and redraws. Requires resident display/backing. State portion of `window_copy_clear_selection()`.
    pub(super) fn clear_selection(&mut self, vi_mode: bool) -> Option<(u32, u32)> {
        self.selection
            .clear_selection(
                self.screen
                    .as_deref_mut()
                    .expect("mode screen is with its writer"),
                &self.cursor,
                self.backing
                    .grid(),
                vi_mode,
            )
    }

    /// Switch the active selection endpoint, move the cursor there and clamp it under key/rectangle rules.
    /// Returns `false` unchanged when neither screen selection nor line mode exists; otherwise adjusts
    /// viewport/cursor but leaves rendering to the caller. Port of `window_copy_other_end()`.
    pub fn other_end(&mut self, vi_mode: bool) -> bool {
        self.selection
            .other_end(
                self.screen
                    .as_deref()
                    .expect("mode screen is with its writer"),
                &mut self.cursor,
                self.backing
                    .grid(),
                vi_mode,
            )
    }

    /// Set rectangle policy and return a visible cursor correction if its new limit requires one.
    /// Does not draw or apply the returned correction; requires a backing-consistent viewport.
    /// State portion of `window_copy_cmd_rectangle_on()` and its off/toggle variants.
    pub fn set_rectangle(&mut self, enabled: bool, vi_mode: bool) -> Option<(u32, u32)> {
        self.selection
            .set_rectangle(
                &self.cursor,
                self.backing
                    .grid(),
                enabled,
                vi_mode,
            )
    }

    /// Select whole logical lines around the existing endpoints and save the unit anchor/reset positions.
    /// Sets line unit even when no display selection exists, returning `None` in that case; otherwise clears
    /// rectangle policy and returns cursor/selection work for the caller. State portion of `window_copy_cmd_select_line()`.
    pub fn select_unit(&mut self, unit: CopySelectionUnit, vi_mode: bool) -> Option<LineSelectionUpdate> {
        self.selection
            .select_unit(
                self.screen
                    .as_deref()
                    .expect("mode screen is with its writer"),
                &self.cursor,
                self.backing
                    .grid(),
                unit,
                vi_mode,
            )
    }

    /// Evaluate a motion with the current active rectangular-selection policy, without mutating state.
    /// Requires a cursor/offset consistent with `grid`; the returned plan must be applied before drawing.
    pub fn cursor_motion(&self, grid: &Grid, motion: CopyMotion<'_>, vi_mode: bool) -> CopyCursorMove {
        let rectangle = self
            .screen()
            .selection()
            .is_some()
            && self
                .selection()
                .mode()
                .rectangle;
        self.cursor
            .cursor_motion(grid, motion, vi_mode, rectangle)
    }

    /// Plan acquisition of an absolute destination without changing state or rendering.
    /// `upward` must agree with the motion from the current cursor; returns visible cursor and scroll/redraw work.
    /// State portion of `window_copy_acquire_cursor_up()` and `window_copy_acquire_cursor_down()`.
    pub(super) fn acquire_cursor(&self, grid: &Grid, column: u32, row: u32, upward: bool) -> CopyCursorMove {
        self.cursor
            .acquire_cursor(grid, column, row, upward)
    }

    /// Store a viewport cursor with the owned backing's key-mode column limit, returning its previous position.
    /// Rectangles and offscreen rows bypass column clamping; requires resident display and a consistent offset.
    /// Selection and rendering follow separately. State portion of `window_copy_update_cursor()`.
    pub(super) fn update_cursor(&mut self, column: u32, row: u32, vi_mode: bool) -> (u32, u32) {
        self.cursor
            .update_cursor(
                self.backing
                    .grid(),
                column,
                row,
                vi_mode,
                self.selection()
                    .mode()
                    .rectangle,
                self.screen()
                    .grid()
                    .height(),
            )
    }

    /// Clamp the cursor and capture gutter/selection facts without output or controller access.
    /// The caller releases this state borrow before choosing cursor output or repainting.
    pub(super) fn prepare_cursor_update(
        &mut self,
        column: u32,
        row: u32,
        vi_mode: bool,
        options: OptionView<'_>,
    ) -> CopyCursorUpdate {
        let screen_width = self
            .screen()
            .grid()
            .width();
        let previous = self.update_cursor(column, row, vi_mode);
        let position = self.position();
        let backing_grid = self
            .backing
            .grid();
        CopyCursorUpdate {
            previous,
            position,
            screen_width,
            visible_column: self.cursor_offset(backing_grid, options, position.x, screen_width),
            line_numbers_active: self.line_numbers_active(options),
            line_number_width: self.line_number_width(backing_grid, options),
            selection_active: self
                .screen()
                .selection()
                .is_some(),
            line_selection_active: self
                .selection
                .mode()
                .line
                != CopyLineSelection::None,
        }
    }

    /// Add the current line-number gutter to a visible selection and return its left clipping column.
    /// Style evaluation must finish before this projection so it reads the same live model/options as installation.
    pub(super) fn selection_for_display(
        &self,
        mut visible: VisibleSelection,
        options: OptionView<'_>,
    ) -> (VisibleSelection, u32) {
        let grid = self
            .backing
            .grid();
        let screen_width = self
            .screen()
            .grid()
            .width();
        let mut clip_x = self.line_number_width(grid, options);
        if clip_x >= screen_width {
            clip_x = screen_width - 1;
        }
        if self.line_numbers_active(options) {
            visible
                .start
                .0 = self.cursor_offset(
                grid,
                options,
                visible
                    .start
                    .0,
                screen_width,
            );
            visible
                .end
                .0 = self.cursor_offset(
                grid,
                options,
                visible
                    .end
                    .0,
                screen_width,
            );
        }
        (visible, clip_x)
    }

    /// Determine whether vertical motion crosses the fixed boundary of a whole-line selection.
    /// Left-to-right upward motion checks the start row; right-to-left downward motion checks the end.
    /// Requires cursor/offset consistency with `grid` and does not mutate state.
    pub fn should_swap_line_end(&self, grid: &Grid, upward: bool) -> bool {
        let row = self
            .cursor
            .visible_row(
                grid,
                self.cursor
                    .position()
                    .y,
            );
        if upward {
            self.selection()
                .mode()
                .line
                == CopyLineSelection::LeftRight
                && row
                    == self
                        .selection()
                        .start()
                        .y
        } else {
            self.selection()
                .mode()
                .line
                == CopyLineSelection::RightLeft
                && row
                    == self
                        .selection()
                        .end()
                        .y
        }
    }

    /// Capture the preferred column for nonrectangular movement and report rectangle/endpoint-swap decisions.
    /// Requires owned backing and resident display; returns `(active_rectangle, swap_line_end)` before
    /// any cursor or viewport step. State portion of `window_copy_cursor_up()` and `window_copy_cursor_down()`.
    pub fn prepare_vertical_move(&mut self, upward: bool) -> (bool, bool) {
        let grid = self
            .backing
            .grid();
        let rectangle = self
            .screen()
            .selection()
            .is_some()
            && self
                .selection()
                .mode()
                .rectangle;
        if !rectangle {
            let row = self
                .cursor
                .visible_row(
                    grid,
                    self.cursor
                        .position()
                        .y,
                );
            self.cursor
                .remember_column(grid.line_length(row));
        }
        (rectangle, self.should_swap_line_end(grid, upward))
    }

    /// Propose Vi scroll-only cursor compensation using display height, without mutation.
    /// Requires positive display height; returns `None` at the compensating edge.
    pub fn scroll_cursor(&self, upward: bool) -> Option<(u32, u32)> {
        self.cursor
            .scroll_cursor(
                upward,
                self.screen()
                    .grid()
                    .height(),
            )
    }

    /// Decide a vertical cursor step or viewport scroll using the prepared preferred-column policy.
    /// Requires positive resident display height; a scroll decision restores the appropriate column,
    /// while a cursor destination is returned for the caller to apply and draw.
    pub fn vertical_move(&mut self, upward: bool, scroll_only: bool, rectangle: bool) -> CopyVerticalMove {
        self.cursor
            .vertical_move(
                upward,
                scroll_only,
                rectangle,
                self.screen()
                    .grid()
                    .height(),
            )
    }

    /// Compute viewport `(start, count)` repaint work after a vertical cursor update without drawing.
    /// Requires positive display height; downward motion with the cursor at row zero returns `None`.
    pub fn vertical_redraw(&self, upward: bool) -> Option<(u32, u32)> {
        self.cursor
            .vertical_redraw(
                upward,
                self.screen()
                    .grid()
                    .height(),
            )
    }

    /// Propose a visible line-end correction after vertical movement, or `None` if the column is valid.
    /// The caller suppresses this for rectangle selection and applies/draws any correction separately.
    pub fn vertical_correction(&self, grid: &Grid) -> Option<(u32, u32)> {
        self.cursor
            .vertical_correction(grid)
    }

    /// Propose the visible cursor required by whole-line selection, without changing state.
    /// Left-to-right uses line end (full grid width for rectangles), right-to-left uses zero;
    /// returns `None` outside whole-line selection. Requires cursor/offset consistency with `grid`.
    pub fn line_selection_cursor(&self, grid: &Grid) -> Option<(u32, u32)> {
        let position = self
            .cursor
            .position();
        match self
            .selection()
            .mode()
            .line
        {
            CopyLineSelection::LeftRight => {
                let column = if self
                    .selection()
                    .mode()
                    .rectangle
                {
                    grid.width()
                } else {
                    grid.line_length(
                        self.cursor
                            .visible_row(grid, position.y),
                    )
                };
                Some((column, position.y))
            }
            CopyLineSelection::RightLeft => Some((0, position.y)),
            CopyLineSelection::None => None,
        }
    }

    /// Move to column zero on the chosen top/middle/bottom display row without scrolling or rendering.
    /// Requires a resident display of positive height; callers synchronize selection afterward.
    pub fn move_to_visible_line(&mut self, target: CopyRecentreTarget) {
        self.cursor
            .move_to_visible_line(
                target,
                self.screen()
                    .grid()
                    .height(),
            );
    }

    /// Move to oldest history or live bottom and return the old offset plus an optional mark-rescan regex flag.
    /// Bottom respects the key-mode endpoint limit; `None` means no eligible mark rescan is needed.
    /// Rendering and selection are handled afterward. State portion of `window_copy_cmd_history_top()` and its bottom variant.
    pub fn move_to_history_edge(&mut self, top: bool, vi_mode: bool) -> (u32, Option<bool>) {
        let old_scroll = self
            .cursor
            .move_to_history_edge(
                self.backing
                    .grid(),
                top,
                vi_mode,
                self.screen()
                    .grid()
                    .height(),
            );
        let search_regex = self
            .search
            .rescan_regex();
        (old_scroll, search_regex)
    }

    /// Advance recenter placement for the current absolute row and return `(delete_lines, count)` scroll work.
    /// A different backing row resets the cycle to middle; repeated calls cycle middle, top, bottom.
    /// Requires positive display height, does not apply the scroll, and must precede cursor restoration.
    /// State portion of `window_copy_cmd_recentre_top_bottom()`.
    pub fn recentre_scroll(&mut self) -> (bool, u32) {
        let grid = self
            .backing
            .grid();
        let position = self
            .cursor
            .position();
        let backing_row = self
            .cursor
            .visible_row(grid, position.y);
        if self.recentre_line != backing_row {
            self.recentre_state = CopyRecentreState::Middle;
            self.recentre_line = backing_row;
        }
        let last_row = self
            .screen()
            .grid()
            .height()
            - 1;
        let target_row = match self.recentre_state {
            CopyRecentreState::Middle => {
                self.recentre_state = CopyRecentreState::Top;
                last_row / 2
            }
            CopyRecentreState::Top => {
                self.recentre_state = CopyRecentreState::Bottom;
                0
            }
            CopyRecentreState::Bottom => {
                self.recentre_state = CopyRecentreState::Middle;
                last_row
            }
        };
        if position.y > target_row {
            (true, position.y - target_row)
        } else {
            (false, target_row - position.y)
        }
    }

    /// Preserve the absolute cursor after recenter scrolling using the visible row/offset captured before it.
    /// Selection projection and drawing must follow this restoration.
    pub fn restore_recentred_cursor(&mut self, old_row: u32, old_scroll: u32) {
        self.cursor
            .restore_recentred_cursor(old_row, old_scroll);
    }

    /// Compute a forward/backward paragraph boundary as absolute grid coordinates without mutation.
    /// Requires a valid viewport and positive resident display height; scans empty then nonempty rows.
    /// State portion of `window_copy_next_paragraph()` and `window_copy_previous_paragraph()`.
    pub fn paragraph_position(&self, grid: &Grid, forward: bool) -> (u32, u32) {
        self.cursor
            .paragraph_position(
                grid,
                forward,
                self.screen()
                    .grid()
                    .height(),
            )
    }

    /// Set the viewport offset from an already parsed goto-line value, leaving the visible cursor unchanged.
    /// Absolute mode uses clamped one-based rows; relative mode uses history offset with negative or excessive
    /// values selecting oldest history. The caller updates selection and repaint. State portion of `window_copy_goto_line()`.
    pub fn goto_line(&mut self, line: i32, absolute: bool) {
        self.cursor
            .goto_line(
                self.backing
                    .grid(),
                line,
                absolute,
            );
    }

    /// Move once to a prompt/output-start grid flag beyond the current row and reset column to zero.
    /// Returns `false` without mutation if no flag matches; success adjusts viewport but does not render.
    /// State portion of `window_copy_cursor_prompt()`.
    pub fn move_to_prompt(&mut self, forward: bool, start_output: bool) -> bool {
        self.cursor
            .move_to_prompt(
                self.backing
                    .grid(),
                forward,
                start_output,
            )
    }

    /// Borrow the saved jump target and absolute mark, without owning the grid they refer to.
    pub fn jump(&self) -> &CopyJumpState {
        &self.jump
    }

    /// Borrow jump/mark state for synchronous changes; viewport acquisition is performed separately.
    pub fn jump_mut(&mut self) -> &mut CopyJumpState {
        &mut self.jump
    }

    /// Compute an absolute jump destination from the visible cursor without changing state.
    /// Requires a grid-consistent offset and decoded target; `one_more` permits the Emacs backward-to endpoint.
    /// Returns `None` if the target is absent along the logical wrapped line.
    pub(super) fn jump_position(
        &self,
        grid: &Grid,
        target: &Utf8Char,
        jump: CopyJump,
        one_more: bool,
    ) -> Option<(u32, u32)> {
        let cursor = Point {
            x: self
                .position()
                .x,
            y: self.visible_row(
                grid,
                self.position()
                    .y,
            ),
        };
        self.jump
            .position(grid, cursor, target, jump, one_more)
    }

    /// Combine character matching and cursor acquisition into one immutable movement plan.
    /// Returns `None` with no state change if no target matches; successful results specify scrolling
    /// before the visible cursor/selection update. Uses the same preconditions as `jump_position`.
    pub fn jump_movement(
        &self,
        grid: &Grid,
        target: &Utf8Char,
        jump: CopyJump,
        one_more: bool,
    ) -> Option<CopyCursorMove> {
        let (column, row) = self.jump_position(grid, target, jump, one_more)?;
        let upward = matches!(jump, CopyJump::Backward | CopyJump::ToBackward);
        Some(self.acquire_cursor(grid, column, row, upward))
    }
    /// Translate a visible row to an absolute backing row; the offset must not exceed grid history.
    #[inline]
    pub fn visible_row(&self, grid: &Grid, row: u32) -> u32 {
        self.cursor
            .visible_row(grid, row)
    }

    /// Commit the source's scroll counters after initialization or a successful backing refresh.
    /// Must follow copying the matching source state, so the next incremental sync measures from it.
    /// Port of `window_copy_sync_snapshot()`.
    pub fn sync_snapshot(&mut self, source: &Grid) {
        self.sync_added = source.scroll_added();
        self.sync_collected = source.scroll_collected();
        self.sync_generation = source.scroll_generation();
    }

    /// Incrementally update owned backing from a source screen with compatible size and scroll generation.
    /// Returns `false` without mutation for incompatible dimensions/generation or inconsistent counter deltas.
    /// On success trims collected history before installing new size, copies added/live rows and maps the source
    /// cursor; the caller restores its viewport and then commits the snapshot counters. Port of `window_copy_sync_backing()`.
    pub fn sync_backing(&mut self, source: &Screen) -> bool {
        let destination = &mut self.backing;
        let source_grid = source.grid();
        let old_history_size = destination
            .grid()
            .history_size();
        let new_history_size = source_grid.history_size();
        if source_grid.width()
            != destination
                .grid()
                .width()
            || source_grid.height()
                != destination
                    .grid()
                    .height()
            || source_grid.scroll_generation() != self.sync_generation
        {
            return false;
        }

        // A long-lived pane can scroll through u32::MAX lines without resetting these counters.
        let added = source_grid
            .scroll_added()
            .wrapping_sub(self.sync_added);
        let collected = source_grid
            .scroll_collected()
            .wrapping_sub(self.sync_collected);
        if added > i32::MAX as u32
            || collected > i32::MAX as u32
            || collected > old_history_size
            || old_history_size + added - collected != new_history_size
        {
            return false;
        }

        let kept = old_history_size - collected;
        let destination_height = {
            let destination_grid = destination.grid_mut();
            if added == 0 && collected == 0 {
                destination_grid.duplicate_lines(
                    destination_grid.history_size(),
                    source_grid,
                    source_grid.history_size(),
                    source_grid.height(),
                );
            } else {
                if collected > 0 {
                    // The old history size is still installed here because trimming relies on it.
                    destination_grid.trim_history(collected);
                }
                if new_history_size + source_grid.height() != old_history_size + source_grid.height() - collected
                {
                    destination_grid.set_line_count(new_history_size + source_grid.height());
                }
                destination_grid.set_history_size(new_history_size);
                if added > 0 {
                    destination_grid.duplicate_lines(kept, source_grid, kept, added);
                }
                destination_grid.duplicate_lines(
                    new_history_size,
                    source_grid,
                    new_history_size,
                    source_grid.height(),
                );
            }
            destination_grid.set_history_scrolled(source_grid.history_scrolled());
            destination_grid.height()
        };
        if destination_height > 0 && source.cursor_y() >= destination_height {
            destination.set_cursor(Point {
                x: 0,
                y: destination_height - 1,
            });
        } else {
            destination.set_cursor(source.cursor());
        }
        true
    }

    /// Move to an absolute owned-backing position, returning whether the viewport offset changed.
    /// The target must be valid for the backing; selection, search and drawing remain separate caller work.
    /// State portion of `window_copy_scroll_to()`.
    pub fn scroll_to(&mut self, x: u32, y: u32) -> bool {
        self.cursor
            .scroll_to(
                self.backing
                    .grid(),
                x,
                y,
            )
    }

    /// Extract the marked match at the visible cursor, accepting a marked cell immediately before it.
    /// Returns `None` for absent marks, out-of-range/unmarked positions or empty extracted text; preserves
    /// tabs and skips wide-character padding without mutation. State portion of `window_copy_match_at_cursor()`.
    pub(super) fn search_match_at_cursor(&self, grid: &Grid) -> Option<BString> {
        self.search
            .match_at_cursor(grid, self.position(), self.history_offset())
    }

    /// Resolve the local line-number override against a validated window option.
    /// Off bypasses the option; forced display uses default numbering when the option is off.
    /// An invalid numeric option is fatal rather than silently changed. Port of `window_copy_line_number_mode()`.
    pub fn line_number_mode(&self, options: OptionView<'_>) -> CopyLineNumberMode {
        if self.line_numbers == CopyLineNumberOverride::Off {
            return CopyLineNumberMode::Off;
        }
        // C narrows the option to int before dispatching the mode.
        let mode = options.number(b"copy-mode-line-numbers") as i32;
        if self.line_numbers == CopyLineNumberOverride::Forced && mode == CopyLineNumberMode::Off as i32 {
            return CopyLineNumberMode::Default;
        }
        match mode {
            0 => CopyLineNumberMode::Off,
            1 => CopyLineNumberMode::Default,
            2 => CopyLineNumberMode::Absolute,
            3 => CopyLineNumberMode::Relative,
            4 => CopyLineNumberMode::Hybrid,
            _ => crate::fatalx!("bad line number mode"),
        }
    }

    /// Decide whether goto-line interprets input as one-based absolute backing rows rather than history offsets.
    /// Absolute, relative and hybrid rendering all select absolute addressing; off/default do not.
    /// Reads options without mutation. Port of `window_copy_line_number_is_absolute()`.
    pub fn line_numbers_are_absolute(&self, options: OptionView<'_>) -> bool {
        match self.line_number_mode(options) {
            CopyLineNumberMode::Absolute | CopyLineNumberMode::Relative | CopyLineNumberMode::Hybrid => true,
            CopyLineNumberMode::Off | CopyLineNumberMode::Default => false,
        }
    }

    /// Test whether the resolved override/option enables a line-number gutter, without mutation.
    /// Port of `window_copy_line_numbers_active()`.
    pub fn line_numbers_active(&self, options: OptionView<'_>) -> bool {
        self.line_number_mode(options) != CopyLineNumberMode::Off
    }

    /// Compute the gutter width in columns from total backing rows, with at least three digits and a separator.
    /// Returns zero when numbering is disabled; reads validated options without changing state.
    /// Port of `window_copy_line_number_width()`.
    pub(super) fn line_number_width(&self, grid: &Grid, options: OptionView<'_>) -> u32 {
        if !self.line_numbers_active(options) {
            return 0;
        }
        let mut lines = grid.history_size() + grid.height() + 1;
        let mut digits = 1;
        while lines >= 10 {
            lines /= 10;
            digits += 1;
        }
        digits.max(3) + 1
    }

    /// Map a backing-content column to a displayed column including the optional line-number gutter.
    /// Requires positive display width; columns beyond available content clamp to its last display column.
    /// Without a gutter the input is preserved. Port of `window_copy_cursor_offset()`.
    pub fn cursor_offset(&self, grid: &Grid, options: OptionView<'_>, cursor_x: u32, width: u32) -> u32 {
        let line_number_width = self.line_number_width(grid, options);
        if line_number_width == 0 {
            return cursor_x;
        }
        let content_width = if line_number_width >= width {
            1
        } else {
            width - line_number_width
        };
        if cursor_x >= content_width {
            width - 1
        } else {
            line_number_width + cursor_x
        }
    }

    /// Map a displayed column back to backing-content coordinates under the optional gutter.
    /// Requires positive width; gutter hits map to zero and content hits clamp to available content width.
    /// Without a gutter the input is preserved. Port of `window_copy_cursor_unoffset()`.
    pub fn cursor_unoffset(&self, grid: &Grid, options: OptionView<'_>, visible_x: u32, width: u32) -> u32 {
        let line_number_width = self.line_number_width(grid, options);
        if line_number_width == 0 {
            return visible_x;
        }
        let content_width = if line_number_width >= width {
            1
        } else {
            width - line_number_width
        };
        if visible_x < line_number_width {
            return 0;
        }
        (visible_x - line_number_width).min(content_width - 1)
    }

    /// Choose the allowed content-column endpoint on an absolute row under key-mode/one-more policy.
    /// Does not change cursor or selection. Port of `window_copy_cursor_limit()`.
    pub(super) fn cursor_limit(&self, grid: &Grid, row: u32, allow_one_more: bool, vi_mode: bool) -> u32 {
        CopyCursor::limit(grid, row, allow_one_more, vi_mode)
    }

    /// Initialize both selection endpoints at the cursor's absolute backing position and link its end to the cursor.
    /// Requires a backing-consistent viewport; display selection installation follows separately.
    /// State portion of `window_copy_start_selection()`.
    pub fn start_selection(&mut self) {
        let grid = self
            .backing
            .grid();
        let position = self
            .cursor
            .position();
        self.selection
            .start_at(Point {
                x: position.x,
                y: self
                    .cursor
                    .visible_row(grid, position.y),
            });
    }

    /// Save the cursor's absolute backing position as a visible mark without moving or rendering.
    /// Requires a backing-consistent viewport. State portion of `window_copy_cmd_set_mark()`.
    pub fn set_mark(&mut self) {
        let grid = self
            .backing
            .grid();
        self.jump
            .set_mark(Point {
                x: self
                    .position()
                    .x,
                y: self.visible_row(
                    grid,
                    self.position()
                        .y,
                ),
            });
    }

    /// Exchange the absolute cursor and saved mark, then choose the canonical history/live viewport for the old mark.
    /// Makes the mark visible, but selection updates and redraw happen afterward in the caller.
    /// Port of `window_copy_jump_to_mark()`.
    pub fn jump_to_mark(&mut self) {
        let old_x = self
            .position()
            .x;
        let old_y = self.visible_row(
            self.backing
                .grid(),
            self.position()
                .y,
        );
        let mark = self
            .jump
            .exchange_mark(Point {
                x: old_x,
                y: old_y,
            });
        self.cursor_mut()
            .position_mut()
            .x = mark.x;
        let history_size = self
            .backing
            .grid()
            .history_size();
        if mark.y < history_size {
            self.cursor_mut()
                .position_mut()
                .y = 0;
            self.scroll_to_offset(history_size - mark.y);
        } else {
            self.cursor_mut()
                .position_mut()
                .y = mark.y - history_size;
            self.scroll_to_offset(0);
        }
    }

    /// Read the word at a viewport-relative row using supplied separators and wrapped-grid traversal.
    /// Returns `None` when extraction collects no nonpadding cells; collected empty cells still produce a value.
    /// Does not mutate mode state.
    /// State portion of `window_copy_get_word()`.
    pub(super) fn word_at(&self, word_separators: &[u8], grid: &Grid, x: u32, y: u32) -> Option<BString> {
        let row = self.visible_row(grid, y);
        format_grid_word(word_separators, grid, x, row)
    }

    /// Extract a viewport-relative row through its last used cell, preserving tabs and skipping padding.
    /// Returns `None` when no nonpadding cell is collected; collected empty cells still produce a value.
    /// Does not change state. State portion of `window_copy_get_line()`.
    pub(super) fn line_at(&self, grid: &Grid, y: u32) -> Option<BString> {
        grid.line_text(self.visible_row(grid, y))
    }

    /// Read a live-screen-row hyperlink using `pane_screen`'s link table, not the scrolled viewport offset.
    /// Returns `None` for absent link storage, missing links or unusable padding; backs over padding to its character.
    /// State portion of `window_copy_get_hyperlink()`.
    pub(super) fn hyperlink_at(&self, grid: &Grid, pane_screen: &Screen, x: u32, y: u32) -> Option<BString> {
        grid.hyperlink_uri(x, grid.history_size() + y, pane_screen.hyperlinks()?)
    }

    /// Classify a display-coordinate hit as nearest to the selection start or end, preferring start on ties.
    /// Requires resident display and backing-consistent offset; exact visible endpoints win before distance
    /// calculation. Returns `None` without selection or outside it unless the hit is on the cursor.
    /// Does not mutate state. Port of `window_copy_mouse_in_selection()`.
    ///
    /// # Panics
    /// Panics if the caller has not returned the display from its writer.
    pub fn mouse_selection_position(
        &self,
        grid: &Grid,
        options: OptionView<'_>,
        x: u32,
        y: u32,
    ) -> Option<(bool, bool)> {
        // Step 1: exact visible endpoints take precedence, including a coincident start/end pair.
        self.screen()
            .selection()?;
        let screen_grid = self
            .screen()
            .grid();
        let screen_width = screen_grid.width();
        let screen_top = grid.history_size() - self.history_offset();
        let start = self
            .selection()
            .start();
        let end = self
            .selection()
            .end();
        let cursor = self.position();
        let start_x = self.cursor_offset(grid, options, start.x, screen_width);
        if start.y >= screen_top
            && start.y - screen_top < screen_grid.height()
            && x == start_x
            && y == start.y - screen_top
        {
            return Some((true, false));
        }
        let end_x = self.cursor_offset(grid, options, end.x, screen_width);
        if end.y >= screen_top
            && end.y - screen_top < screen_grid.height()
            && x == end_x
            && y == end.y - screen_top
        {
            return Some((false, true));
        }
        // Step 2: reject hits outside the selection unless the hit is the cursor itself.
        let cursor_x = self.cursor_offset(grid, options, cursor.x, screen_width);
        if (x != cursor_x || y != cursor.y)
            && !self
                .screen()
                .check_selection(x, y)
        {
            return None;
        }

        // Step 3: compare absolute cell distances with a newline column; equal distances favor start.
        let mouse_x = self.cursor_unoffset(grid, options, x, screen_width);
        let row_width = i128::from(screen_width) + 1;
        let mouse_position = (i128::from(screen_top) + i128::from(y)) * row_width + i128::from(mouse_x);
        let start_position = i128::from(start.y) * row_width + i128::from(start.x);
        let end_position = i128::from(end.y) * row_width + i128::from(end.x);
        let on_start = (mouse_position - start_position).abs() <= (mouse_position - end_position).abs();
        Some((on_start, !on_start))
    }

    /// Compute a backward bracket-match action without moving state, ignoring padding and multibyte cells.
    /// Tracks nesting of the selected bracket pair across backing rows; Emacs can retry the preceding cell
    /// and fall back to previous-word motion. Empty rows or failed scans return `MatchingBracketMove::None`.
    /// State portion of `window_copy_cmd_previous_matching_bracket()`.
    pub fn previous_matching_bracket(&self, grid: &Grid) -> MatchingBracketMove {
        // Step 1: locate a closing bracket, including Emacs' one-cell retry before word fallback.
        const OPENING: &[u8; 3] = b"{[(";
        const CLOSING: &[u8; 3] = b"}])";

        let mut column = self
            .position()
            .x;
        let row = self.visible_row(
            grid,
            self.position()
                .y,
        );
        if grid.line_length(row) == 0 {
            return MatchingBracketMove::None;
        }
        let mut tried_previous_cell = false;
        loop {
            let cell = grid.cell(column, row);
            let closing_index = if cell
                .character
                .len()
                == 1
                && !cell
                    .flags
                    .contains(CellFlags::PADDING)
            {
                CLOSING
                    .iter()
                    .position(|byte| {
                        *byte
                            == cell
                                .character
                                .first_byte()
                    })
            } else {
                None
            };
            let Some(closing_index) = closing_index else {
                if self.modekeys != ModeKeys::Emacs {
                    return MatchingBracketMove::None;
                }
                if !tried_previous_cell && column > 0 {
                    column -= 1;
                    tried_previous_cell = true;
                    continue;
                }
                return MatchingBracketMove::PreviousWord;
            };

            // Step 2: scan nesting across earlier nonempty rows without moving the stored cursor.
            return Self::scan_previous_bracket(
                grid,
                column,
                row,
                OPENING[closing_index],
                CLOSING[closing_index],
            );
        }
    }

    /// Walk backward from a closing bracket, skipping empty rows and counting only single-byte nonpadding cells.
    /// The starting row is nonempty; returns an absolute match or `None` without changing mode state.
    /// Nesting phase of `window_copy_cmd_previous_matching_bracket()`.
    fn scan_previous_bracket(
        grid: &Grid,
        mut column: u32,
        mut row: u32,
        opening: u8,
        closing: u8,
    ) -> MatchingBracketMove {
        let mut depth = 1;
        loop {
            if column == 0 {
                if row == 0 {
                    return MatchingBracketMove::None;
                }
                let line_length = loop {
                    row -= 1;
                    let line_length = grid.line_length(row);
                    if line_length != 0 || row == 0 {
                        break line_length;
                    }
                };
                if line_length == 0 {
                    return MatchingBracketMove::None;
                }
                column = line_length - 1;
            } else {
                column -= 1;
            }
            let cell = grid.cell(column, row);
            if cell
                .character
                .len()
                == 1
                && !cell
                    .flags
                    .contains(CellFlags::PADDING)
            {
                let byte = cell
                    .character
                    .first_byte();
                if byte == closing {
                    depth += 1;
                } else if byte == opening {
                    depth -= 1;
                }
            }
            if depth == 0 {
                return MatchingBracketMove::Position(column, row);
            }
        }
    }

    /// Compute a forward bracket-match action without moving state, ignoring padding and multibyte cells.
    /// Requires a valid backing cursor and nonempty grid. Emacs retries the next cell then uses word-end
    /// fallback; Vi can search a wrapped logical line or return the closing-bracket reversal action.
    /// Failed scans return `MatchingBracketMove::None`. State portion of `window_copy_cmd_next_matching_bracket()`.
    pub fn next_matching_bracket(&self, grid: &Grid) -> MatchingBracketMove {
        // Step 1: choose an opening bracket using Emacs retry or Vi's wrapped-logical-line search.
        const OPENING: &[u8; 3] = b"{[(";
        const CLOSING: &[u8; 3] = b"}])";

        let position = self.position();
        let original_row = self.visible_row(grid, position.y);
        let mut column = position.x;
        let mut row = original_row;
        let mut line_length = grid.line_length(row);
        let last_row = grid.history_size() + grid.height() - 1;
        if line_length == 0 {
            return MatchingBracketMove::None;
        }
        let mut tried_next_cell = false;
        loop {
            let cell = grid.cell(column, row);
            let byte = (cell
                .character
                .len()
                == 1
                && !cell
                    .flags
                    .contains(CellFlags::PADDING))
            .then(|| {
                cell.character
                    .first_byte()
            });
            if self.modekeys == ModeKeys::Vi && byte.is_some_and(|byte| CLOSING.contains(&byte)) {
                return MatchingBracketMove::ViClosing(position.x, original_row);
            }
            let opening_index = byte.and_then(|byte| {
                OPENING
                    .iter()
                    .position(|opening| *opening == byte)
            });
            let Some(opening_index) = opening_index else {
                if self.modekeys == ModeKeys::Emacs {
                    if !tried_next_cell && column <= line_length {
                        column += 1;
                        tried_next_cell = true;
                        continue;
                    }
                    return MatchingBracketMove::NextWordEnd;
                }
                if column > line_length {
                    if row == last_row {
                        return MatchingBracketMove::None;
                    }
                    let line = grid.line(row);
                    if !line
                        .flags()
                        .contains(LineFlags::WRAPPED)
                        || line.stored_cell_count() > grid.width()
                    {
                        return MatchingBracketMove::None;
                    }
                    column = 0;
                    row += 1;
                    line_length = grid.line_length(row);
                } else {
                    column += 1;
                }
                continue;
            };

            // Step 2: scan forward nesting only after the pair has been selected.
            return Self::scan_next_bracket(
                grid,
                column,
                row,
                line_length,
                OPENING[opening_index],
                CLOSING[opening_index],
            );
        }
    }

    /// Walk forward from an opening bracket, including the after-line cell before crossing to the next row.
    /// The starting row and its text length come from candidate selection; only matching pair bytes affect depth.
    /// Nesting phase of `window_copy_cmd_next_matching_bracket()`; returns absolute coordinates without mutation.
    fn scan_next_bracket(
        grid: &Grid,
        mut column: u32,
        mut row: u32,
        mut line_length: u32,
        opening: u8,
        closing: u8,
    ) -> MatchingBracketMove {
        let last_row = grid.history_size() + grid.height() - 1;
        let mut depth = 1;
        loop {
            if column > line_length {
                if row == last_row {
                    return MatchingBracketMove::None;
                }
                column = 0;
                row += 1;
                line_length = grid.line_length(row);
            } else {
                column += 1;
            }
            let cell = grid.cell(column, row);
            if cell
                .character
                .len()
                == 1
                && !cell
                    .flags
                    .contains(CellFlags::PADDING)
            {
                let byte = cell
                    .character
                    .first_byte();
                if byte == opening {
                    depth += 1;
                } else if byte == closing {
                    depth -= 1;
                }
            }
            if depth == 0 {
                return MatchingBracketMove::Position(column, row);
            }
        }
    }
}

/// Disable pane/client TTY routes for paneless writes into view-mode backing.
/// The writer target must be a mode, not a pane; suppressing these routes avoids mode-state reentry.
/// Port of `window_copy_init_ctx_cb()`.
fn window_copy_init_ctx_cb(target: WriterTarget, context: &mut DrawingContext) {
    let WriterTarget::Mode(_pane, _instance) = target else {
        unreachable!("mode writer has a non-mode target");
    };
    context.set_redraw_route(None);
    context.set_client_route(None);
}

/// An immutable bracket-scan result for the command handler to apply after releasing its state borrow.
/// Absolute positions and word-motion fallbacks preserve the Vi/Emacs rules of tmux's matching-bracket commands.
pub enum MatchingBracketMove {
    None,
    /// Matched bracket's column and absolute backing row.
    Position(u32, u32),
    PreviousWord,
    NextWordEnd,
    /// Vi started on a closing bracket; retain its absolute location for the handler's backward-match fallback.
    ViClosing(u32, u32),
}

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    use super::{CopyBacking, CopyModeState};

    /// Mutably borrows copy mode's backing ownership for synchronization.
    pub fn backing_mut(mode: &mut CopyModeState) -> &mut CopyBacking {
        mode.backing_mut()
    }
}

#[cfg(test)]
mod tests {
    mod bracket_matching {
        use super::super::{Cell, CellFlags, MatchingBracketMove, ModeKeys, Point, Utf8Char};
        use crate::emulator::grid::LineFlags;
        use crate::emulator::test_support::grid::set_cell;
        use crate::ui::mode::copy::test_support;

        #[test]
        fn nested_scans_cross_empty_rows_and_ignore_padding_and_multibyte_cells() {
            let (_core, mut state) = test_support::copy_state(8, 3);
            let mut grid = test_support::text_grid(8, b"{{              }}      ");
            assert!(matches!(state.next_matching_bracket(&grid), MatchingBracketMove::Position(1, 2)));
            set_cell(
                &mut grid,
                0,
                1,
                &Cell {
                    character: Utf8Char::from_byte(b'{'),
                    flags: CellFlags::PADDING,
                    ..Cell::default()
                },
            );
            set_cell(
                &mut grid,
                1,
                1,
                &Cell {
                    character: Utf8Char::from_parts(b"}x", 1),
                    ..Cell::default()
                },
            );
            assert!(matches!(state.next_matching_bracket(&grid), MatchingBracketMove::Position(1, 2)));
            *state
                .cursor_mut()
                .position_mut() = Point {
                x: 1,
                y: 2,
            };
            assert!(matches!(state.previous_matching_bracket(&grid), MatchingBracketMove::Position(0, 0)));
            assert_eq!(
                state.position(),
                Point {
                    x: 1,
                    y: 2
                }
            );
            assert_eq!(state.history_offset(), 0);
        }

        #[test]
        fn candidate_selection_preserves_emacs_retry_and_vi_wrapped_line_rules() {
            let (_core, mut state) = test_support::copy_state(8, 2);
            let mut grid = test_support::text_grid(8, b"x       { }     ");
            state.modekeys = ModeKeys::Emacs;
            assert!(matches!(state.next_matching_bracket(&grid), MatchingBracketMove::NextWordEnd));
            state.modekeys = ModeKeys::Vi;
            assert!(matches!(state.next_matching_bracket(&grid), MatchingBracketMove::None));
            grid.line_mut(0)
                .insert_flags(LineFlags::WRAPPED);
            assert!(matches!(state.next_matching_bracket(&grid), MatchingBracketMove::Position(2, 1)));
            *state
                .cursor_mut()
                .position_mut() = Point {
                x: 2,
                y: 1,
            };
            assert!(matches!(state.next_matching_bracket(&grid), MatchingBracketMove::ViClosing(2, 1)));
            assert!(matches!(state.previous_matching_bracket(&grid), MatchingBracketMove::Position(0, 1)));
            state.modekeys = ModeKeys::Emacs;
            state
                .cursor_mut()
                .position_mut()
                .x = 3;
            assert!(matches!(state.previous_matching_bracket(&grid), MatchingBracketMove::Position(0, 1)));
            state
                .cursor_mut()
                .position_mut()
                .x = 0;
            assert!(matches!(state.previous_matching_bracket(&grid), MatchingBracketMove::PreviousWord));
        }
    }

    mod query_inputs {
        use super::super::{CopyLineNumberMode, CopyLineNumberOverride};
        use crate::config::options::{OptionDef, OptionOwner};
        use crate::ui::mode::copy::test_support;

        #[test]
        fn line_number_view_reads_live_values_and_off_bypasses_options() {
            let (core, mut state) = test_support::copy_state(8, 4);
            let globals = core
                .borrow()
                .mux()
                .globals();
            let options = core
                .mux_fixture()
                .options(OptionOwner::GlobalWindow);
            state.set_line_numbers(CopyLineNumberOverride::Off);
            assert_eq!(state.line_number_mode(options), CopyLineNumberMode::Off);
            assert_eq!(
                state.line_number_width(
                    state
                        .backing()
                        .grid(),
                    options
                ),
                0
            );

            let definition = OptionDef::find(b"copy-mode-line-numbers").unwrap();
            globals
                .global_window_options()
                .borrow_mut()
                .set_default(definition, None);
            state.set_line_numbers(CopyLineNumberOverride::Configured);
            for (value, mode, absolute) in [
                (0, CopyLineNumberMode::Off, false),
                (1, CopyLineNumberMode::Default, false),
                (2, CopyLineNumberMode::Absolute, true),
                (3, CopyLineNumberMode::Relative, true),
                (4, CopyLineNumberMode::Hybrid, true),
            ] {
                globals
                    .global_window_options()
                    .borrow_mut()
                    .set_number(b"copy-mode-line-numbers", value);
                assert_eq!(state.line_number_mode(options), mode);
                assert_eq!(state.line_numbers_are_absolute(options), absolute);
                let width = if value == 0 { 0 } else { 4 };
                assert_eq!(
                    state.line_number_width(
                        state
                            .backing()
                            .grid(),
                        options
                    ),
                    width
                );
                assert_eq!(
                    state.cursor_offset(
                        state
                            .backing()
                            .grid(),
                        options,
                        2,
                        8
                    ),
                    width + 2
                );
                assert_eq!(
                    state.cursor_unoffset(
                        state
                            .backing()
                            .grid(),
                        options,
                        width + 2,
                        8
                    ),
                    2
                );
            }
            globals
                .global_window_options()
                .borrow_mut()
                .set_number(b"copy-mode-line-numbers", 0);
            state.set_line_numbers(CopyLineNumberOverride::Forced);
            assert_eq!(state.line_number_mode(options), CopyLineNumberMode::Default);
        }

        #[test]
        fn word_query_uses_supplied_separators_at_the_visible_backing_row() {
            let mut grid = test_support::text_grid(12, b"old         one-two next");
            grid.set_history_size(1);
            grid.set_height(1);
            let (_core, mut state) = test_support::copy_state(12, 1);
            test_support::install_backing(&mut state, &grid);
            let word = state
                .word_at(b"- ", &grid, 1, 0)
                .unwrap();
            assert_eq!(word.as_slice(), b"one");
            let word = state
                .word_at(b" ", &grid, 1, 0)
                .unwrap();
            assert_eq!(word.as_slice(), b"one-two");
        }
    }

    mod copy_jump_state {
        use super::super::{CopyJump, CopyModeState, CopySearchOrJump, Point, Utf8Char};
        use crate::emulator::grid::LineFlags;
        use crate::emulator::test_support::grid::{set_cell, standalone_grid};
        use crate::kernel::cell::Cell;
        use crate::ui::mode::copy::test_support;
        use std::ptr;

        mod saved_target {
            use super::*;

            /// Given a saved target, when a jump is repeated in reverse, then neither target nor direction changes.
            #[test]
            fn reverse_repeat_preserves_the_target() {
                // Given
                let mut state = CopyModeState::default();
                state
                    .jump_mut()
                    .start(CopyJump::Forward, Utf8Char::from_byte(0xff));

                // When
                let repeated = state
                    .jump()
                    .repeat(true);

                // Then
                assert_eq!(repeated, Some(CopyJump::Backward), "{repeated:?}");
                assert_eq!(
                    state
                        .jump()
                        .kind,
                    CopySearchOrJump::JumpForward
                );
                assert_eq!(
                    state
                        .jump()
                        .target()
                        .as_bytes(),
                    &[0xff]
                );
            }

            /// Given a mark in history, when exchanged twice, then the absolute cursor is restored in the live view.
            #[test]
            fn exchanging_a_mark_twice_canonicalizes_the_view() {
                // Given
                let mut grid = standalone_grid(8, 7, 0);
                grid.set_history_size(4);
                grid.set_height(3);
                let (_core, mut state) = test_support::backed_state(&grid);
                state
                    .cursor_mut()
                    .restore_view(
                        Point {
                            x: 3,
                            y: 2,
                        },
                        1,
                    );
                state
                    .jump_mut()
                    .initialize_mark(Point {
                        x: 6,
                        y: 1,
                    });

                // When
                state.jump_to_mark();
                state.jump_to_mark();

                // Then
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
                    (3, 1, 0)
                );
                assert_eq!(
                    state
                        .jump()
                        .mark(),
                    Point {
                        x: 6,
                        y: 1
                    }
                );
                assert!(
                    state
                        .jump()
                        .mark_visible()
                );
            }
        }

        #[test]
        fn repeated_and_reverse_jumps_leave_the_saved_direction_unchanged() {
            let mut state = CopyModeState::default();
            assert_eq!(
                state
                    .jump()
                    .repeat(false),
                None
            );
            for jump in [CopyJump::Forward, CopyJump::Backward, CopyJump::ToForward, CopyJump::ToBackward] {
                state
                    .jump_mut()
                    .start(jump, Utf8Char::from_byte(b'x'));
                assert_eq!(
                    state
                        .jump()
                        .repeat(false),
                    Some(jump)
                );
                assert_eq!(
                    state
                        .jump()
                        .repeat(true),
                    Some(jump.reversed())
                );
                assert_eq!(
                    state
                        .jump()
                        .kind,
                    CopySearchOrJump::from(jump)
                );
            }
            state
                .jump_mut()
                .kind = CopySearchOrJump::SearchUp;
            assert_eq!(
                state
                    .jump()
                    .repeat(true),
                None
            );
        }

        #[test]
        fn changing_jump_target_reuses_the_mode_allocation() {
            let mut state = CopyModeState::default();
            state
                .jump_mut()
                .set_target(Utf8Char::from_byte(b'x'));
            let allocation = ptr::from_ref(
                state
                    .jump()
                    .target(),
            );
            let replacement = Utf8Char::from_parts("世".as_bytes(), 2);
            state
                .jump_mut()
                .set_target(replacement);
            assert_eq!(
                ptr::from_ref(
                    state
                        .jump()
                        .target()
                ),
                allocation
            );
            let target = state
                .jump()
                .target();
            assert_eq!(target.as_bytes(), replacement.as_bytes());
            assert_eq!(target.width(), replacement.width());
        }

        #[test]
        fn marks_exchange_history_and_visible_positions() {
            let mut grid = standalone_grid(8, 7, 0);
            grid.set_history_size(4);
            grid.set_height(3);
            let (_core, mut state) = test_support::backed_state(&grid);
            state
                .cursor_mut()
                .restore_view(
                    Point {
                        x: 2,
                        y: 1,
                    },
                    3,
                );
            state.set_mark();
            assert_eq!(
                state
                    .jump()
                    .mark(),
                Point {
                    x: 2,
                    y: 2
                }
            );
            assert!(
                state
                    .jump()
                    .mark_visible()
            );
            state
                .cursor_mut()
                .position_mut()
                .x = 6;
            state
                .cursor_mut()
                .position_mut()
                .y = 2;
            state.scroll_to_offset(0);
            state.jump_to_mark();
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
                        .history_offset(),
                    state
                        .jump()
                        .mark()
                ),
                (
                    2,
                    0,
                    2,
                    Point {
                        x: 6,
                        y: 6
                    }
                )
            );
            state.jump_to_mark();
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
                        .history_offset(),
                    state
                        .jump()
                        .mark()
                ),
                (
                    6,
                    2,
                    0,
                    Point {
                        x: 2,
                        y: 2
                    }
                )
            );
        }

        #[test]
        fn jump_movement_crosses_a_wrapped_history_boundary_without_moving_on_failure() {
            let mut grid = standalone_grid(4, 3, 0);
            grid.set_history_size(1);
            grid.set_height(2);
            grid.line_mut(0)
                .insert_flags(LineFlags::WRAPPED);
            set_cell(
                &mut grid,
                1,
                0,
                &Cell {
                    character: Utf8Char::from_byte(b'x'),
                    ..Cell::default()
                },
            );
            let state = CopyModeState::default();
            let movement = state
                .jump_movement(&grid, &Utf8Char::from_byte(b'x'), CopyJump::Backward, false)
                .unwrap();
            assert_eq!(movement, state.acquire_cursor(&grid, 1, 0, true));
            assert_eq!(state.jump_movement(&grid, &Utf8Char::from_byte(b'z'), CopyJump::Backward, false), None);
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
                (0, 0, 0)
            );
        }

        #[test]
        fn jump_and_jump_to_preserve_wrapped_line_offsets() {
            let mut grid = standalone_grid(4, 2, 0);
            for (row, bytes) in [(0, b"abxa"), (1, b"bcxd")] {
                for (column, &byte) in bytes
                    .iter()
                    .enumerate()
                {
                    set_cell(
                        &mut grid,
                        column as u32,
                        row,
                        &Cell {
                            character: Utf8Char::from_byte(byte),
                            ..Cell::default()
                        },
                    );
                }
            }
            grid.line_mut(0)
                .insert_flags(LineFlags::WRAPPED);
            let target = Utf8Char::from_byte(b'x');
            let mut state = CopyModeState::default();
            assert_eq!(state.jump_position(&grid, &target, CopyJump::Forward, false), Some((2, 0)));
            assert_eq!(state.jump_position(&grid, &target, CopyJump::ToForward, false), Some((1, 0)));
            state
                .cursor_mut()
                .position_mut()
                .x = 2;
            assert_eq!(state.jump_position(&grid, &target, CopyJump::Forward, false), Some((2, 1)));
            state
                .cursor_mut()
                .position_mut()
                .y = 1;
            state
                .cursor_mut()
                .position_mut()
                .x = 0;
            assert_eq!(state.jump_position(&grid, &target, CopyJump::Backward, false), Some((2, 0)));
            assert_eq!(state.jump_position(&grid, &target, CopyJump::ToBackward, false), Some((3, 0)));
            grid.line_mut(0)
                .remove_flags(LineFlags::WRAPPED);
            assert_eq!(state.jump_position(&grid, &target, CopyJump::Backward, false), None);
        }
    }

    use super::super::interaction::SearchDirection;
    use super::super::test_support;
    use super::*;
    use crate::emulator::test_support::grid::{
        grid_flags, new_grid, scroll_history, set_cell, set_cells, standalone_grid,
    };
    use crate::emulator::test_support::screen::write_list_is_empty;

    #[test]
    fn scrollbar_scroll_clamps_history_and_stops_dragging_the_selection() {
        let (_core, mut state) = test_support::copy_state(8, 6);
        let mut grid = standalone_grid(8, 12, 0);
        grid.set_history_size(6);
        grid.set_height(6);
        test_support::install_backing(&mut state, &grid);
        state
            .cursor_mut()
            .restore_view(
                Point {
                    x: 3,
                    y: 2,
                },
                1,
            );
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::EndSelection;
        assert!(state.scrollbar_scroll(8));
        assert_eq!(
            (
                state
                    .cursor()
                    .history_offset(),
                state
                    .cursor()
                    .position()
                    .y,
                state
                    .cursor()
                    .desired_column()
                    .0
            ),
            (6, 0, 3)
        );
        assert_eq!(
            state
                .selection()
                .mode()
                .dragging,
            CopyCursorDrag::None
        );
        assert!(state.scrollbar_scroll(-8));
        assert_eq!(
            (
                state
                    .cursor()
                    .history_offset(),
                state
                    .cursor()
                    .position()
                    .y
            ),
            (0, 5)
        );
        state
            .selection_mut()
            .mode_mut()
            .rectangle = true;
        state
            .screen_mut()
            .set_selection(Some(Selection::new(true, ModeKeys::Vi, (1, 0), (3, 5), 0, Cell::default())));
        assert!(!state.scrollbar_scroll(2));
        assert_eq!(
            state
                .cursor()
                .position()
                .x,
            3
        );
    }

    #[test]
    fn scroll_to_row_requires_enough_history_without_moving_the_state() {
        let mut grid = standalone_grid(8, 12, 0);
        grid.set_history_size(6);
        grid.set_height(6);
        let mut state = CopyModeState::default();
        state
            .cursor_mut()
            .restore_view(
                Point {
                    x: 0,
                    y: 3,
                },
                2,
            );
        assert_eq!(state.scroll_to_row(&grid, 1), Some((true, 2)));
        assert_eq!(state.scroll_to_row(&grid, 0), None);
        assert_eq!(state.scroll_to_row(&grid, 5), Some((false, 2)));
        assert_eq!(state.scroll_to_row(&grid, 3), None);
        assert_eq!(
            state
                .cursor()
                .position()
                .y,
            3
        );
    }

    #[test]
    fn refresh_preserves_the_top_row_or_follows_output_and_clamps_trimmed_history() {
        let (_core, mut state) = test_support::copy_state(8, 4);
        let mut grid = standalone_grid(8, 10, 0);
        grid.set_history_size(6);
        grid.set_height(4);
        test_support::install_backing(&mut state, &grid);
        state
            .cursor_mut()
            .restore_view(
                Point {
                    x: 0,
                    y: 1,
                },
                2,
            );
        let top = state.refresh_top();
        assert_eq!(top, 4);
        state.restore_after_refresh(3, false, false);
        assert_eq!(
            (
                state
                    .cursor()
                    .history_offset(),
                state
                    .cursor()
                    .position()
                    .y
            ),
            (3, 1)
        );
        state.restore_after_refresh(7, false, false);
        assert_eq!(
            (
                state
                    .cursor()
                    .history_offset(),
                state
                    .cursor()
                    .position()
                    .y
            ),
            (6, 0)
        );
        state.restore_after_refresh(top, true, true);
        assert_eq!(
            (
                state
                    .cursor()
                    .history_offset(),
                state
                    .cursor()
                    .position()
                    .x,
                state
                    .cursor()
                    .position()
                    .y
            ),
            (0, 0, 3)
        );
        assert_eq!(state.auto_refresh(true), Some(true));
        assert_eq!(state.auto_refresh(false), None);
        state
            .cursor_mut()
            .position_mut()
            .y = 2;
        assert_eq!(state.auto_refresh(true), Some(false));
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::StartSelection;
        assert_eq!(state.auto_refresh(true), None);
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::None;
        let mut selection = Selection::new(false, ModeKeys::Vi, (0, 0), (0, 0), 0, Cell::default());
        selection.set_hidden(true);
        state
            .screen_mut()
            .set_selection(Some(selection));
        assert_eq!(state.auto_refresh(true), None);
        state.scroll_to_offset(7);
        assert_eq!(state.refresh_top(), 0);
        assert_eq!(
            state
                .cursor()
                .history_offset(),
            6
        );
    }

    #[test]
    fn page_scroll_clamps_history_and_corrects_short_lines() {
        let (_core, mut state) = test_support::copy_state(8, 6);
        let mut grid = standalone_grid(8, 12, 0);
        grid.set_history_size(6);
        grid.set_height(6);
        test_support::install_backing(&mut state, &grid);
        state
            .cursor_mut()
            .restore_view(
                Point {
                    x: 3,
                    y: 2,
                },
                1,
            );
        assert!(state.page_scroll(true, false));
        assert_eq!(
            (
                state
                    .cursor()
                    .history_offset(),
                state
                    .cursor()
                    .position()
                    .y,
                state
                    .cursor()
                    .desired_column()
                    .0
            ),
            (5, 2, 3)
        );
        assert!(state.page_scroll(true, true));
        assert_eq!(
            (
                state
                    .cursor()
                    .history_offset(),
                state
                    .cursor()
                    .position()
                    .y
            ),
            (6, 0)
        );
        state.scroll_to_offset(1);
        state
            .cursor_mut()
            .position_mut()
            .y = 4;
        assert!(state.page_scroll(false, true));
        assert_eq!(
            (
                state
                    .cursor()
                    .history_offset(),
                state
                    .cursor()
                    .position()
                    .y
            ),
            (0, 5)
        );
    }

    #[test]
    fn scroll_lines_keeps_oversized_upward_repeat_unchanged() {
        let mut grid = standalone_grid(8, 12, 0);
        grid.set_history_size(6);
        grid.set_height(6);
        let (_core, mut state) = test_support::backed_state(&grid);
        state.scroll_to_offset(2);
        assert_eq!(state.scroll_lines(false, 7), 0);
        assert_eq!(
            state
                .cursor()
                .history_offset(),
            2
        );
        assert_eq!(state.scroll_lines(false, 6), 4);
        assert_eq!(
            state
                .cursor()
                .history_offset(),
            6
        );
        assert_eq!(state.scroll_lines(true, 9), 6);
        assert_eq!(
            state
                .cursor()
                .history_offset(),
            0
        );
    }

    mod algorithm_fixtures {
        use super::*;

        /// Given display dimensions, when the fixture is built, then both screens retain empty mode defaults.
        #[test]
        fn empty_fixture_initializes_display_and_backing_dimensions() {
            for (width, height) in [(1, 1), (8, 4)] {
                // Given / When
                let (_core, state) = test_support::copy_state(width, height);

                // Then
                for grid in [
                    state
                        .screen()
                        .grid(),
                    state
                        .backing()
                        .grid(),
                ] {
                    assert_eq!((grid.width(), grid.height(), grid.history_size()), (width, height, 0));
                    assert_eq!(grid.history_limit(), 0);
                }
                assert_eq!(state.position(), Point::default());
                assert_eq!(state.history_offset(), 0);
                assert_eq!(
                    state
                        .search()
                        .origin(),
                    Some((Point::default(), 0))
                );
                assert_eq!(state.line_numbers(), CopyLineNumberOverride::Off);
            }
        }

        /// Given history, wrapped lines and wide text, when installed by either fixture, then grid metadata survives.
        #[test]
        fn backing_fixtures_preserve_history_flags_and_character_storage() {
            // Given
            let (core, mut state) = test_support::copy_state(8, 3);
            let mut source = new_grid(
                Rc::clone(
                    core.borrow()
                        .mux()
                        .widths(),
                ),
                Rc::clone(
                    core.borrow()
                        .formats()
                        .characters(),
                ),
                8,
                3,
                20,
            );
            set_cells(&mut source, 0, 0, &Cell::default(), b"history");
            source
                .line_mut(0)
                .insert_flags(LineFlags::WRAPPED);
            scroll_history(
                &mut source,
                core.borrow()
                    .history_clock(),
                Colour::Default,
            );
            set_cell(
                &mut source,
                0,
                2,
                &Cell {
                    character: Utf8Char::from_parts("😀".as_bytes(), 2),
                    ..Cell::default()
                },
            );

            // When
            test_support::install_backing(&mut state, &source);
            let (_backed_core, backed) = test_support::backed_state(&source);

            // Then
            for grid in [
                state
                    .backing()
                    .grid(),
                backed
                    .backing()
                    .grid(),
            ] {
                assert_eq!((grid.width(), grid.height(), grid.history_size()), (8, 3, 1));
                assert_eq!((grid.history_limit(), grid.history_scrolled()), (20, 1));
                assert_eq!(grid_flags(grid), grid_flags(&source));
                assert_eq!(
                    grid.line(0)
                        .flags(),
                    source
                        .line(0)
                        .flags()
                );
                assert_eq!(
                    grid.cell(0, 0)
                        .character
                        .as_bytes(),
                    b"h"
                );
                assert_eq!(
                    grid.cell(0, 2)
                        .character
                        .as_bytes(),
                    "😀".as_bytes()
                );
                assert!(Rc::ptr_eq(grid.character_table(), source.character_table()));
                assert!(Rc::ptr_eq(grid.widths(), source.widths()));
            }
            assert_eq!(
                (
                    state
                        .screen()
                        .grid()
                        .width(),
                    state
                        .screen()
                        .grid()
                        .height()
                ),
                (8, 3)
            );
            assert!(write_list_is_empty(backed.screen()));
            assert_eq!(
                backed
                    .screen()
                    .cursor(),
                Point::default()
            );
            assert_eq!(backed.position(), Point::default());
            assert_eq!(backed.history_offset(), 0);
        }
    }

    mod backing_projection {
        use super::*;

        /// Given history and a blank tail, when cloned with trimming, then history and the clamped cursor survive.
        #[test]
        fn trimmed_clone_preserves_history_and_clamps_the_cursor() {
            // Given
            let (core, state) = test_support::copy_state(8, 1);
            let ui = core.borrow();
            let mut source = Screen::default();
            source.init(ui.screen_resources(), 8, 4, 20);
            set_cells(source.grid_mut(), 0, 0, &Cell::default(), b"history");
            scroll_history(source.grid_mut(), ui.history_clock(), Colour::Default);
            set_cells(source.grid_mut(), 0, 1, &Cell::default(), b"visible");
            source.set_cursor(Point {
                x: 5,
                y: 3,
            });

            // When
            let (backing, cursor) = state.clone_backing(ui.screen_resources(), &source, true, false);

            // Then
            let grid = backing.grid();
            assert_eq!((grid.width(), grid.height(), grid.history_size()), (8, 1, 1));
            assert_eq!((grid.history_limit(), grid.history_scrolled()), (20, 1));
            assert!(grid_flags(grid).contains(GridFlags::HISTORY));
            assert_eq!(
                grid.cell(0, 0)
                    .character
                    .as_bytes(),
                b"h"
            );
            assert_eq!(
                grid.cell(0, 1)
                    .character
                    .as_bytes(),
                b"v"
            );
            assert_eq!(
                backing.cursor(),
                Point {
                    x: 0,
                    y: 0
                }
            );
            assert_eq!(cursor, (0, 1));
            assert_eq!(
                source.cursor(),
                Point {
                    x: 5,
                    y: 3
                }
            );
        }

        /// Given an unchanged grid shape, when new history arrives, then incremental sync copies it and the cursor.
        #[test]
        fn incremental_sync_copies_new_history_and_cursor() {
            // Given
            let (core, mut state) = test_support::copy_state(8, 3);
            let ui = core.borrow();
            let mut source = Screen::default();
            source.init(ui.screen_resources(), 8, 3, 20);
            set_cells(source.grid_mut(), 0, 0, &Cell::default(), b"first");
            let (backing, _) = state.clone_backing(ui.screen_resources(), &source, false, false);
            state.replace_backing(backing);
            state.sync_snapshot(source.grid());
            scroll_history(source.grid_mut(), ui.history_clock(), Colour::Default);
            source.set_cursor(Point {
                x: 4,
                y: 2,
            });

            // When
            let synchronized = state.sync_backing(&source);

            // Then
            assert!(synchronized);
            let grid = state
                .backing()
                .grid();
            assert_eq!((grid.height(), grid.history_size(), grid.history_scrolled()), (3, 1, 1));
            assert_eq!(
                grid.cell(0, 0)
                    .character
                    .as_bytes(),
                b"f"
            );
            assert_eq!(
                state
                    .backing()
                    .cursor(),
                source.cursor()
            );
        }

        /// Given a resized source, when incremental sync is attempted, then the backing is left intact.
        #[test]
        fn changed_dimensions_reject_incremental_sync() {
            // Given
            let (core, mut state) = test_support::copy_state(8, 3);
            let mut source = Screen::default();
            source.init(
                core.borrow()
                    .screen_resources(),
                9,
                3,
                20,
            );

            // When / Then
            assert!(!state.sync_backing(&source));
            assert_eq!(
                state
                    .backing()
                    .grid()
                    .width(),
                8
            );
            assert_eq!(
                state
                    .backing()
                    .cursor(),
                Point::default()
            );
        }
    }

    mod construction {
        use super::*;

        /// Given independent display and backing screens, when configuring refresh and presentation,
        /// then the backing and cursor survive those mode-only changes.
        #[test]
        fn presentation_changes_leave_backing_and_cursor_intact() {
            // Given
            let (_core, mut state) = test_support::copy_state(8, 4);
            state
                .cursor_mut()
                .restore_view(
                    Point {
                        x: 2,
                        y: 3,
                    },
                    0,
                );
            state
                .backing
                .set_cursor_x(6);

            // When
            state.start_refresh();
            state.set_line_numbers(CopyLineNumberOverride::Forced);
            state.set_hide_position(true);
            state.set_scroll_exit(true);
            state.set_recentre(CopyRecentreState::Middle, 2);
            state.finish_refresh();

            // Then
            assert!(!state.refresh_pending());
            assert_eq!(state.line_numbers, CopyLineNumberOverride::Forced);
            assert!(state.hides_position());
            assert!(state.scroll_exit);
            assert_eq!((state.recentre_state, state.recentre_line), (CopyRecentreState::Middle, 2));
            assert_eq!(
                state
                    .backing
                    .cursor_x(),
                6
            );
            assert_eq!(
                state
                    .screen()
                    .cursor_x(),
                0
            );
            assert_eq!(
                state.position(),
                Point {
                    x: 2,
                    y: 3
                }
            );
        }

        /// The fields shared by an empty state and a newly installed copy/view mode.
        fn assert_empty_components(state: &CopyModeState) {
            assert_eq!(
                state
                    .backing
                    .cursor_x(),
                0
            );
            assert_eq!(
                state
                    .backing
                    .cursor_y(),
                0
            );
            assert_eq!(state.backing_written, 0);
            assert!(
                state
                    .ictx
                    .is_none()
            );
            assert_eq!([state.sync_added, state.sync_collected, state.sync_generation], [0; 3]);
            assert!(!state.viewmode);
            assert_eq!(
                state
                    .cursor()
                    .position(),
                Point::default()
            );
            assert_eq!(
                state
                    .cursor()
                    .history_offset(),
                0
            );
            assert_eq!(
                state
                    .cursor()
                    .desired_column(),
                (0, 0)
            );
            assert_eq!(
                state
                    .selection()
                    .start(),
                Point::default()
            );
            assert_eq!(
                state
                    .selection()
                    .end(),
                Point::default()
            );
            assert_eq!(
                state
                    .selection()
                    .original_start(),
                Point::default()
            );
            assert_eq!(
                state
                    .selection()
                    .original_end(),
                Point::default()
            );
            assert_eq!(
                state
                    .selection()
                    .anchor(),
                Point::default()
            );
            assert_eq!(
                state
                    .selection()
                    .mode()
                    .dragging,
                CopyCursorDrag::None
            );
            assert_eq!(
                state
                    .selection()
                    .mode()
                    .line,
                CopyLineSelection::None
            );
            assert!(
                !state
                    .selection()
                    .mode()
                    .rectangle
            );
            assert!(!state.scroll_exit);
            assert!(!state.hide_position);
            assert_eq!(
                state
                    .selection()
                    .mode()
                    .unit,
                CopySelectionUnit::Char
            );
            assert_eq!(state.recentre_state, CopyRecentreState::Top);
            assert_eq!(state.recentre_line, 0);
            assert!(
                state
                    .selection()
                    .separators()
                    .is_none()
            );
            assert_eq!(
                state
                    .jump()
                    .repeat(false),
                None
            );
            assert_eq!(
                state
                    .jump()
                    .mark(),
                Point::default()
            );
            assert!(
                !state
                    .jump()
                    .mark_visible()
            );
            let search = state.search();
            assert_eq!(search.last_search(), None);
            assert_eq!(search.text(), None);
            assert!(!search.regex());
            assert_eq!(search.direction(), SearchDirection::Backward);
            assert!(!search.has_marks());
            assert_eq!(search.counts(), (None, false));
            assert!(!search.timed_out());
            assert!(!state.refresh_active);
        }

        /// Given no mode resources, when defaulted, then every state field retains its empty value.
        #[test]
        fn defaults_keep_empty_components_and_zero_search_coordinates() {
            // Given / When
            let state = CopyModeState::default();

            // Then
            assert_empty_components(&state);
            assert_eq!(state.modekeys, ModeKeys::Emacs);
            assert_eq!(state.line_numbers, CopyLineNumberOverride::Off);
            assert_eq!(
                state
                    .search
                    .origin(),
                Some((Point::default(), 0))
            );
            assert_eq!(state.drag_deadline_order, None);
            assert_eq!(state.refresh_deadline_order, None);
            assert_eq!(
                state
                    .screen()
                    .cursor(),
                Point::default()
            );
            assert!(
                state
                    .screen()
                    .title()
                    .is_empty()
            );
            assert!(
                state
                    .screen()
                    .selection()
                    .is_none()
            );
            assert!(
                state
                    .screen()
                    .hyperlinks()
                    .is_none()
            );
            assert!(write_list_is_empty(state.screen()));
            assert!(
                state
                    .screen()
                    .mode()
                    .is_empty()
            );
        }

        /// Given the common mode initializer, when installed, then search sentinels differ from Default only
        /// where the initializer explicitly overrides them; the display and deadline orders are retained.
        #[test]
        fn mode_initialization_keeps_display_orders_and_search_sentinels() {
            // Given
            let (core, fixture) = test_support::copy_state(8, 4);
            let deadlines = core
                .borrow()
                .mux()
                .deadlines();
            let drag_order = deadlines.new_deadline_order();
            let refresh_order = deadlines.new_deadline_order();

            // When
            let state = CopyModeState::new(
                *fixture
                    .screen
                    .unwrap(),
                ModeKeys::Vi,
                [drag_order, refresh_order],
                false,
            );

            // Then
            assert_empty_components(&state);
            assert_eq!(state.modekeys, ModeKeys::Vi);
            assert_eq!(state.line_numbers, CopyLineNumberOverride::Configured);
            assert_eq!(
                state
                    .search
                    .origin(),
                None
            );
            assert_eq!(state.drag_deadline_order, Some(drag_order));
            assert_eq!(state.refresh_deadline_order, Some(refresh_order));
            assert_eq!(
                (
                    state
                        .screen()
                        .grid()
                        .width(),
                    state
                        .screen()
                        .grid()
                        .height()
                ),
                (8, 4)
            );
        }
    }
}
