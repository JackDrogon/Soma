use bstr::{BString, ByteSlice};
use soma_emulator::grid::grid::Grid;
use soma_emulator::grid::grid_reader::GridReader;
use soma_emulator::screen::screen::Screen;
use soma_emulator::screen::selection::Selection;
use soma_format::format_tree::{FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::style_options::apply_style;
use soma_kernel::cell::{Cell, CellFlags};
use soma_kernel::geometry::Point;
use soma_kernel::option_choices::ModeKeys;

use super::copy_cursor::{CopyCursor, window_copy_update_cursor_ctx};
use super::copy_mode_state::CopyModeState;
use super::copy_render_state::window_copy_redraw_lines_ctx;
use super::interaction::{CopyCursorDrag, CopyLineSelection, CopySelectionUnit};
use super::mode::window_copy_mode_is_current;
use crate::mode::mode_ctx::ModeCtx;

/// Selection flags copied into command and render decisions without retaining a state borrow.
/// Mirrors selection flags in `struct window_copy_mode_data`; dragging names the moving absolute endpoint.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CopySelectionMode {
    /// Endpoint that follows cursor movement, or neither for a stopped selection.
    pub dragging: CopyCursorDrag,
    /// Whole-line selection orientation, or no whole-line selection.
    pub line: CopyLineSelection,
    /// Whether selection uses a fixed column range across rows instead of a linear text range.
    pub rectangle: bool,
    /// Character, word or line granularity used when extending from the anchor.
    pub unit: CopySelectionUnit,
}

/// Absolute selection endpoints, unit anchors and the separators used by word selection.
/// Owned by one copy/view instance; word mode requires saved separators before synchronization.
/// Mirrors the selection fields of `struct window_copy_mode_data`; endpoint order may be reversed.
#[derive(Default)]
pub struct CopySelection {
    start: Point,
    end: Point,
    original_start: Point,
    original_end: Point,
    anchor: Point,
    mode: CopySelectionMode,
    separators: Option<Box<BString>>,
}

/// An absolute selection endpoint's position relative to the current visible screen.
/// Projection retains this classification after clipping coordinates, so wholly offscreen selections can hide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CopyRelativePosition {
    Above,
    OnScreen,
    Below,
}

/// Owned result of expanding an existing selection to logical lines before applying viewport/output effects.
/// An optional cursor uses absolute backing coordinates; stopped selections instead request selection reprojection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineSelectionUpdate {
    /// Optional destination column and absolute backing row after expanding to whole lines.
    pub cursor: Option<(u32, u32)>,
    /// Whether the caller must refresh the projected selection after applying any cursor move.
    pub update_selection: bool,
}

/// Projected viewport endpoints detached from selection-state borrows for style evaluation.
/// Columns exclude the line-number gutter until the caller adjusts them; rows are clipped to the display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VisibleSelection {
    pub start: (u32, u32),
    pub end: (u32, u32),
}

/// Owned mouse-drag decision applied only after releasing the selection-state borrow.
/// Cursor coordinates are viewport-relative and exclude the gutter; unit describes whether word/line dragging survives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseSelectionStart {
    /// Mouse-selected column and viewport row, excluding the line-number gutter.
    pub cursor: (u32, u32),
    /// Selection granularity retained or chosen for the new drag.
    pub unit: CopySelectionUnit,
    /// `None` starts a new selection; `Some(CopyCursorDrag::None)` retains a unit selection without choosing an endpoint.
    pub endpoint: Option<CopyCursorDrag>,
}

impl CopySelection {
    /// The selection's first endpoint in absolute backing-grid cell coordinates; endpoints may be reversed.
    pub fn start(&self) -> Point {
        self.start
    }
    /// The selection's second endpoint in absolute backing-grid cell coordinates.
    pub fn end(&self) -> Point {
        self.end
    }
    /// The saved first unit endpoint used when a word/line drag crosses its anchor.
    pub fn original_start(&self) -> Point {
        self.original_start
    }
    /// Exclusively borrows the saved first unit endpoint in absolute backing-grid coordinates.
    pub fn original_start_mut(&mut self) -> &mut Point {
        &mut self.original_start
    }
    /// The saved second unit endpoint used when a word/line drag crosses its anchor.
    pub fn original_end(&self) -> Point {
        self.original_end
    }
    /// Exclusively borrows the saved second unit endpoint in absolute backing-grid coordinates.
    pub fn original_end_mut(&mut self) -> &mut Point {
        &mut self.original_end
    }
    /// The absolute backing-grid anchor around which a unit selection expands.
    pub fn anchor(&self) -> Point {
        self.anchor
    }
    /// Exclusively borrows the absolute unit-selection anchor without moving either endpoint.
    pub fn anchor_mut(&mut self) -> &mut Point {
        &mut self.anchor
    }
    /// Copies drag, line, rectangle and selection-unit policy for use after the state borrow ends.
    pub fn mode(&self) -> CopySelectionMode {
        self.mode
    }
    /// Exclusively borrows selection policy; callers perform any required screen reprojection afterward.
    pub fn mode_mut(&mut self) -> &mut CopySelectionMode {
        &mut self.mode
    }
    /// Borrows the captured word separators; `None` means word selection has not captured them yet.
    pub fn separators(&self) -> Option<&BString> {
        self.separators
            .as_deref()
    }

    /// Own the session's word-separator snapshot before entering word selection, reusing its existing box.
    pub fn set_word_separators(&mut self, separators: BString) {
        match &mut self.separators {
            Some(saved) => **saved = separators,
            None => self.separators = Some(Box::new(separators)),
        }
    }

    /// Anchor both endpoints at an absolute backing position and begin dragging the end endpoint.
    /// Leave rectangle and unit policy unchanged. State portion of `window_copy_start_selection()`.
    pub(super) fn start_at(&mut self, position: Point) {
        self.start = position;
        self.end = position;
        self.mode
            .dragging = CopyCursorDrag::EndSelection;
    }

    /// Restores both absolute backing endpoints without changing drag/unit policy or repainting.
    pub fn restore_endpoints(&mut self, start: Point, end: Point) {
        self.start = start;
        self.end = end;
    }

    /// Project an absolute endpoint into the viewport and classify it above, below or on screen.
    /// Offscreen endpoints clamp to edge rows; nonrectangles also clamp columns to line edges.
    /// Requires positive display dimensions. Port of `window_copy_adjust_selection()`.
    pub(super) fn project(
        &self,
        screen: &Screen,
        screen_top: u32,
        mut x: u32,
        mut y: u32,
    ) -> (CopyRelativePosition, u32, u32) {
        let screen_grid = screen.grid();
        let relative_position;
        if y < screen_top {
            relative_position = CopyRelativePosition::Above;
            if !self
                .mode
                .rectangle
            {
                x = 0;
            }
            y = 0;
        } else if y >= screen_top + screen_grid.height() {
            relative_position = CopyRelativePosition::Below;
            if !self
                .mode
                .rectangle
            {
                x = screen_grid.width() - 1;
            }
            y = screen_grid.height() - 1;
        } else {
            relative_position = CopyRelativePosition::OnScreen;
            y -= screen_top;
        }
        (relative_position, x, y)
    }

    /// Move the requested selection endpoint to the cursor, translating its viewport row into backing coordinates.
    /// Word/line units may switch the moving end around their anchor and restore the fixed original endpoint.
    /// `no_reset` skips that unit expansion; word mode requires saved separators. No screen output occurs.
    /// Port of `window_copy_synchronize_cursor_end()`.
    ///
    /// # Panics
    /// Word selection must have captured its separators, including when `no_reset` is set.
    pub(super) fn synchronize_cursor_end(
        &mut self,
        cursor: &CopyCursor,
        grid: &Grid,
        vi_mode: bool,
        mut begin: bool,
        no_reset: bool,
    ) {
        // Step 1: translate the viewport cursor before comparing it with absolute unit anchors.
        let position = cursor.position();
        let mut x = position.x;
        let mut y = cursor.visible_row(grid, position.y);
        let anchor = self.anchor;
        // Step 2: expand the moving unit edge and restore the opposite saved endpoint.
        match self
            .mode
            .unit
        {
            CopySelectionUnit::Word => {
                let separators = self
                    .separators
                    .as_deref()
                    .expect("word selection has separators");
                if !no_reset && (anchor.y, anchor.x) > (y, x) {
                    (x, y) = cursor.previous_word_position(grid, separators.as_bstr(), false, true);
                    begin = true;
                    self.end = self.original_end;
                } else if !no_reset {
                    begin = false;
                    if x >= grid.line_length(y) || grid.in_set(x + 1, y, GridReader::WHITESPACE) == 0 {
                        (x, y) = cursor.next_word_end_position(grid, separators.as_bstr(), vi_mode);
                    }
                    self.start = self.original_start;
                }
            }
            CopySelectionUnit::Line if !no_reset => {
                begin = false;
                if anchor.y > y {
                    x = 0;
                    begin = true;
                    self.end = self.original_end;
                } else {
                    if y < self
                        .original_end
                        .y
                    {
                        y = self
                            .original_end
                            .y;
                    }
                    x = grid.line_length(y);
                    self.start = self.original_start;
                }
            }
            CopySelectionUnit::Line | CopySelectionUnit::Char => {}
        }
        // Step 3: commit just the chosen endpoint; character/no-reset paths keep their original choice.
        if begin {
            self.start = Point {
                x,
                y,
            };
        } else {
            self.end = Point {
                x,
                y,
            };
        }
    }

    /// Synchronize only the actively dragged endpoint using current unit and Vi/Emacs rules.
    /// A stopped selection is unchanged; `no_reset` preserves unit anchors. Port of `window_copy_synchronize_cursor()`.
    pub(super) fn synchronize_cursor(
        &mut self,
        cursor: &CopyCursor,
        grid: &Grid,
        vi_mode: bool,
        no_reset: bool,
    ) {
        match self
            .mode
            .dragging
        {
            CopyCursorDrag::EndSelection => self.synchronize_cursor_end(cursor, grid, vi_mode, false, no_reset),
            CopyCursorDrag::StartSelection => self.synchronize_cursor_end(cursor, grid, vi_mode, true, no_reset),
            CopyCursorDrag::None => {}
        }
    }
    /// Synchronize the moving endpoint and project both endpoints into the current viewport.
    /// If both lie outside on the same side, hide any screen selection and return `None`; otherwise return clipped endpoints.
    /// Requires cursor/backing-consistent offset and word separators in word mode; no output occurs.
    /// Projection portion of `window_copy_set_selection()`.
    pub(super) fn synchronize_selection(
        &mut self,
        screen: &mut Screen,
        cursor: &CopyCursor,
        grid: &Grid,
        vi_mode: bool,
        no_reset: bool,
    ) -> Option<VisibleSelection> {
        self.synchronize_cursor(cursor, grid, vi_mode, no_reset);
        let screen_top = grid.history_size() - cursor.history_offset();
        let (start_position, start_x, start_y) = self.project(
            screen,
            screen_top,
            self.start
                .x,
            self.start
                .y,
        );
        let (end_position, end_x, end_y) = self.project(
            screen,
            screen_top,
            self.end
                .x,
            self.end
                .y,
        );
        if start_position == end_position && start_position != CopyRelativePosition::OnScreen {
            if let Some(selection) = screen.selection_mut() {
                selection.set_hidden(true);
            }
            return None;
        }
        Some(VisibleSelection {
            start: (start_x, start_y),
            end: (end_x, end_y),
        })
    }

    /// Install the prepared screen selection and compute a rectangular redraw interval when requested.
    /// Return `(first_viewport_row, row_count)` spanning fixed endpoint and cursor only for a redrawable rectangle.
    /// Other modes return `None` after installation. State portion of `window_copy_set_selection()`.
    pub(super) fn apply_selection(
        &mut self,
        screen: &mut Screen,
        cursor: &CopyCursor,
        selection: Selection,
        may_redraw: bool,
    ) -> Option<(u32, u32)> {
        let start_y = selection.start_y();
        let end_y = selection.end_y();
        screen.set_selection(Some(selection));
        if !self
            .mode
            .rectangle
            || !may_redraw
        {
            return None;
        }
        let fixed_y = if self
            .mode
            .dragging
            == CopyCursorDrag::EndSelection
        {
            start_y
        } else {
            end_y
        };
        let first_y = fixed_y.min(
            cursor
                .position()
                .y,
        );
        Some((
            first_y,
            fixed_y.max(
                cursor
                    .position()
                    .y,
            ) - first_y
                + 1,
        ))
    }

    /// Choose the hit endpoint/unit from an already gutter-adjusted viewport cursor and endpoint hit classification.
    /// Reset line/word units to characters for endpoint hits, new selections or hits outside the original unit.
    /// Return a detached decision without moving the cursor or drawing. State portion of `window_copy_start_drag()`.
    pub(super) fn start_mouse_selection(
        &mut self,
        grid: &Grid,
        view: &CopyCursor,
        cursor: (u32, u32),
        selection_position: Option<(bool, bool)>,
    ) -> MouseSelectionStart {
        let endpoint = match selection_position {
            Some((true, _)) => Some(CopyCursorDrag::StartSelection),
            Some((_, true)) => Some(CopyCursorDrag::EndSelection),
            Some((false, false)) => Some(CopyCursorDrag::None),
            None => None,
        };
        let (column, row) = cursor;
        if matches!(endpoint, Some(CopyCursorDrag::StartSelection | CopyCursorDrag::EndSelection))
            || endpoint.is_none()
            || column
                < self
                    .original_start
                    .x
            || column
                > self
                    .original_end
                    .x
            || view.visible_row(grid, row)
                != self
                    .original_start
                    .y
        {
            self.mode
                .line = CopyLineSelection::None;
            self.mode
                .unit = CopySelectionUnit::Char;
        }
        MouseSelectionStart {
            cursor,
            unit: self
                .mode
                .unit,
            endpoint,
        }
    }

    /// Compute the previous word boundary for drag start and translate it back to a viewport row.
    /// Return `None` without saved separators; a word starting above the viewport retains translated wrapping arithmetic.
    pub(super) fn word_drag_cursor(&self, cursor: &CopyCursor, grid: &Grid) -> Option<(u32, u32)> {
        let separators = self.separators()?;
        let (column, row) = cursor.previous_word_position(grid, separators.as_bstr(), false, true);
        // A word beginning on a prior wrapped row lies above the visible screen.
        Some((column, row.wrapping_sub(grid.history_size() - cursor.history_offset())))
    }

    /// Choose upward (`true`) or downward (`false`) auto-scroll at the first/last viewport row.
    /// Interior rows return `None`; height must be positive and the top edge wins for a one-row display.
    pub fn drag_edge(mouse_y: u32, height: u32) -> Option<bool> {
        if mouse_y == 0 {
            Some(true)
        } else if mouse_y == height - 1 {
            Some(false)
        } else {
            None
        }
    }

    /// Permit edge auto-scroll after vertical cursor motion or no horizontal change, not horizontal-only motion.
    /// Return the edge direction or `None`; this only decides, without arming a deadline or scrolling.
    pub(super) fn drag_scroll_direction(
        &self,
        cursor: &CopyCursor,
        old_cursor: (u32, u32),
        mouse_y: u32,
        height: u32,
    ) -> Option<bool> {
        if old_cursor.1
            != cursor
                .position()
                .y
            || old_cursor.0
                == cursor
                    .position()
                    .x
        {
            Self::drag_edge(mouse_y, height)
        } else {
            None
        }
    }

    /// Remove screen selection and reset dragging/line/unit policy, preserving rectangle mode.
    /// Return a viewport cursor correction only when its column exceeds the backing line's Vi/Emacs limit.
    /// Requires a backing-consistent cursor; no output occurs. Port of `window_copy_clear_selection()`.
    pub(super) fn clear_selection(
        &mut self,
        screen: &mut Screen,
        cursor: &CopyCursor,
        grid: &Grid,
        vi_mode: bool,
    ) -> Option<(u32, u32)> {
        screen.set_selection(None);
        self.mode
            .dragging = CopyCursorDrag::None;
        self.mode
            .line = CopyLineSelection::None;
        self.mode
            .unit = CopySelectionUnit::Char;
        let absolute_y = cursor.visible_row(
            grid,
            cursor
                .position()
                .y,
        );
        let cursor_limit = CopyCursor::limit(
            grid,
            absolute_y,
            self.mode
                .rectangle,
            vi_mode,
        );
        (cursor
            .position()
            .x
            > cursor_limit)
            .then_some((
                cursor_limit,
                cursor
                    .position()
                    .y,
            ))
    }

    /// Swap line direction and dragged endpoint, moving/clamping cursor and history offset to the newly active end.
    /// Return `false` without mutation when no screen or line selection exists; otherwise return `true` without drawing.
    /// Port of `window_copy_other_end()`.
    pub(super) fn other_end(
        &mut self,
        screen: &Screen,
        cursor: &mut CopyCursor,
        grid: &Grid,
        vi_mode: bool,
    ) -> bool {
        // Step 1: require a selection before reversing its line and drag direction.
        if screen
            .selection()
            .is_none()
            && self
                .mode
                .line
                == CopyLineSelection::None
        {
            return false;
        }
        let mode = &mut self.mode;
        mode.line = match mode.line {
            CopyLineSelection::LeftRight => CopyLineSelection::RightLeft,
            CopyLineSelection::RightLeft => CopyLineSelection::LeftRight,
            CopyLineSelection::None => CopyLineSelection::None,
        };
        mode.dragging = match mode.dragging {
            CopyCursorDrag::None | CopyCursorDrag::StartSelection => CopyCursorDrag::EndSelection,
            CopyCursorDrag::EndSelection => CopyCursorDrag::StartSelection,
        };
        // Step 2: expose the newly moving absolute endpoint, preserving the upstream bottom-edge test.
        let endpoint = if mode.dragging == CopyCursorDrag::StartSelection {
            self.start
        } else {
            self.end
        };
        let Point {
            x,
            y,
        } = endpoint;
        cursor
            .position_mut()
            .x = x;
        let height = screen
            .grid()
            .height();
        let top = grid.history_size() - cursor.history_offset();
        if y < top {
            cursor.scroll_to_offset(grid.history_size() - y);
            cursor
                .position_mut()
                .y = 0;
        } else if y > top + height {
            // A retained endpoint after history trimming can lie beyond the new grid end.
            cursor.scroll_to_offset((grid.history_size() + height - 1).wrapping_sub(y));
            cursor
                .position_mut()
                .y = height - 1;
        } else {
            cursor
                .position_mut()
                .y = y - top;
        }
        // Step 3: clamp the resulting column under the current rectangle and Vi/Emacs policy.
        let limit = CopyCursor::limit(
            grid,
            cursor.visible_row(
                grid,
                cursor
                    .position()
                    .y,
            ),
            self.mode
                .rectangle,
            vi_mode,
        );
        cursor
            .position_mut()
            .x = cursor
            .position()
            .x
            .min(limit);
        true
    }

    /// Set rectangle policy and compute a viewport cursor correction if the new line limit excludes its column.
    /// Return `None` when no correction is needed; leave cursor movement and repaint to the caller.
    /// State portion of `window_copy_rectangle_set()`.
    pub(super) fn set_rectangle(
        &mut self,
        cursor: &CopyCursor,
        grid: &Grid,
        enabled: bool,
        vi_mode: bool,
    ) -> Option<(u32, u32)> {
        self.mode
            .rectangle = enabled;
        let limit = CopyCursor::limit(
            grid,
            cursor.visible_row(
                grid,
                cursor
                    .position()
                    .y,
            ),
            enabled,
            vi_mode,
        );
        (cursor
            .position()
            .x
            > limit)
            .then_some((
                limit,
                cursor
                    .position()
                    .y,
            ))
    }

    /// Expand an existing selection to word or logical-line boundaries and preserve its fixed anchor.
    /// Without a screen selection return `None` after changing the unit; otherwise clear rectangle mode and return
    /// an absolute cursor target for dragging, or a selection-update request for stopped selection.
    /// State portion of `window_copy_cmd_selection_mode()`.
    ///
    /// # Panics
    /// Word selection with an existing screen selection requires saved word separators.
    pub(super) fn select_unit(
        &mut self,
        screen: &Screen,
        cursor: &CopyCursor,
        grid: &Grid,
        unit: CopySelectionUnit,
        vi_mode: bool,
    ) -> Option<LineSelectionUpdate> {
        // Step 1: change the unit even without a selection, and retain the fixed endpoint when one exists.
        self.mode
            .unit = unit;
        screen.selection()?;
        let fixed = if self
            .mode
            .dragging
            == CopyCursorDrag::StartSelection
        {
            self.end
        } else {
            self.start
        };
        // Step 2: expand in backing order, then save both boundaries for future anchor crossings.
        let (start, end) = self.expanded_unit_bounds(grid, unit, vi_mode);
        self.mode
            .rectangle = false;
        self.restore_endpoints(start, end);
        self.original_start = start;
        self.original_end = end;
        self.anchor = fixed;
        // Step 3: choose the moving edge without producing output inside the state borrow.
        let cursor_y = cursor.visible_row(
            grid,
            cursor
                .position()
                .y,
        );
        let cursor = if self
            .mode
            .dragging
            != CopyCursorDrag::None
            && (
                cursor_y,
                cursor
                    .position()
                    .x,
            ) < (fixed.y, fixed.x)
        {
            self.mode
                .line = CopyLineSelection::RightLeft;
            self.mode
                .dragging = CopyCursorDrag::StartSelection;
            Some((start.x, start.y))
        } else {
            self.mode
                .line = CopyLineSelection::LeftRight;
            if self
                .mode
                .dragging
                == CopyCursorDrag::None
            {
                None
            } else {
                self.mode
                    .dragging = CopyCursorDrag::EndSelection;
                let x = if unit == CopySelectionUnit::Line {
                    CopyCursor::limit(grid, end.y, false, vi_mode)
                } else {
                    end.x
                };
                Some((x, end.y))
            }
        };
        Some(LineSelectionUpdate {
            cursor,
            update_selection: self
                .mode
                .dragging
                == CopyCursorDrag::None
                || unit == CopySelectionUnit::Word,
        })
    }

    /// Expands ordered selection endpoints to word or logical-line boundaries without mutating state.
    /// Boundary phase of `window_copy_cmd_selection_mode()`; Vi word ends remain inclusive.
    ///
    /// # Panics
    /// Word mode requires separators captured before entering this phase.
    fn expanded_unit_bounds(&self, grid: &Grid, unit: CopySelectionUnit, vi_mode: bool) -> (Point, Point) {
        let start = self.start;
        let end = self.end;
        let (start, end) = if (end.y, end.x) < (start.y, start.x) {
            (end, start)
        } else {
            (start, end)
        };
        let mut reader = GridReader::new(grid, start.x, start.y);
        if unit == CopySelectionUnit::Word {
            reader.cursor_previous_word(
                self.separators()
                    .expect("word selection has separators"),
                false,
                true,
            );
        } else {
            reader.cursor_start_of_line(true);
        }
        let (start_x, start_y) = reader.cursor();
        let mut reader = GridReader::new(grid, end.x, end.y);
        if unit == CopySelectionUnit::Word {
            reader.cursor_next_word_end(
                self.separators()
                    .expect("word selection has separators"),
            );
            if vi_mode {
                reader.cursor_left(true);
            }
        } else {
            reader.cursor_end_of_line(true, false);
        }
        let (end_x, end_y) = reader.cursor();
        (
            Point {
                x: start_x,
                y: start_y,
            },
            Point {
                x: end_x,
                y: end_y,
            },
        )
    }

    /// Starts forward, nonrectangular unit selection at an absolute cursor anchor without drawing.
    /// Shared initialization of `window_copy_cmd_select_line()` and `window_copy_cmd_select_word()`.
    pub fn begin_unit(&mut self, unit: CopySelectionUnit, anchor: Point) {
        self.mode
            .line = CopyLineSelection::LeftRight;
        self.mode
            .rectangle = false;
        self.mode
            .unit = unit;
        self.anchor = anchor;
    }
}

/// Synchronize endpoints, resolve selection style and install a gutter-adjusted viewport selection in that order.
/// Style formats may reenter, so no state borrow spans evaluation and a replaced mode returns `false`.
/// Entirely offscreen selections also return `false`; successful installation may redraw rectangles and returns `true`.
/// `no_reset` preserves unit anchors. Port of `window_copy_set_selection()`.
pub fn window_copy_set_selection_ctx(context: &mut ModeCtx<'_>, may_redraw: bool, no_reset: bool) -> bool {
    let owner = context.window_owner();
    let input = context.input();
    let state = context.state::<CopyModeState>();
    let vi_mode = ModeKeys::from(
        input
            .options(owner)
            .number(b"mode-keys"),
    ) == ModeKeys::Vi;
    let visible = {
        let mut data = state.borrow_mut();
        data.synchronize_selection(vi_mode, no_reset)
    };
    let Some(visible) = visible else {
        return false;
    };

    let mut cell = Cell::default();
    let mut format =
        FormatTree::new_with_defaults(input.formats(), None, None, None, None, Some(context.pane_key()));
    apply_style(&mut cell, input.options(owner), b"copy-mode-selection-style", Some(&mut format), || {
        FormatTree::new_no_jobs(input.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
    });
    cell.flags
        .insert(CellFlags::NO_PALETTE);
    if !window_copy_mode_is_current(context) {
        return false;
    }

    let (visible, clip_x) = {
        let data = state.borrow();
        data.selection_for_display(visible, input.options(owner))
    };
    let redraw = state
        .borrow_mut()
        .apply_selection(visible, cell, clip_x, may_redraw);
    if let Some((first_y, line_count)) = redraw {
        window_copy_redraw_lines_ctx(context, first_y, line_count);
    }
    true
}
/// Clear selection policy/display and apply any resulting cursor-column correction outside the state borrow.
/// Does not otherwise repaint. Port of `window_copy_clear_selection()`.
pub fn window_copy_clear_selection_ctx(context: &mut ModeCtx<'_>) {
    let vi_mode = ModeKeys::from(
        context
            .input()
            .options(context.window_owner())
            .number(b"mode-keys"),
    ) == ModeKeys::Vi;
    let state = context.state::<CopyModeState>();
    let cursor = {
        let mut data = state.borrow_mut();
        data.clear_selection(vi_mode)
    };
    if let Some((cursor_x, cursor_y)) = cursor {
        window_copy_update_cursor_ctx(context, cursor_x, cursor_y);
    }
}

#[cfg(test)]
mod tests {
    use soma_config::options::option_owner::OptionOwner;
    use soma_emulator::grid::line::LineFlags;
    #[test]
    fn word_unit_switch_expands_existing_and_stopped_selections() {
        use soma_kernel::cell::Cell;

        use super::super::test_fixtures;
        use super::{CopyCursorDrag, CopySelectionUnit, ModeKeys, Point, Selection};
        let grid = test_fixtures::text_grid(8, b"zero    beta    gamma   ");
        for vi in [false, true] {
            for dragging in [CopyCursorDrag::EndSelection, CopyCursorDrag::None] {
                let (_core, mut data) = test_fixtures::copy_state(8, 3);
                test_fixtures::install_backing(&mut data, &grid);
                data.cursor_mut()
                    .position_mut()
                    .x = 3;
                data.cursor_mut()
                    .position_mut()
                    .y = 1;
                data.selection_mut()
                    .restore_endpoints(
                        Point {
                            x: 2,
                            y: 1,
                        },
                        Point {
                            x: 3,
                            y: 1,
                        },
                    );
                data.selection_mut()
                    .mode_mut()
                    .dragging = dragging;
                data.selection_mut()
                    .set_word_separators(
                        b" ".to_vec()
                            .into(),
                    );
                data.screen_mut()
                    .set_selection(Some(Selection::new(
                        false,
                        ModeKeys::Emacs,
                        (2, 1),
                        (3, 1),
                        0,
                        Cell::default(),
                    )));
                let update = data
                    .select_unit(CopySelectionUnit::Word, vi)
                    .unwrap();
                assert_eq!(
                    data.selection()
                        .start(),
                    Point {
                        x: 0,
                        y: 1
                    }
                );
                assert_eq!(
                    data.selection()
                        .end(),
                    Point {
                        x: if vi { 3 } else { 4 },
                        y: 1
                    }
                );
                assert_eq!(
                    data.selection()
                        .anchor(),
                    Point {
                        x: 2,
                        y: 1
                    }
                );
                assert!(update.update_selection);
                assert_eq!(
                    update.cursor,
                    if dragging == CopyCursorDrag::None {
                        None
                    } else {
                        Some((if vi { 3 } else { 4 }, 1))
                    }
                );
            }
        }
    }
    use soma_text::utf8::utf8_char::Utf8Char;

    use super::super::test_fixtures;
    use super::super::test_fixtures::{history_grid, write_grid_cell};
    use super::*;
    use crate::test_fixtures::standalone_grid;

    mod mouse_mode_target {
        use soma_kernel::mouse::MouseEvent;
        use soma_kernel::mux_id::WindowId;
        use soma_kernel::pane_id::PaneId;
        use soma_kernel::target::ResolvedTarget;

        use crate::test_fixtures::PaneFixture;

        #[test]
        fn mouse_target_snapshot_uses_the_original_registry_borrow() {
            use soma_runtime::runtime_startup;
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let ui = fixture
                .ui()
                .borrow();
            let pane = fixture.pane();
            // An exclusive guard makes any hidden root re-borrow fail, even for a read-only query.
            ui.mux()
                .with_registry_mut(|registry| {
                    let session = registry
                        .first_session_key()
                        .unwrap();
                    let session = registry
                        .session(session)
                        .unwrap();
                    let winlink = session
                        .current_key()
                        .unwrap();
                    let link = registry
                        .winlink(winlink)
                        .unwrap();
                    let window = link
                        .window_key()
                        .unwrap();
                    let expected = ResolvedTarget {
                        session: session.key(),
                        winlink: Some(winlink),
                        window: Some(window),
                        pane: Some(pane),
                        index: None,
                    };
                    let mouse = MouseEvent {
                        valid: true,
                        session_id: Some(session.id()),
                        window_id: Some(
                            registry
                                .window(window)
                                .unwrap()
                                .id(),
                        ),
                        pane_id: Some(
                            registry
                                .pane(pane)
                                .unwrap()
                                .id(),
                        ),
                        ..MouseEvent::default()
                    };
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane));
                    assert_eq!(
                        registry
                            .targets()
                            .mouse_target(&mouse),
                        Some(expected)
                    );
                    assert_eq!(
                        registry
                            .targets()
                            .mouse_target(&MouseEvent {
                                window_id: None,
                                pane_id: None,
                                ..mouse
                            }),
                        Some(expected)
                    );
                    for mouse in [
                        MouseEvent {
                            valid: false,
                            ..mouse
                        },
                        MouseEvent {
                            session_id: None,
                            ..mouse
                        },
                        MouseEvent {
                            window_id: Some(WindowId::new(u32::MAX)),
                            ..mouse
                        },
                        MouseEvent {
                            pane_id: Some(PaneId::new(u32::MAX)),
                            ..mouse
                        },
                    ] {
                        assert_eq!(
                            registry
                                .targets()
                                .mouse_target(&mouse),
                            None
                        );
                    }
                });
        }
    }

    mod endpoint_boundaries {
        use super::*;

        /// Given a selection starting in history, when the dragged cursor moves, then only that endpoint moves
        /// and rectangle projection preserves the original columns above and below the view.
        #[test]
        fn history_endpoints_follow_drag_and_rectangle_projection() {
            // Given
            let (_core, mut state) = test_fixtures::copy_state(8, 3);
            let grid = history_grid(8, 3, 4);
            test_fixtures::install_backing(&mut state, &grid);
            state.scroll_to_offset(2);
            *state
                .cursor_mut()
                .position_mut() = Point {
                x: 3,
                y: 1,
            };
            state.start_selection();

            // When
            *state
                .cursor_mut()
                .position_mut() = Point {
                x: 6,
                y: 2,
            };
            let _ = state.synchronize_selection(false, false);

            // Then
            assert_eq!(
                (
                    state
                        .selection()
                        .start(),
                    state
                        .selection()
                        .end()
                ),
                (
                    Point {
                        x: 3,
                        y: 3
                    },
                    Point {
                        x: 6,
                        y: 4
                    }
                )
            );
            state
                .selection_mut()
                .mode_mut()
                .dragging = CopyCursorDrag::None;
            state
                .selection_mut()
                .restore_endpoints(
                    Point {
                        x: 3,
                        y: 0,
                    },
                    Point {
                        x: 6,
                        y: 6,
                    },
                );
            state
                .selection_mut()
                .mode_mut()
                .rectangle = true;
            assert_eq!(
                state.synchronize_selection(false, false),
                Some(VisibleSelection {
                    start: (3, 0),
                    end: (6, 2),
                })
            );
            state
                .selection_mut()
                .mode_mut()
                .rectangle = false;
            assert_eq!(
                state.synchronize_selection(false, false),
                Some(VisibleSelection {
                    start: (0, 0),
                    end: (7, 2),
                })
            );
        }
    }

    #[test]
    fn selection_projection_hides_offscreen_endpoints_and_clips_crossing_rows() {
        let (_core, mut state) = test_fixtures::copy_state(8, 4);
        let grid = history_grid(8, 4, 6);
        test_fixtures::install_backing(&mut state, &grid);
        state.scroll_to_offset(2);
        state
            .selection_mut()
            .restore_endpoints(
                Point {
                    x: 2,
                    y: 1,
                },
                Point {
                    x: 6,
                    y: 3,
                },
            );
        state.apply_selection(
            VisibleSelection {
                start: (2, 0),
                end: (6, 1),
            },
            Cell::default(),
            0,
            false,
        );
        assert_eq!(state.synchronize_selection(false, false), None);
        assert!(
            state
                .screen()
                .selection()
                .unwrap()
                .selected_cell(&Cell::default())
                .is_none()
        );
        state
            .selection_mut()
            .restore_endpoints(
                Point {
                    x: 2,
                    y: 1,
                },
                Point {
                    x: 6,
                    y: 9,
                },
            );
        assert_eq!(
            state.synchronize_selection(false, false),
            Some(VisibleSelection {
                start: (0, 0),
                end: (7, 3)
            })
        );
        state
            .selection_mut()
            .mode_mut()
            .rectangle = true;
        assert_eq!(
            state.synchronize_selection(false, false),
            Some(VisibleSelection {
                start: (2, 0),
                end: (6, 3)
            })
        );
    }

    #[test]
    fn rectangle_redraw_follows_the_fixed_endpoint_after_cursor_synchronization() {
        let (_core, mut state) = test_fixtures::copy_state(8, 4);
        state
            .selection_mut()
            .start_at(Point {
                x: 1,
                y: 0,
            });
        *state
            .cursor_mut()
            .position_mut() = Point {
            x: 5,
            y: 3,
        };
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::EndSelection;
        state
            .selection_mut()
            .mode_mut()
            .rectangle = true;
        let visible = state
            .synchronize_selection(false, false)
            .unwrap();
        assert_eq!(visible.end, (5, 3));
        assert_eq!(state.apply_selection(visible, Cell::default(), 2, true), Some((0, 4)));
        let selection = state
            .screen()
            .selection()
            .unwrap();
        assert!(!selection.contains(1, 0));
        assert!(selection.contains(2, 0));
        assert!(
            selection
                .selected_cell(&Cell::default())
                .is_some()
        );
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::StartSelection;
        state
            .cursor_mut()
            .position_mut()
            .y = 1;
        let visible = state
            .synchronize_selection(false, false)
            .unwrap();
        assert_eq!(visible.start, (5, 1));
        assert_eq!(state.apply_selection(visible, Cell::default(), 0, true), Some((1, 3)));
        assert_eq!(state.apply_selection(visible, Cell::default(), 0, false), None);
    }

    #[test]
    fn mouse_drag_selects_nearest_endpoint_or_starts_a_new_selection() {
        let (core, mut state) = test_fixtures::copy_state(8, 4);
        let grid = standalone_grid(8, 4, 0);
        state
            .selection_mut()
            .restore_endpoints(
                Point {
                    x: 1,
                    y: 1,
                },
                Point {
                    x: 6,
                    y: 1,
                },
            );
        state.apply_selection(
            VisibleSelection {
                start: (1, 1),
                end: (6, 1),
            },
            Cell::default(),
            0,
            false,
        );
        state
            .selection_mut()
            .mode_mut()
            .unit = CopySelectionUnit::Word;
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::LeftRight;
        let position = state.mouse_selection_position(&grid, core.options(OptionOwner::Global), 2, 1);
        let start = state.start_mouse_selection((2, 1), position);
        assert_eq!(start.cursor, (2, 1));
        assert_eq!(start.endpoint, Some(CopyCursorDrag::StartSelection));
        assert_eq!(start.unit, CopySelectionUnit::Char);
        assert_eq!(
            state
                .selection()
                .mode()
                .line,
            CopyLineSelection::None
        );
        let position = state.mouse_selection_position(&grid, core.options(OptionOwner::Global), 5, 1);
        let end = state.start_mouse_selection((5, 1), position);
        assert_eq!(end.endpoint, Some(CopyCursorDrag::EndSelection));
        let position = state.mouse_selection_position(&grid, core.options(OptionOwner::Global), 7, 3);
        let outside = state.start_mouse_selection((7, 3), position);
        assert_eq!(outside.endpoint, None);
        *state
            .cursor_mut()
            .position_mut() = Point {
            x: outside
                .cursor
                .0,
            y: outside
                .cursor
                .1,
        };
        state.start_selection();
        assert_eq!(
            (
                state
                    .selection()
                    .start(),
                state
                    .selection()
                    .end()
            ),
            (
                Point {
                    x: 7,
                    y: 3
                },
                Point {
                    x: 7,
                    y: 3
                }
            )
        );
        assert_eq!(
            state
                .selection()
                .mode()
                .dragging,
            CopyCursorDrag::EndSelection
        );
    }

    #[test]
    fn drag_scroll_repeats_at_edges_but_not_after_horizontal_motion() {
        let (_core, mut state) = test_fixtures::copy_state(8, 4);
        *state
            .cursor_mut()
            .position_mut() = Point {
            x: 2,
            y: 0,
        };
        assert_eq!(state.drag_scroll_direction((2, 0), 0, 4), Some(true));
        assert_eq!(state.drag_scroll_direction((1, 0), 0, 4), None);
        state
            .cursor_mut()
            .position_mut()
            .y = 3;
        assert_eq!(state.drag_scroll_direction((1, 0), 3, 4), Some(false));
        state
            .cursor_mut()
            .position_mut()
            .y = 2;
        assert_eq!(state.drag_scroll_direction((2, 3), 2, 4), None);
        assert_eq!(state.word_drag_cursor(&standalone_grid(8, 4, 0)), None);
    }

    #[test]
    fn line_selection_expands_reversed_endpoints_across_wrapped_rows() {
        let mut grid = standalone_grid(4, 2, 0);
        for row in 0..2 {
            for column in 0..4 {
                write_grid_cell(
                    &mut grid,
                    column,
                    row,
                    &Cell {
                        character: Utf8Char::from_byte(b'x'),
                        ..Cell::default()
                    },
                );
            }
        }
        grid.line_mut(0)
            .insert_flags(LineFlags::WRAPPED);
        let (_core, mut state) = test_fixtures::backed_state(&grid);
        state
            .cursor_mut()
            .position_mut()
            .x = 1;
        state
            .selection_mut()
            .restore_endpoints(
                Point {
                    x: 2,
                    y: 1,
                },
                Point {
                    x: 1,
                    y: 0,
                },
            );
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::EndSelection;
        state
            .selection_mut()
            .mode_mut()
            .rectangle = true;
        assert_eq!(state.select_unit(CopySelectionUnit::Line, true), None);
        assert_eq!(
            state
                .selection()
                .mode()
                .unit,
            CopySelectionUnit::Line
        );
        state
            .screen_mut()
            .set_selection(Some(Selection::new(true, ModeKeys::Vi, (2, 1), (1, 0), 0, Cell::default())));
        assert_eq!(
            state.select_unit(CopySelectionUnit::Line, true),
            Some(LineSelectionUpdate {
                cursor: Some((0, 0)),
                update_selection: false,
            })
        );
        assert_eq!(
            (
                state
                    .selection()
                    .start(),
                state
                    .selection()
                    .end()
            ),
            (
                Point {
                    x: 0,
                    y: 0
                },
                Point {
                    x: 4,
                    y: 1
                }
            )
        );
        assert_eq!(
            state
                .selection()
                .anchor(),
            Point {
                x: 2,
                y: 1
            }
        );
        assert_eq!(
            state
                .selection()
                .mode()
                .line,
            CopyLineSelection::RightLeft
        );
        assert_eq!(
            state
                .selection()
                .mode()
                .dragging,
            CopyCursorDrag::StartSelection
        );
        assert!(
            !state
                .selection()
                .mode()
                .rectangle
        );
    }

    #[test]
    fn switching_selection_end_preserves_direction_and_history() {
        let (_core, mut state) = test_fixtures::copy_state(8, 4);
        let grid = history_grid(8, 4, 2);
        test_fixtures::install_backing(&mut state, &grid);
        state
            .selection_mut()
            .restore_endpoints(
                Point {
                    x: 3,
                    y: 1,
                },
                Point {
                    x: 7,
                    y: 4,
                },
            );
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::LeftRight;
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::EndSelection;
        assert!(state.other_end(true));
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
            (0, 0, 1)
        );
        assert_eq!(
            state
                .selection()
                .mode()
                .line,
            CopyLineSelection::RightLeft
        );
        assert_eq!(
            state
                .selection()
                .mode()
                .dragging,
            CopyCursorDrag::StartSelection
        );
        assert!(state.other_end(false));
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
            (0, 3, 1)
        );
        assert_eq!(
            state
                .selection()
                .mode()
                .line,
            CopyLineSelection::LeftRight
        );
    }

    #[test]
    fn rectangle_mode_returns_correction_without_moving_cursor() {
        let mut grid = standalone_grid(8, 2, 0);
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
        *state
            .cursor_mut()
            .position_mut() = Point {
            x: 5,
            y: 1,
        };
        assert_eq!(state.set_rectangle(true, true), Some((1, 1)));
        assert!(
            state
                .selection()
                .mode()
                .rectangle
        );
        assert_eq!(state.set_rectangle(false, true), Some((0, 1)));
        assert!(
            !state
                .selection()
                .mode()
                .rectangle
        );
        assert_eq!(
            state
                .cursor()
                .position()
                .x,
            5
        );
    }

    #[test]
    fn clear_selection_resets_units_and_returns_cursor_correction() {
        let backing = standalone_grid(4, 2, 0);
        let (_core, mut state) = test_fixtures::backed_state(&backing);
        *state
            .cursor_mut()
            .position_mut() = Point {
            x: 3,
            y: 1,
        };
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::StartSelection;
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::RightLeft;
        state
            .selection_mut()
            .mode_mut()
            .unit = CopySelectionUnit::Word;
        state
            .screen_mut()
            .set_selection(Some(Selection::new(false, ModeKeys::Vi, (0, 0), (3, 1), 0, Cell::default())));
        assert_eq!(state.clear_selection(true), Some((0, 1)));
        assert!(
            state
                .screen()
                .selection()
                .is_none()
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
        assert_eq!(
            state
                .selection()
                .mode()
                .unit,
            CopySelectionUnit::Char
        );
        state
            .cursor_mut()
            .position_mut()
            .x = 0;
        assert_eq!(state.clear_selection(false), None);
    }
}
