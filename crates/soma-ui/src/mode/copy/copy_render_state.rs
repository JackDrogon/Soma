use std::cell::RefCell;
use std::fmt::Write;
use std::rc::Rc;
use std::{fmt, ops};

use bstr::BString;
use soma_emulator::grid::grid::Grid;
use soma_emulator::screen::screen::Screen;
use soma_emulator::screen_write::screen_writer::{ScreenWriter, WriterState};
use soma_format::draw::drawing::{FormatDrawInputs, format_draw};
use soma_format::format_tree::{FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::pane_presentation_access::PaneModeValue;
use soma_format::style_options::apply_style;
use soma_kernel::cell::{Cell, CellFlags, GRID_DEFAULT_CELL};
use soma_kernel::colour::colour::Colour;
use soma_kernel::option_choices::ModeKeys;
use soma_mux::options::option_view::OptionView;
use soma_mux::window::pane::Pane;

use super::copy_mode_state::CopyModeState;
use super::copy_search::CopySearch;
use super::copy_selection::window_copy_set_selection_ctx;
use super::copy_view::{scrollbar_overlay_visible, write_pane};
use super::interaction::{CopyCursorDrag, CopyLineNumberMode, CopySelectionUnit, SearchDirection};
use super::mode::window_copy_mode_is_current;
use crate::mode::mode_ctx::ModeCtx;

/// The word at coordinates the pane's own view names: copy mode reads the
/// scrolled-back text, so the offset it is scrolled by is taken off here.
/// Requires a current copy/view mode; returns `None` when word extraction collects no cells.
/// Does not mutate mode state. Port of `window_copy_get_word()`.
pub(crate) fn window_copy_get_word(data: &CopyModeState, separators: &[u8], x: u32, y: u32) -> Option<BString> {
    data.word_at(
        separators,
        data.backing()
            .grid(),
        x,
        y,
    )
}
/// The line at a coordinate the pane's own view names; see
/// [`window_copy_get_word`] for the offset.
/// Requires a current copy/view mode; returns `None` when line extraction collects no cells.
/// Does not mutate mode state. Port of `window_copy_get_line()`.
pub(crate) fn window_copy_get_line(data: &CopyModeState, y: u32) -> Option<BString> {
    data.line_at(
        data.backing()
            .grid(),
        y,
    )
}
/// The hyperlink at coordinates the pane's own view names. This one reads the
/// mode's own screen, which is not scrolled back, so no offset applies.
/// Requires a current copy/view mode; missing link storage, links or usable characters yield `None`.
/// Does not mutate mode state. Port of `window_copy_get_hyperlink()`.
pub(crate) fn window_copy_get_hyperlink(data: &CopyModeState, x: u32, y: u32) -> Option<BString> {
    data.hyperlink_at(
        data.screen()
            .grid(),
        data.screen(),
        x,
        y,
    )
}

/// Resolve the cursor hyperlink format from the mode display, returning `None` for absent mode or link.
/// Port of `window_copy_cursor_hyperlink_cb()`; this is a read-only format callback.
pub(super) fn window_copy_cursor_hyperlink_cb(tree: &mut FormatTree<'_>) -> Option<BString> {
    let pane = tree.with_pane(Pane::model_key)?;
    tree.borrow()
        .pane_mode_value(pane, PaneModeValue::CursorHyperlink)
}

/// Evaluates a lazy producer against the current mode, preserving its live reads and borrow boundaries.
pub(crate) fn pane_mode_value(
    data: &CopyModeState,
    value: PaneModeValue,
    options: OptionView<'_>,
) -> Option<BString> {
    let position = data.position();
    match value {
        PaneModeValue::CursorHyperlink => window_copy_get_hyperlink(data, position.x, position.y),
        PaneModeValue::CursorWord => {
            let separators = options.string(b"word-separators");
            window_copy_get_word(data, &separators, position.x, position.y)
        }
        PaneModeValue::CursorLine => window_copy_get_line(data, position.y),
        PaneModeValue::SearchMatch => data.search_match_at_cursor(
            data.backing()
                .grid(),
        ),
    }
}

/// Resolves cursor word bytes when the lazy entry is read.
pub(super) fn window_copy_cursor_word_cb(tree: &mut FormatTree<'_>) -> Option<BString> {
    let pane = tree.with_pane(Pane::model_key)?;
    tree.borrow()
        .pane_mode_value(pane, PaneModeValue::CursorWord)
}

/// Resolves cursor line bytes when the lazy entry is read.
pub(super) fn window_copy_cursor_line_cb(tree: &mut FormatTree<'_>) -> Option<BString> {
    let pane = tree.with_pane(Pane::model_key)?;
    tree.borrow()
        .pane_mode_value(pane, PaneModeValue::CursorLine)
}

/// Resolves search match bytes when the lazy entry is read.
pub(super) fn window_copy_search_match_cb(tree: &mut FormatTree<'_>) -> Option<BString> {
    let pane = tree.with_pane(Pane::model_key)?;
    tree.borrow()
        .pane_mode_value(pane, PaneModeValue::SearchMatch)
}
/// Populate a format tree with viewport, selection and search snapshots plus lazy cursor-text callbacks.
/// Requires a live copy/view context with resident display/backing; reads options without drawing or changing state.
/// Port of `window_copy_formats()`.
///
/// # Panics
/// Panics if the display is detached with a writer; format reads require resident display state.
pub(crate) fn window_copy_mode_formats(
    data: &CopyModeState,
    options: OptionView<'_>,
    start_time_seconds: i64,
    tree: &mut FormatTree<'_>,
) {
    // Step 1: record viewport values before selection and search metadata, preserving format insertion order.
    add_copy_viewport_formats(data, options, start_time_seconds, tree);
    // Step 2: expose selection endpoints only while selection is visible, then publish its unit.
    add_copy_selection_formats(data, tree);
    // Step 3: snapshot search counts but keep cursor text lazy so callbacks read the current mode.
    tree.add(b"search_present", |message| {
        write!(
            message,
            "{}",
            i32::from(
                data.search()
                    .has_marks()
            )
        )
    });
    tree.add(b"search_timed_out", |message| {
        write!(
            message,
            "{}",
            i32::from(
                data.search()
                    .timed_out()
            )
        )
    });
    let (count, partial) = data
        .search()
        .counts();
    if let Some(count) = count {
        tree.add(b"search_count_present", |message| message.bytes(b"1"));
        tree.add(b"search_count", |message| write!(message, "{count}"));
        tree.add(b"search_count_partial", |message| write!(message, "{}", i32::from(partial)));
        if let Some(index) = data
            .search()
            .current_index()
        {
            tree.add(b"search_count_current", |message| write!(message, "{index}"));
        }
    }
    tree.add_callback(b"search_match", window_copy_search_match_cb);
    tree.add_callback(b"copy_cursor_word", window_copy_cursor_word_cb);
    tree.add_callback(b"copy_cursor_line", window_copy_cursor_line_cb);
    tree.add_callback(b"copy_cursor_hyperlink", window_copy_cursor_hyperlink_cb);
}

/// Add eager viewport/header formats under the caller's read-only state borrow, without evaluating callbacks.
/// Requires resident display and a backing-consistent history offset. Viewport phase of `window_copy_formats()`.
fn add_copy_viewport_formats(
    data: &CopyModeState,
    options: OptionView<'_>,
    start_time_seconds: i64,
    tree: &mut FormatTree<'_>,
) {
    let backing = data.backing();
    let backing_grid = backing.grid();
    let history_size = backing_grid.history_size();
    let top_line_time = backing
        .grid()
        .line(history_size - data.history_offset())
        .time_seconds(start_time_seconds);
    tree.add(b"top_line_time", |message| write!(message, "{}", top_line_time as u64));
    tree.add(b"scroll_position", |message| {
        write!(
            message,
            "{}",
            data.cursor()
                .history_offset() as i32
        )
    });
    let (position, limit) = if data.line_numbers_are_absolute(options) {
        (history_size - data.history_offset() + 1, history_size + backing_grid.height())
    } else {
        (data.history_offset(), history_size)
    };
    tree.add(b"copy_position", |message| write!(message, "{position}"));
    tree.add(b"copy_position_limit", |message| write!(message, "{limit}"));
    tree.add(b"copy_line_numbers", |message| {
        write!(message, "{}", i32::from(data.line_numbers_active(options)))
    });
    tree.add(b"refresh_active", |message| write!(message, "{}", i32::from(data.refresh_pending())));
    tree.add(b"rectangle_toggle", |message| {
        write!(
            message,
            "{}",
            i32::from(
                data.selection()
                    .mode()
                    .rectangle
            )
        )
    });
    tree.add(b"copy_cursor_x", |message| {
        write!(
            message,
            "{}",
            data.cursor()
                .position()
                .x as i32
        )
    });
    tree.add(b"copy_cursor_y", |message| {
        write!(
            message,
            "{}",
            data.cursor()
                .position()
                .y as i32
        )
    });
}

/// Add absolute selection endpoint formats and active/present/unit flags without changing selection.
/// A collapsed Emacs selection is not present, unlike Vi's inclusive cell. Selection phase of `window_copy_formats()`.
fn add_copy_selection_formats(data: &CopyModeState, tree: &mut FormatTree<'_>) {
    let selection = data.selection();
    let start = selection.start();
    let end = selection.end();
    if data
        .screen()
        .selection()
        .is_some()
    {
        tree.add(b"selection_start_x", |message| write!(message, "{}", start.x as i32));
        tree.add(b"selection_start_y", |message| write!(message, "{}", start.y as i32));
        tree.add(b"selection_end_x", |message| write!(message, "{}", end.x as i32));
        tree.add(b"selection_end_y", |message| write!(message, "{}", end.y as i32));
        if data
            .selection()
            .mode()
            .dragging
            != CopyCursorDrag::None
        {
            tree.add(b"selection_active", |message| message.bytes(b"1"));
        } else {
            tree.add(b"selection_active", |message| message.bytes(b"0"));
        }
        if data.mode_keys() == ModeKeys::Vi || end.x != start.x || end.y != start.y {
            tree.add(b"selection_present", |message| message.bytes(b"1"));
        } else {
            tree.add(b"selection_present", |message| message.bytes(b"0"));
        }
    } else {
        tree.add(b"selection_active", |message| message.bytes(b"0"));
        tree.add(b"selection_present", |message| message.bytes(b"0"));
    }
    match data
        .selection()
        .mode()
        .unit
    {
        CopySelectionUnit::Char => {
            tree.add(b"selection_mode", |message| message.bytes(b"char"));
        }
        CopySelectionUnit::Word => {
            tree.add(b"selection_mode", |message| message.bytes(b"word"));
        }
        CopySelectionUnit::Line => {
            tree.add(b"selection_mode", |message| message.bytes(b"line"));
        }
    }
}

/// Read-only per-line render snapshot, detached from mode-state borrows except for supplied search marks.
/// Cursor rows are viewport-relative, mark rows are absolute backing rows, and marks cover visible cells.
#[derive(Clone, Copy)]
struct CopyRenderState<'a> {
    history_offset: u32,
    cursor_x: u32,
    cursor_y: u32,
    mark_x: u32,
    mark_y: u32,
    show_mark: bool,
    search_marks: &'a [u8],
    search_direction: SearchDirection,
    line_number_mode: CopyLineNumberMode,
    line_number_width: u32,
    screen_width: u32,
}

/// Resolved line-number policy and gutter width captured before screen output can reenter formatting.
/// Width counts display columns, including the gutter's trailing space.
#[derive(Clone, Copy)]
struct CopyRenderOptions {
    line_number_mode: CopyLineNumberMode,
    line_number_width: u32,
}

impl CopyRenderOptions {
    /// Resolve the live mode's gutter configuration against its backing and owning window options.
    /// Reads state/options only; the caller releases its state borrow before output.
    fn new(data: &CopyModeState, backing: &Screen, options: OptionView<'_>) -> Self {
        Self {
            line_number_mode: data.line_number_mode(options),
            line_number_width: data.line_number_width(backing.grid(), options),
        }
    }
}

/// Per-line decimal gutter bytes, normally held inline for a `u32` number and its padding.
/// Formatting appends bytes without introducing a fallible I/O destination.
#[derive(Default)]
struct LineNumberText(smallvec::SmallVec<[u8; 16]>);

impl Write for LineNumberText {
    /// Append formatted number/padding bytes to inline storage; formatting never returns an I/O error.
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0
            .extend_from_slice(text.as_bytes());
        Ok(())
    }
}

/// Owned styles and optional expanded position text prepared for one copy-mode row.
/// Preparation completes before output; cells bypass palette remapping and may depend on reentrant formats.
#[derive(Default)]
struct CopyLineStyle {
    position: Cell,
    search_match: Cell,
    current_search_match: Cell,
    mark: Cell,
    current_line: Cell,
    line_number: Cell,
    current_line_number: Cell,
    position_text: Option<BString>,
}

impl<'a> CopyRenderState<'a> {
    /// Snapshot positions, search direction and display width, initially without borrowed marks.
    /// The caller attaches marks from either a state borrow or an owned render handoff.
    fn new(data: &CopyModeState, options: CopyRenderOptions) -> Self {
        Self {
            history_offset: data.history_offset(),
            cursor_x: data
                .position()
                .x,
            cursor_y: data
                .position()
                .y,
            mark_x: data
                .jump()
                .mark()
                .x,
            mark_y: data
                .jump()
                .mark()
                .y,
            show_mark: data
                .jump()
                .mark_visible(),
            search_marks: &[],
            search_direction: data
                .search()
                .direction(),
            line_number_mode: options.line_number_mode,
            line_number_width: options.line_number_width,
            screen_width: data
                .screen()
                .grid()
                .width(),
        }
    }

    /// Compute columns left after the gutter, reserving at least one content column even for an oversized gutter.
    fn content_width(&self) -> u32 {
        if self.line_number_width >= self.screen_width {
            1
        } else {
            self.screen_width - self.line_number_width
        }
    }

    /// Map a viewport row to its configured absolute, relative, hybrid or default gutter number.
    /// Absolute values are one-based; hybrid uses the absolute number only on the cursor row.
    fn line_number(&self, grid: &Grid, row: u32) -> u32 {
        let absolute = grid.history_size() - self.history_offset + row + 1;
        match self.line_number_mode {
            CopyLineNumberMode::Default => row.abs_diff(self.history_offset),
            CopyLineNumberMode::Absolute => absolute,
            CopyLineNumberMode::Hybrid if row == self.cursor_y => absolute,
            CopyLineNumberMode::Off | CopyLineNumberMode::Relative | CopyLineNumberMode::Hybrid => {
                row.abs_diff(self.cursor_y)
            }
        }
    }

    fn search_mark_index(&self, grid: &Grid, x: u32, y: u32) -> Option<u32> {
        CopySearch::mark_index(grid, self.history_offset, x, y)
    }

    /// Test whether a backing cell and cursor share one contiguous visible match identity.
    /// Marks must cover the visible grid; forward Emacs search compares the cell before the cursor.
    /// Offscreen cells/cursors or interrupted identities return `false`.
    fn is_current_match(&self, grid: &Grid, column: u32, row: u32, mode_keys: ModeKeys) -> bool {
        let Some(current) = self.search_mark_index(grid, column, row) else {
            return false;
        };
        let mark = self.search_marks[current as usize];
        let cursor_row = grid.history_size() - self.history_offset + self.cursor_y;
        let Some(cursor) = self.search_mark_index(grid, self.cursor_x, cursor_row) else {
            return false;
        };
        let cursor = if cursor != 0
            && mode_keys == ModeKeys::Emacs
            && self.search_direction == SearchDirection::Forward
        {
            cursor - 1
        } else {
            cursor
        };
        if self.search_marks[cursor as usize] != mark {
            return false;
        }
        let start = current.min(cursor) as usize;
        let end = current.max(cursor) as usize;
        self.search_marks[start..=end]
            .iter()
            .all(|&value| value == mark)
    }

    /// Translate a backing cursor column through the gutter, clipping overflow to the last display column.
    /// Requires positive screen width. Port of `window_copy_cursor_offset()`.
    fn cursor_offset(&self, cursor_x: u32) -> u32 {
        if self.line_number_width == 0 {
            return cursor_x;
        }
        let content_width = self.content_width();
        if cursor_x >= content_width {
            self.screen_width - 1
        } else {
            self.line_number_width + cursor_x
        }
    }
    /// Copy a backing cell and apply current-line styling, then mark/search overlays in that precedence order.
    /// The marked character inverts overlay colors; search overlays override mark styling without mutating the grid.
    /// Port of `window_copy_update_style()`.
    fn styled_cell(
        &self,
        grid: &Grid,
        column: u32,
        row: u32,
        mode_keys: ModeKeys,
        styles: &CopyLineStyle,
    ) -> Cell {
        let mut cell = grid.cell(column, row);
        let cursor_row = grid.history_size() - self.history_offset + self.cursor_y;
        if row == cursor_row {
            if styles
                .current_line
                .foreground
                != Colour::Default
            {
                cell.foreground = styles
                    .current_line
                    .foreground;
            }
            if styles
                .current_line
                .background
                != Colour::Default
            {
                cell.background = styles
                    .current_line
                    .background;
            }
            cell.attributes
                .insert(
                    styles
                        .current_line
                        .attributes,
                );
        }
        let invert = self.show_mark && row == self.mark_y && column == self.mark_x;
        let mut overlay = (self.show_mark && row == self.mark_y).then_some(&styles.mark);
        if !self
            .search_marks
            .is_empty()
            && let Some(index) = self.search_mark_index(grid, column, row)
            && self.search_marks[index as usize] != 0
        {
            overlay = Some(if self.is_current_match(grid, column, row, mode_keys) {
                &styles.current_search_match
            } else {
                &styles.search_match
            });
        }
        if let Some(style) = overlay {
            cell.attributes = style.attributes;
            (cell.foreground, cell.background) = if invert {
                (style.background, style.foreground)
            } else {
                (style.foreground, style.background)
            };
        }
        cell
    }

    /// Write a viewport row's backing content after the gutter, using the prepared styles and marks.
    /// Expand tabs to spaces, repair uncovered padding and replace characters clipped by the content edge with spaces.
    /// No mode-state borrow is retained; writes may reenter. Port of the content loop in `window_copy_write_line()`.
    fn write_content(
        &self,
        backing: &Screen,
        styles: &CopyLineStyle,
        mode_keys: ModeKeys,
        writer: &mut ScreenWriter<'_>,
        row: u32,
    ) {
        let grid = backing.grid();
        let visible_x = self.line_number_width;
        let visible_y = row;
        let backing_y = grid.history_size() - self.history_offset + row;
        let width = self.content_width();
        writer.cursor_move(Some(visible_x), Some(visible_y), false);
        for column in 0..width {
            let mut cell = self.styled_cell(grid, column, backing_y, mode_keys, styles);
            if cell
                .character
                .width() as u32
                <= width - column
            {
                if cell
                    .flags
                    .contains(CellFlags::PADDING)
                {
                    let cursor = writer
                        .screen()
                        .cursor();
                    if cursor.y == visible_y && cursor.x <= visible_x + column {
                        cell.flags
                            .remove(CellFlags::PADDING);
                        writer.cursor_move(Some(visible_x + column), Some(visible_y), false);
                        writer.put_char(&cell, b' ');
                    }
                } else if cell
                    .flags
                    .contains(CellFlags::TAB)
                {
                    let width = cell
                        .character
                        .width();
                    cell.flags
                        .remove(CellFlags::TAB);
                    for _ in 0..width {
                        writer.put_char(&cell, b' ');
                    }
                } else {
                    writer.write_cell(&cell);
                }
            } else {
                writer.put_char(&GRID_DEFAULT_CELL, b' ');
            }
        }
    }
}
/// Check whether current-line styling is configured as anything other than the literal default.
/// Port of `window_copy_cursor_line_active()`.
pub fn window_copy_cursor_line_active(options: OptionView<'_>) -> bool {
    let style = options.string(b"copy-mode-current-line-style");
    style.as_slice() != b"default"
}
/// Resolve all row styles and, for an eligible first row, expand the optional position header.
/// Style/format evaluation can reenter and replace the mode, so callers must check it is still current afterward.
/// Preparation portion of `window_copy_write_line()`.
fn window_copy_prepare_line(context: &mut ModeCtx<'_>, row: u32) -> CopyLineStyle {
    // Step 1: measure the gutter before format expansion can reenter the mode.
    let input = context.input();
    let owner = context.window_owner();
    let state = context.state::<CopyModeState>();
    let line_number_width = {
        let data = state.borrow();
        let backing = data.backing();
        data.line_number_width(backing.grid(), input.options(owner))
    };
    let mut styles = CopyLineStyle::default();
    let mut format = FormatTree::new(input.formats(), None, None, FormatTag::None, FormatFlags::empty());
    format.defaults_by_key(None, None, None, Some(context.pane_key()));
    // Step 2: resolve styles in upstream order, excluding palette remapping for mode-owned cells.
    let options = input.options(owner);
    apply_style(&mut styles.position, options, b"copy-mode-position-style", Some(&mut format), || {
        FormatTree::new_no_jobs(input.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
    });
    styles
        .position
        .flags
        .insert(CellFlags::NO_PALETTE);
    apply_style(&mut styles.search_match, options, b"copy-mode-match-style", Some(&mut format), || {
        FormatTree::new_no_jobs(input.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
    });
    styles
        .search_match
        .flags
        .insert(CellFlags::NO_PALETTE);
    apply_style(
        &mut styles.current_search_match,
        options,
        b"copy-mode-current-match-style",
        Some(&mut format),
        || FormatTree::new_no_jobs(input.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS),
    );
    styles
        .current_search_match
        .flags
        .insert(CellFlags::NO_PALETTE);
    apply_style(&mut styles.mark, options, b"copy-mode-mark-style", Some(&mut format), || {
        FormatTree::new_no_jobs(input.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
    });
    styles
        .mark
        .flags
        .insert(CellFlags::NO_PALETTE);
    apply_style(&mut styles.current_line, options, b"copy-mode-current-line-style", Some(&mut format), || {
        FormatTree::new_no_jobs(input.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
    });
    styles
        .current_line
        .flags
        .insert(CellFlags::NO_PALETTE);
    if line_number_width != 0 {
        apply_style(&mut styles.line_number, options, b"copy-mode-line-number-style", Some(&mut format), || {
            FormatTree::new_no_jobs(input.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
        });
        styles
            .line_number
            .flags
            .insert(CellFlags::NO_PALETTE);
        apply_style(
            &mut styles.current_line_number,
            options,
            b"copy-mode-current-line-number-style",
            Some(&mut format),
            || FormatTree::new_no_jobs(input.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS),
        );
        styles
            .current_line_number
            .flags
            .insert(CellFlags::NO_PALETTE);
    }
    // Step 3: expand the header only for a still-current mode after all style callbacks finish.
    styles.position_text = prepare_copy_position_text(context, &state, &mut format, row);
    styles
}

/// Expand a nonempty header only on the first row of a current mode with a usable scroll region.
/// Rechecks state after style callbacks; releases its state borrow before format expansion can reenter.
/// Header-preparation phase of `window_copy_write_line()`.
///
/// # Panics
/// Panics if a current mode's display has not been returned by its writer before preparation.
fn prepare_copy_position_text(
    context: &ModeCtx<'_>,
    state: &RefCell<CopyModeState>,
    format: &mut FormatTree<'_>,
    row: u32,
) -> Option<BString> {
    if !window_copy_mode_is_current(context) {
        return None;
    }
    let show_position = {
        let data = state.borrow();
        let (upper, lower) = data
            .screen()
            .scroll_region();
        row == 0 && upper < lower && !data.hides_position()
    };
    if !show_position {
        return None;
    }
    let value = context
        .input()
        .options(context.window_owner())
        .string(b"copy-mode-position-format");
    if value.is_empty() {
        return None;
    }
    let expanded = format.expand(&value);
    if expanded.is_empty() { None } else { Some(expanded) }
}

/// Draw the gutter, styled content, optional position header and clipped-cursor indicator in that order.
/// Inputs are precomputed so writes need no mutable mode-state borrow; `row` is viewport-relative.
/// Drawing portion of `window_copy_write_line()`.
fn window_copy_render_line(
    inputs: &FormatDrawInputs<'_>,
    render: &CopyRenderState<'_>,
    backing: &Screen,
    styles: &CopyLineStyle,
    mode_keys: ModeKeys,
    writer: &mut ScreenWriter<'_>,
    row: u32,
) {
    let content_width = render.content_width();
    if render.line_number_width != 0 {
        let current = row == render.cursor_y;
        let line_number = render.line_number(backing.grid(), row);
        writer.cursor_move(Some(0), Some(row), false);
        let cell = if current {
            &styles.current_line_number
        } else {
            &styles.line_number
        };
        // u32 needs at most ten digits; SmallVec keeps this per-line text on the stack.
        let mut number_text = LineNumberText::default();
        Write::write_fmt(
            &mut number_text,
            format_args!("{line_number:>digits$} ", digits = render.line_number_width as usize - 1),
        )
        .expect("inline line number write cannot fail");
        writer.nputs_bytes(render.line_number_width as isize, cell, &number_text.0);
    }
    render.write_content(backing, styles, mode_keys, writer, row);
    if let Some(position_text) = &styles.position_text {
        writer.cursor_move(Some(render.line_number_width), Some(0), false);
        format_draw(inputs, writer, &styles.position, content_width, position_text, None, false);
    }
    if row == render.cursor_y && render.cursor_x >= content_width {
        writer.cursor_move(Some(render.cursor_offset(render.cursor_x)), Some(row), false);
        writer.put_char(&GRID_DEFAULT_CELL, b'$');
    }
}

/// Prepare and render one visible pane row, releasing the writer around format and option/state reads.
/// Stop if preparation replaces the mode; otherwise borrow-free render inputs permit output reentrancy.
/// Port of the visible-pane path of `window_copy_write_line()`.
pub(crate) fn window_copy_write_line_ctx(context: &mut ModeCtx<'_>, writer: &mut ScreenWriter<'_>, row: u32) {
    writer.cursor_move(Some(0), Some(row), false);
    let (styles, current) =
        writer.released(|| (window_copy_prepare_line(context, row), window_copy_mode_is_current(context)));
    if !current {
        return;
    }
    let ui = context.ui();
    let input = context.input();
    let (state, options, mode_keys) = writer.released(|| {
        let owner = context.window_owner();
        let mode_keys = ModeKeys::from(
            input
                .options(owner)
                .number(b"mode-keys"),
        );
        let state = context.state::<CopyModeState>();
        let data = state.borrow();
        let options = CopyRenderOptions::new(&data, data.backing(), input.options(owner));
        drop(data);
        (state, options, mode_keys)
    });
    window_copy_render_pane_line(
        &FormatDrawInputs {
            style_links: input.style_links(),
            screen_resources: ui.screen_resources(),
        },
        &state,
        options,
        &styles,
        mode_keys,
        writer,
        row,
    );
}

/// Lend marks and share backing content outside the state borrow while writing one visible pane row.
/// Return the owned mark allocation after output; writer release scopes prevent registry/state borrow overlap.
fn window_copy_render_pane_line(
    inputs: &FormatDrawInputs<'_>,
    state: &RefCell<CopyModeState>,
    options: CopyRenderOptions,
    styles: &CopyLineStyle,
    mode_keys: ModeKeys,
    writer: &mut ScreenWriter<'_>,
    row: u32,
) {
    let (mut render, backing, marks) = writer.released(|| {
        let mut data = state.borrow_mut();
        pane_render_inputs(&mut data, options)
    });
    render.search_marks = marks
        .as_deref()
        .unwrap_or_default();
    window_copy_render_line(inputs, &render, &backing, styles, mode_keys, writer, row);
    writer.released(|| {
        state
            .borrow_mut()
            .search_mut()
            .restore_marks(marks)
    });
}

/// Resume buffered mode-screen drawing for one row and return the writer continuation without finishing it.
/// Prepare formats outside the screen borrow; if preparation replaces the mode, return the previous continuation.
/// Buffered-screen path of `window_copy_write_line()`.
pub fn window_copy_write_mode_line_ctx(
    context: &mut ModeCtx<'_>,
    mut writer_state: WriterState,
    row: u32,
) -> WriterState {
    let state = context.state::<CopyModeState>();
    {
        let mut data = state.borrow_mut();
        writer_state = context
            .ui()
            .with_writer(|borrow| {
                let mut writer = ScreenWriter::resume(borrow, data.screen_mut(), writer_state);
                writer.cursor_move(Some(0), Some(row), false);
                writer.into_state()
            });
    }
    let styles = window_copy_prepare_line(context, row);
    if !window_copy_mode_is_current(context) {
        return writer_state;
    }
    let ui = context.ui();
    let input = context.input();
    let owner = context.window_owner();
    let mode_keys = ModeKeys::from(
        input
            .options(owner)
            .number(b"mode-keys"),
    );
    let options = {
        let data = state.borrow();
        let backing = data.backing();
        CopyRenderOptions::new(&data, backing, input.options(owner))
    };
    let mut data = state.borrow_mut();
    let mut render = CopyRenderState::new(&data, options);
    let (screen, backing, search) = data.render_parts();
    render.search_marks = search.marks();
    ui.with_writer(|borrow| {
        let mut writer = ScreenWriter::resume(borrow, screen, writer_state);
        window_copy_render_line(
            &FormatDrawInputs {
                style_links: input.style_links(),
                screen_resources: ui.screen_resources(),
            },
            &render,
            backing,
            &styles,
            mode_keys,
            &mut writer,
            row,
        );
        writer.into_state()
    })
}

/// Detach render positions and marks while sharing the same backing allocation for reentrant format reads.
/// The caller ends the state borrow before pane output and restores the taken marks after drawing.
fn pane_render_inputs(
    data: &mut CopyModeState,
    options: CopyRenderOptions,
) -> (CopyRenderState<'static>, Rc<Screen>, Option<Box<[u8]>>) {
    let render = CopyRenderState::new(data, options);
    (
        render,
        data.backing()
            .snapshot(),
        data.search_mut()
            .take_marks(),
    )
}

/// Redraw a viewport row range, using the buffered mode screen when gutters/scrollbar overlays require it.
/// Otherwise write directly to the pane with borrowed state released; both paths restore the display cursor.
/// Reentrant preparation replacing the mode aborts further drawing; completion schedules or refreshes scrollbar output.
/// Port of `window_copy_redraw_lines()`; callers provide a valid visible row interval.
pub fn window_copy_redraw_lines_ctx(context: &mut ModeCtx<'_>, first_row: u32, row_count: u32) {
    // Step 1: snapshot cursor and rendering options before choosing buffered or direct pane output.
    let ui = context.ui();
    let input = context.input();
    let owner = context.window_owner();
    let mode_keys = ModeKeys::from(
        input
            .options(owner)
            .number(b"mode-keys"),
    );
    let state = context.state::<CopyModeState>();
    let (cursor_x, cursor_y, line_numbers_active, render_options) = {
        let data = state.borrow();
        let backing = data.backing();
        let options = CopyRenderOptions::new(&data, backing, input.options(owner));
        let render = CopyRenderState::new(&data, options);
        (render.cursor_offset(render.cursor_x), render.cursor_y, render.line_number_width != 0, options)
    };
    let draw_mode_screen = line_numbers_active || scrollbar_overlay_visible(context);

    if draw_mode_screen {
        // Step 2: buffered output keeps the resident screen for gutters and scrollbar overlays.
        redraw_copy_mode_lines(
            context,
            &state,
            first_row..first_row + row_count,
            render_options,
            mode_keys,
            (cursor_x, cursor_y),
        );
        return;
    }

    // Step 3: direct output releases the writer around formats, then refreshes the scrollbar on completion.
    let completed = write_pane(context, |context, writer| {
        for row in first_row..first_row + row_count {
            writer.cursor_move(Some(0), Some(row), false);
            let (styles, current) = writer
                .released(|| (window_copy_prepare_line(context, row), window_copy_mode_is_current(context)));
            if !current {
                return false;
            }
            window_copy_render_pane_line(
                &FormatDrawInputs {
                    style_links: input.style_links(),
                    screen_resources: ui.screen_resources(),
                },
                &state,
                render_options,
                &styles,
                mode_keys,
                writer,
                row,
            );
        }
        writer.cursor_move(Some(cursor_x), Some(cursor_y), false);
        true
    });
    if !completed {
        return;
    }
    soma_mux::window::panes::Panes::new(ui.mux()).redraw_scrollbar(context.pane_key());
}

/// Repaint resident mode-screen rows and restore the snapshotted cursor before marking pane/scrollbar dirty.
/// Preparation may reenter; stop immediately on replacement and never hold state borrows over preparation.
/// Buffered-output phase of `window_copy_redraw_lines()`.
///
/// # Panics
/// Panics if the live mode's pane is no longer registered at completion.
fn redraw_copy_mode_lines(
    context: &mut ModeCtx<'_>,
    state: &RefCell<CopyModeState>,
    rows: ops::Range<u32>,
    render_options: CopyRenderOptions,
    mode_keys: ModeKeys,
    cursor: (u32, u32),
) {
    let ui = context.ui();
    let mut writer_state = {
        let mut data = state.borrow_mut();
        ui.with_writer(|borrow| ScreenWriter::start(borrow, data.screen_mut()).into_state())
    };
    for row in rows {
        {
            let mut data = state.borrow_mut();
            writer_state = ui.with_writer(|borrow| {
                let mut writer = ScreenWriter::resume(borrow, data.screen_mut(), writer_state);
                writer.cursor_move(Some(0), Some(row), false);
                writer.into_state()
            });
        }
        let styles = window_copy_prepare_line(context, row);
        if !window_copy_mode_is_current(context) {
            return;
        }
        let mut data = state.borrow_mut();
        let mut render = CopyRenderState::new(&data, render_options);
        let (screen, backing, search) = data.render_parts();
        render.search_marks = search.marks();
        writer_state = ui.with_writer(|borrow| {
            let mut writer = ScreenWriter::resume(borrow, screen, writer_state);
            window_copy_render_line(
                &FormatDrawInputs {
                    style_links: ui
                        .formats()
                        .style_links(),
                    screen_resources: ui.screen_resources(),
                },
                &render,
                backing,
                &styles,
                mode_keys,
                &mut writer,
                row,
            );
            writer.into_state()
        });
    }
    let mut data = state.borrow_mut();
    ui.with_writer(|borrow| {
        let mut writer = ScreenWriter::resume(borrow, data.screen_mut(), writer_state);
        writer.cursor_move(Some(cursor.0), Some(cursor.1), false);
        writer.finish();
    });
    drop(data);
    use soma_emulator::pane_screens::ScreenFlags;
    ui.mux()
        .screens()
        .insert_flags(context.pane_key(), ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR);
}
/// Redraw every row of the resident copy/view display, allowing format/output callbacks to reenter.
/// Port of `window_copy_redraw_screen()`.
pub fn window_copy_redraw_screen_ctx(context: &mut ModeCtx<'_>) {
    /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
    let state = context.state::<CopyModeState>();
    let height = state
        .borrow()
        .screen()
        .grid()
        .height();
    window_copy_redraw_lines_ctx(context, 0, height);
}
/// Reapply an existing selection's style without resetting anchors, then redraw the full copy/view screen.
/// Format evaluation may reenter. Port of `window_copy_style_changed()`.
pub(crate) fn window_copy_mode_style_changed(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    let has_selection = state
        .borrow()
        .screen()
        .selection()
        .is_some();
    // SAFETY: the style callback runs inside the mode context, which keeps the pane live.
    if has_selection {
        window_copy_set_selection_ctx(context, false, true);
    }
    window_copy_redraw_screen_ctx(context);
}

#[cfg(test)]
mod tests {
    mod line_number_text {
        use super::super::LineNumberText;

        #[test]
        fn line_number_text_is_padded_without_heap_storage() {
            use std::fmt::Write;
            let mut text = LineNumberText::default();
            Write::write_fmt(&mut text, format_args!("{:>3} ", 12)).unwrap();
            assert_eq!(
                text.0
                    .as_slice(),
                b" 12 "
            );
            assert!(
                !text
                    .0
                    .spilled()
            );
            text.0
                .clear();
            Write::write_fmt(&mut text, format_args!("{:>5} ", 12345)).unwrap();
            assert_eq!(
                text.0
                    .as_slice(),
                b"12345 "
            );
            assert!(
                !text
                    .0
                    .spilled()
            );
        }
    }

    use std::ptr;

    use soma_config::options::option_owner::OptionOwner;
    use soma_kernel::attributes::CellAttributes;

    use super::super::test_fixtures;
    use super::*;

    mod selection_redraw {
        use super::*;

        /// Word selections use the cursor interval here and request full repaint during synchronization.
        #[test]
        fn word_selection_keeps_the_cursor_redraw_interval() {
            // Given
            let (_core, mut state) = test_fixtures::copy_state(8, 4);
            state
                .selection_mut()
                .mode_mut()
                .unit = CopySelectionUnit::Word;

            // When / Then
            state
                .cursor_mut()
                .position_mut()
                .y = 1;
            assert_eq!(state.selection_redraw_rows(0), (0, 2));
            state
                .cursor_mut()
                .position_mut()
                .y = 3;
            assert_eq!(state.selection_redraw_rows(1), (1, 3));
        }
    }

    mod render_handoff {
        use super::*;

        /// Given copy backing and search marks, when preparing pane output, then callbacks can still
        /// read the same backing allocation while the marks are temporarily lent to the renderer.
        #[test]
        fn backing_stays_in_place_for_reentrant_format_reads() {
            // Given
            let (core, state) = test_fixtures::copy_state(8, 4);
            let state = RefCell::new(state);
            let original = ptr::NonNull::from(
                &**state
                    .borrow()
                    .backing(),
            );
            state
                .borrow_mut()
                .search_mut()
                .restore_marks(Some(vec![1; 4].into_boxed_slice()));
            let owner = OptionOwner::GlobalWindow;

            // When
            let (_, backing, marks) = {
                let mut data = state.borrow_mut();
                let options = CopyRenderOptions::new(&data, data.backing(), core.options(owner));
                pane_render_inputs(&mut data, options)
            };

            // Then
            let data = state.borrow();
            assert_eq!(ptr::NonNull::from(backing.as_ref()), original, "render backing changed allocation");
            assert_eq!(ptr::NonNull::from(&**data.backing()), original);
            assert_eq!(
                data.backing()
                    .grid()
                    .width(),
                8,
                "format callback lost its backing"
            );
            assert!(
                !data
                    .search()
                    .has_marks(),
                "marks must be lent outside the state borrow"
            );
            drop(data);
            state
                .borrow_mut()
                .search_mut()
                .restore_marks(marks);
            assert_eq!(
                state
                    .borrow()
                    .search()
                    .marks(),
                [1; 4].as_slice()
            );
        }
    }

    #[test]
    fn copy_format_callbacks_do_not_resolve_a_missing_pane() {
        use crate::test_fixtures;
        let fixture = test_fixtures::UiFixture::new();
        let mut tree = FormatTree::new_no_jobs(
            fixture
                .borrow()
                .formats(),
            None,
            None,
            FormatTag::None,
            FormatFlags::empty(),
        );
        assert_eq!(window_copy_cursor_hyperlink_cb(&mut tree), None);
        assert_eq!(window_copy_cursor_word_cb(&mut tree), None);
        assert_eq!(window_copy_cursor_line_cb(&mut tree), None);
        assert_eq!(window_copy_search_match_cb(&mut tree), None);
    }

    fn render_state<'a>(backing: &'a Screen, search_marks: &'a [u8]) -> CopyRenderState<'a> {
        CopyRenderState {
            history_offset: 0,
            cursor_x: 0,
            cursor_y: 0,
            mark_x: 0,
            mark_y: 0,
            show_mark: false,
            search_marks,
            search_direction: SearchDirection::Backward,
            line_number_mode: CopyLineNumberMode::Default,
            line_number_width: 0,
            screen_width: backing
                .grid()
                .width(),
        }
    }

    #[test]
    fn cell_styles_preserve_current_line_mark_and_search_precedence() {
        let (_core, state) = test_fixtures::copy_state(6, 2);
        let mut render = render_state(state.screen(), &[1, 1, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0]);
        let styles = CopyLineStyle {
            position: Cell::default(),
            search_match: Cell {
                foreground: Colour::Palette(2),
                ..Cell::default()
            },
            current_search_match: Cell {
                foreground: Colour::Palette(3),
                ..Cell::default()
            },
            mark: Cell {
                foreground: Colour::Palette(4),
                background: Colour::Palette(5),
                ..Cell::default()
            },
            current_line: Cell {
                attributes: CellAttributes::BRIGHT,
                ..Cell::default()
            },
            line_number: Cell::default(),
            current_line_number: Cell::default(),
            position_text: None,
        };
        assert_eq!(
            render
                .styled_cell(
                    state
                        .screen()
                        .grid(),
                    0,
                    0,
                    ModeKeys::Vi,
                    &styles
                )
                .foreground,
            Colour::Palette(3)
        );
        assert_eq!(
            render
                .styled_cell(
                    state
                        .screen()
                        .grid(),
                    3,
                    0,
                    ModeKeys::Vi,
                    &styles
                )
                .foreground,
            Colour::Palette(2)
        );
        assert!(
            render
                .styled_cell(
                    state
                        .screen()
                        .grid(),
                    2,
                    0,
                    ModeKeys::Vi,
                    &styles
                )
                .attributes
                .contains(CellAttributes::BRIGHT)
        );
        render.show_mark = true;
        render.mark_x = 2;
        let marked = render.styled_cell(
            state
                .screen()
                .grid(),
            2,
            0,
            ModeKeys::Vi,
            &styles,
        );
        assert_eq!((marked.foreground, marked.background), (Colour::Palette(5), Colour::Palette(4)));
        assert_eq!(
            marked.attributes,
            styles
                .mark
                .attributes
        );
        render.cursor_x = 2;
        render.search_direction = SearchDirection::Forward;
        assert!(
            render.is_current_match(
                state
                    .screen()
                    .grid(),
                0,
                0,
                ModeKeys::Emacs
            )
        );
        assert!(
            !render.is_current_match(
                state
                    .screen()
                    .grid(),
                3,
                0,
                ModeKeys::Emacs
            )
        );
        assert!(
            !render.is_current_match(
                state
                    .screen()
                    .grid(),
                0,
                0,
                ModeKeys::Vi
            )
        );
    }

    #[test]
    fn selection_redraw_spans_cursor_rows_for_all_units() {
        let mut state = CopyModeState::default();
        state
            .cursor_mut()
            .position_mut()
            .y = 2;
        assert_eq!(state.selection_redraw_rows(0), (0, 3));
        state
            .selection_mut()
            .mode_mut()
            .unit = CopySelectionUnit::Word;
        assert_eq!(state.selection_redraw_rows(0), (0, 3));
        state
            .cursor_mut()
            .position_mut()
            .y = 3;
        assert_eq!(state.selection_redraw_rows(2), (2, 2));
    }

    #[test]
    fn render_line_numbers_preserve_absolute_relative_and_hybrid_rules() {
        let (_core, mut state) = test_fixtures::copy_state(8, 14);
        {
            let grid = state
                .screen_mut()
                .grid_mut();
            grid.set_history_size(10);
            grid.set_height(4);
        }
        let mut render = CopyRenderState {
            history_offset: 3,
            cursor_x: 0,
            cursor_y: 2,
            mark_x: 0,
            mark_y: 0,
            show_mark: false,
            search_marks: &[],
            search_direction: SearchDirection::Backward,
            line_number_mode: CopyLineNumberMode::Default,
            line_number_width: 4,
            screen_width: 8,
        };
        let grid = state
            .screen()
            .grid();
        assert_eq!(render.line_number(grid, 1), 2);
        render.line_number_mode = CopyLineNumberMode::Absolute;
        assert_eq!(render.line_number(grid, 1), 9);
        render.line_number_mode = CopyLineNumberMode::Relative;
        assert_eq!(render.line_number(grid, 1), 1);
        render.line_number_mode = CopyLineNumberMode::Hybrid;
        assert_eq!(render.line_number(grid, 2), 10);
        assert_eq!(render.line_number(grid, 3), 1);
        assert_eq!(render.content_width(), 4);
        assert_eq!(render.cursor_offset(4), 7);
        render.line_number_width = 9;
        assert_eq!(render.content_width(), 1);
    }
}
