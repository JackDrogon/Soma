use super::border::{BorderCellType, border_cell};
use super::collection::{CollectItem, CollectKind};
use super::message_units::{
    MessageUnit, MessageUnits, build_message, crosses_column_bound, prints_as_one_column,
};
use super::{InitDrawingContext, WriterScreen, WriterTarget, screen_write_stop_sync};
use crate::emulator::drawing_context::DrawingContext;
use crate::emulator::grid::{Grid, GridFlags, LineFlags};
use crate::emulator::screen::{Screen, ScreenMode};
use crate::emulator::screen_output::{DrawingFlags, DrawingRanges, Redraw, ScreenOutputCommand, visible_width};
use crate::emulator::writer_borrow::WriterBorrow;
use crate::emulator::writer_dispatch_state::WriterDispatchState;
use crate::kernel::attributes::CellAttributes;
use crate::kernel::border::BoxLines;
use crate::kernel::cell::{Cell, CellFlags, GRID_DEFAULT_CELL};
use crate::kernel::colour::Colour;
use crate::kernel::error::bytes::ByteWriter;
use crate::kernel::geometry::Point;
use crate::kernel::model_key::PaneKey;
use crate::platform::log::LogBytes;
use crate::platform::text_diagnostics::{WidthTableExt, character_to_wide};
use crate::runtime::{DeadlineKind, DeadlineOwner};
use crate::text::utf8::Utf8Char;
use std::mem;
use std::ops::Range;
use std::time::Duration;
use tokio::time::Instant;

/// Writer-owned metadata for the pending ASCII run, whose bytes live in the screen's write line.
/// Mirrors `screen_write_ctx::item`; committing or inserting a clear transfers it to the line
/// and resets the pending item without replacing the line's reusable storage.
#[derive(Debug, Default)]
struct CollectBuffer {
    pending: CollectItem,
}

impl CollectBuffer {
    fn pending_width(&self) -> u32 {
        self.pending
            .used
    }

    fn wrap(&mut self) {
        self.pending
            .wrapped = true;
    }

    /// Extends the pending run with a single-column ASCII cell without advancing the screen cursor.
    /// The writer has already checked collection eligibility and room; the first cell supplies
    /// the style for the run. Implements the collection step of `screen_write_collect_add()`.
    fn push(&mut self, screen: &mut Screen, cell: &Cell) {
        if self
            .pending
            .used
            == 0
        {
            self.pending
                .cell = *cell;
        }
        let column = screen.cursor_x()
            + self
                .pending
                .used;
        self.pending
            .used += 1;
        let columns = screen
            .grid()
            .width();
        screen
            .write_line_mut(screen.cursor_y())
            .push_byte(
                column,
                columns,
                cell.character
                    .first_byte(),
            );
    }

    /// Discards collected items in the in-bounds visible rows `y..y + count`, retaining their bytes.
    /// Port of `screen_write_collect_clear()`; the pending writer item and grid are unchanged.
    fn clear(screen: &mut Screen, y: u32, count: u32) {
        for line in &mut screen.write_list_mut()[y as usize..(y + count) as usize] {
            line.clear();
        }
    }

    /// Rotates collected rows up within the inclusive scroll region after the grid has scrolled.
    /// Discards the top row's items, reuses its bytes at the bottom and appends a full-width clear.
    /// Port of `screen_write_collect_scroll()`; does not advance the collected scroll counter.
    fn scroll(screen: &mut Screen, background: Colour) {
        let (upper, lower) = screen.scroll_region();
        let width = screen
            .grid()
            .width();
        crate::log_debug!(
            "screen_write_collect_scroll: at {},{} (region {}-{})",
            screen.cursor_x(),
            screen.cursor_y(),
            upper,
            lower
        );
        Self::clear(screen, upper, 1);
        // Rotate the emptied top row to the bottom without losing its byte allocation.
        screen.write_list_mut()[upper as usize..=lower as usize].rotate_left(1);
        screen
            .write_line_mut(lower)
            .push(CollectItem {
                x: 0,
                used: width,
                kind: CollectKind::Clear {
                    background,
                },
                ..CollectItem::default()
            });
    }

    /// Queues a clear on the cursor row, trimming older output without modifying the grid.
    /// Port of `screen_write_collect_insert_clear()`; zero width is a no-op. The caller must
    /// have ended any pending text before its metadata is reused and transferred to the line.
    fn insert_clear(&mut self, screen: &mut Screen, x: u32, width: u32, background: Colour) {
        if width == 0 {
            return;
        }
        self.pending
            .x = x;
        self.pending
            .used = width;
        self.pending
            .kind = CollectKind::Clear {
            background,
        };
        screen
            .write_line_mut(screen.cursor_y())
            .insert(mem::take(&mut self.pending));
    }

    /// Replaces the cursor row's collected items with a full-width clear after the grid was cleared.
    /// Implements the collection step of `screen_write_clearline()`; transfers the pending item
    /// to the row and retains its byte allocation. Pending text must already have been committed.
    fn clear_line(&mut self, screen: &mut Screen, width: u32, background: Colour) {
        let line = screen.write_line_mut(screen.cursor_y());
        line.clear();
        self.pending
            .x = 0;
        self.pending
            .used = width;
        self.pending
            .kind = CollectKind::Clear {
            background,
        };
        line.push(mem::take(&mut self.pending));
    }

    /// Queues clears for cells already blanked in the grid, grouped by their retained backgrounds.
    /// Port of `screen_write_insert_clears()`; the cursor row and in-bounds column span stay fixed
    /// while adjacent equal-colour cells are collected, preserving their left-to-right order.
    fn insert_clears(&mut self, screen: &mut Screen, x: u32, width: u32) {
        let y = screen.cursor_y();
        let mut start = x;
        let mut background = Colour::Default;
        let end = x + width;
        for column in x..end {
            let cell_background = screen
                .grid()
                .view_cell(column, y)
                .background;
            if column == start {
                background = cell_background;
            } else if cell_background != background {
                crate::log_debug!("screen_write_insert_clears: from {}, size {}", start, column - start);
                self.insert_clear(screen, start, column - start, background);
                start = column;
                background = cell_background;
            }
        }
        let column = end.max(x);
        crate::log_debug!("screen_write_insert_clears: from {}, size {}", start, column - start);
        self.insert_clear(screen, start, column - start, background);
    }

    /// Transfers pending text to the cursor row, repairs leading wide-cell padding, then writes the grid.
    /// Implements the first part of `screen_write_collect_end()`: padding is blanked before text
    /// is stored, and its clear items are inserted only after the grid/text borrow ends.
    /// Returns the next column, or `None` for an empty run; the writer then moves its cursor,
    /// arms the offset deadline and clears trailing padding. Requires initialized row storage.
    fn commit(&mut self, screen: &mut Screen) -> Option<u32> {
        let pending = &mut self.pending;
        if pending.used == 0 {
            return None;
        }
        pending.x = screen.cursor_x();
        let Point {
            x: cursor_x,
            y: cursor_y,
        } = screen.cursor();
        let line = screen.write_line_mut(cursor_y);
        let item = line.insert(mem::take(pending));
        let columns = item.x as usize..(item.x + item.used) as usize;

        // Keep padding repair and text storage in one grid/line transaction, before queuing clears.
        let (blanked_start, blanked_width) = {
            let (grid, line) = screen.grid_and_write_line_mut(cursor_y);
            let text = line.text(columns);
            crate::log_debug!(
                "screen_write_collect_end: {} {} (at {},{})",
                item.used,
                LogBytes::new(text),
                cursor_x,
                cursor_y
            );
            let mut cell = Cell::default();
            let (mut start, mut width) = (0, 0);
            if cursor_x != 0 {
                let mut x = cursor_x;
                while x > 0 {
                    cell = grid.view_cell(x, cursor_y);
                    if !cell
                        .flags
                        .contains(CellFlags::PADDING)
                    {
                        break;
                    }
                    grid.clear_cell_keeping_background(x, cursor_y);
                    crate::log_debug!(
                        "screen_write_collect_end: padding erased (before) at {} (cx {})",
                        x,
                        cursor_x
                    );
                    x -= 1;
                }
                if x != cursor_x {
                    if x == 0 {
                        cell = grid.view_cell(0, cursor_y);
                    }
                    let character = &cell.character;
                    let flags = cell.flags;
                    if character.width() > 1 || flags.contains(CellFlags::PADDING) {
                        grid.clear_cell_keeping_background(x, cursor_y);
                        crate::log_debug!(
                            "screen_write_collect_end: padding erased (before) at {} (cx {})",
                            x,
                            cursor_x
                        );
                    }
                    start = x;
                    width = cursor_x - x;
                }
            }
            grid.view_set_cells(cursor_x, cursor_y, &item.cell, text);
            (start, width)
        };
        if blanked_width != 0 {
            self.insert_clears(screen, blanked_start, blanked_width);
        }
        Some(cursor_x + item.used)
    }

    /// Blanks remaining wide-cell padding at the cursor reached after committing the ASCII run.
    /// Implements the final part of `screen_write_collect_end()`; background-preserving clear
    /// items are queued after the grid borrow ends, without moving the cursor or emitting bytes.
    fn clear_tail(&mut self, screen: &mut Screen) {
        let Point {
            x: cursor_x,
            y: cursor_y,
        } = screen.cursor();
        let x = {
            let grid = screen.grid_mut();
            let mut x = cursor_x;
            while x < grid.width() {
                let cell = grid.view_cell(x, cursor_y);
                if !cell
                    .flags
                    .contains(CellFlags::PADDING)
                {
                    break;
                }
                grid.clear_cell_keeping_background(x, cursor_y);
                crate::log_debug!("screen_write_collect_end: padding erased (after) at {} (cx {})", x, cursor_x);
                x += 1;
            }
            x
        };
        if x != cursor_x {
            self.insert_clears(screen, cursor_x, x - cursor_x);
        }
    }
}

/// Scrolls awaiting emission; one batch always shares a clearing background.
#[derive(Debug, Default)]
struct CollectedScroll {
    lines: u32,
    background: Colour,
}

impl CollectedScroll {
    fn background(&self) -> Colour {
        self.background
    }
    fn set_background(&mut self, background: Colour) {
        self.background = background;
    }
    fn lines(&self) -> u32 {
        self.lines
    }
    fn add(&mut self, lines: u32) {
        self.lines += lines;
    }
    fn limit(&mut self, screen: &Screen) {
        self.lines = self
            .lines
            .min(screen.scroll_region_rows());
    }
    fn reset(&mut self) {
        self.lines = 0;
        self.background = Colour::Default;
    }
}

/// Pending region scrolls and reusable, screen-independent bytes for terminal emission.
/// Owns the scroll batch and payload allocation between screen borrows. Text is copied into
/// the payload before dispatch callbacks can re-enter, then the emptied allocation is restored.
#[derive(Debug, Default)]
struct FlushState {
    scroll: CollectedScroll,
    emission: Vec<u8>,
}

impl FlushState {
    fn scroll(&mut self) -> &mut CollectedScroll {
        &mut self.scroll
    }

    /// Holds a collected scroll in the pane's sync tracker, falling back to dirty rows when unsafe.
    /// Port of `screen_write_sync_scroll_dirty()`; pane effects run only with the screen released.
    ///
    /// # Panics
    /// Panics if a pane-backed writer loses its registered synchronized-output state.
    fn defer_scroll(
        &self,
        borrow: WriterBorrow<'_>,
        screen: &mut WriterScreen<'_>,
        dispatch: &WriterDispatchState,
    ) {
        let (upper, lower) = screen.scroll_region();
        let height = screen
            .grid()
            .height();
        let rows = screen.scroll_region_rows();
        let count = self
            .scroll
            .lines()
            .min(rows);
        let pane = dispatch.pane_key();
        let overlay = pane.is_some()
            && borrow
                .pane()
                .expect("pane facts were supplied")
                .overlay_scrollbar_visible();
        if pane.is_none() || count == rows || lower >= height || overlay {
            dispatch.should_draw_lines(borrow.output(), screen, upper, rows);
            return;
        }
        let key = pane.expect("deferred scroll has a pane");
        screen.released(|| {
            borrow
                .screens()
                .with_pane_mut(key, |screens| {
                    screens
                        .sync_output_mut()
                        .scroll(
                            height,
                            upper,
                            lower,
                            count,
                            self.scroll
                                .background(),
                        );
                })
                .expect("synchronized pane screens are registered");
            borrow.redraw_scrollbar(key);
        });
    }

    /// Emits collected scrolling before line items, or requests redraw when incremental scrolling is unsafe.
    /// Port of `screen_write_collect_flush_scrolled()`; obscuration or an overlay scrollbar returns
    /// false. Otherwise caps the scroll count, clips the lower edge, emits scroll-up and redraws
    /// the scrollbar in order. Registry access and callbacks run with the writer screen released.
    fn flush_scrolled(
        &mut self,
        borrow: WriterBorrow<'_>,
        screen: &mut WriterScreen<'_>,
        dispatch: &mut WriterDispatchState,
    ) -> bool {
        // Step 1: resolve obscuration and overlay fallback before altering the pending scroll count.
        let pane = dispatch.pane_key();
        let mut context = DrawingContext::default();
        dispatch.initialize(borrow.output(), screen, &mut context, true, true);
        if context
            .flags()
            .contains(DrawingFlags::PANE_OBSCURED)
            && pane.is_some()
        {
            dispatch.redraw_pane(borrow.output(), screen, &mut context);
            return false;
        }
        let overlay_visible = pane.is_some()
            && borrow
                .pane()
                .expect("pane facts were supplied")
                .overlay_scrollbar_visible();
        if overlay_visible {
            let key = dispatch
                .pane_key()
                .expect("pane writer has no pane key");
            screen.released(|| {
                borrow
                    .screens()
                    .mark_redraw(key)
            });
            return false;
        }
        // Step 2: cap the scroll to its region and clip terminal output to the window's lower edge.
        let (upper, lower) = screen.scroll_region();
        crate::log_debug!(
            "screen_write_collect_flush_scrolled: scrolled {} (region {}-{})",
            self.scroll
                .lines(),
            upper,
            lower
        );
        self.scroll
            .limit(screen);
        if pane.is_some() {
            Self::clip_scroll_to_window(borrow, &mut context);
        }
        // Step 3: emit scrolling before refreshing the scrollbar, preserving the original release boundaries.
        context.clear_with(
            self.scroll
                .background(),
        );
        dispatch.send(
            borrow.output(),
            screen,
            ScreenOutputCommand::ScrollUp(
                self.scroll
                    .lines(),
            ),
            &mut context,
        );
        if let Some(key) = pane {
            screen.released(|| borrow.redraw_scrollbar(key));
        }
        true
    }

    /// Clips incremental scrolling to the pane's visible bottom edge, without changing the screen region.
    /// Part of `screen_write_collect_flush_scrolled()`; called only for a pane-backed writer.
    ///
    /// # Panics
    /// Panics if pane facts are absent or the hidden height exceeds the bounded pane height.
    #[inline]
    fn clip_scroll_to_window(borrow: WriterBorrow<'_>, context: &mut DrawingContext) {
        let geometry = borrow
            .pane()
            .expect("pane facts were supplied");
        let pane_bottom = i64::from(
            geometry
                .position
                .y,
        ) + i64::from(
            geometry
                .size
                .height,
        );
        let window_rows = geometry
            .window_size
            .height;
        if pane_bottom <= i64::from(window_rows) {
            return;
        }
        let hidden_rows = u32::try_from(pane_bottom - i64::from(window_rows)).expect("bounded pane height");
        *context.scroll_lower_mut() = context
            .scroll_lower()
            .saturating_sub(hidden_rows);
    }

    /// Emits each collected item's uncovered column spans and removes only items with a written span.
    /// Port of `screen_write_collect_flush_line()`; returns the number of emitted spans, or zero
    /// for a row outside the window. Requires an initialized collected row in column order.
    /// Cursor setup and callbacks keep their release boundaries; text is copied before initialization
    /// can re-enter the screen, and the reusable payload is taken/restored once for this line.
    fn flush_line(
        &mut self,
        borrow: WriterBorrow<'_>,
        screen: &mut WriterScreen<'_>,
        dispatch: &mut WriterDispatchState,
        y: u32,
    ) -> u32 {
        // Step 1: reject empty/off-window rows and resolve uncovered spans before taking emission storage.
        if screen
            .write_line_mut(y)
            .items()
            .is_empty()
        {
            return 0;
        }
        let Some((ranges, pane_x)) = Self::line_visibility(borrow, screen, dispatch, y) else {
            return 0;
        };
        let mut context = DrawingContext::default();
        // Client callbacks may re-enter the screen; payload bytes must have their own allocation.
        let mut bytes = mem::take(&mut self.emission);
        let mut sent = 0;
        let mut last = u32::MAX;
        let mut index = 0;
        // Step 2: emit each item's intersections; copy text before initialization can re-enter the screen.
        while {
            let line = screen.write_line_mut(y);
            index
                < line
                    .items()
                    .len()
        } {
            let item = {
                let line = screen.write_line_mut(y);
                line.items()[index]
            };
            crate::log_debug!("collect list: x={} (last {}), y={}, used={}", item.x, last, y, item.used);
            if last != u32::MAX && item.x <= last {
                crate::fatalx!("collect list bad order: {} <= {}", item.x, last);
            }
            let mut written = false;
            let item_start = item.x as i32;
            let item_end = (item.x + item.used) as i32;
            for range in ranges
                .iter()
                .filter(|range| !range.is_empty())
            {
                let visible = range.start as i32..range.end as i32;
                let Some(columns) = intersect_columns(item_start..item_end, visible, pane_x) else {
                    continue;
                };
                let (write_start, write_end) = (columns.start, columns.end);
                let width = write_end - write_start;
                dispatch.set_cursor(borrow.output(), screen, Some(write_start), Some(y));
                if item.kind == CollectKind::Text {
                    bytes.clear();
                    let line = screen.write_line_mut(y);
                    bytes.extend_from_slice(line.text(write_start as usize..write_end as usize));
                }
                Self::flush_span(borrow, screen, dispatch, &mut context, &item, &bytes, width);
                sent += 1;
                written = true;
            }
            // Step 3: retire only emitted items, then return the cleared payload allocation after the loop.
            if written {
                last = item.x;
                screen
                    .write_line_mut(y)
                    .remove(index);
            } else {
                index += 1;
            }
        }
        bytes.clear();
        self.emission = bytes;
        sent
    }

    /// Resolves a collected row's uncovered window spans and signed pane origin before emission starts.
    /// Part of `screen_write_collect_flush_line()`; an off-window row leaves its items pending.
    ///
    /// # Panics
    /// Panics if a pane-backed writer has no supplied pane facts.
    #[inline]
    fn line_visibility(
        borrow: WriterBorrow<'_>,
        screen: &mut WriterScreen<'_>,
        dispatch: &WriterDispatchState,
        y: u32,
    ) -> Option<(DrawingRanges, i32)> {
        let (window_columns, window_rows, pane_x, pane_y) = match dispatch.pane_key() {
            None => {
                let grid = screen.grid();
                (grid.width(), grid.height(), 0, 0)
            }
            Some(_) => {
                let geometry = borrow
                    .pane()
                    .expect("pane facts were supplied");
                (
                    geometry
                        .window_size
                        .width,
                    geometry
                        .window_size
                        .height,
                    geometry
                        .position
                        .x,
                    geometry
                        .position
                        .y,
                )
            }
        };
        let window_y = pane_y + y as i32;
        if !(0..window_rows as i32).contains(&window_y) {
            return None;
        }
        let ranges = dispatch.uncovered_ranges(borrow.output(), screen, 0, window_y, window_columns);
        Some((ranges, pane_x))
    }

    /// Emits a visible collected clear or copied text span, redrawing text if initialization finds it obscured.
    /// Part of `screen_write_collect_flush_line()`; text bytes must not borrow the screen across callbacks.
    #[inline]
    fn flush_span(
        borrow: WriterBorrow<'_>,
        screen: &mut WriterScreen<'_>,
        dispatch: &mut WriterDispatchState,
        context: &mut DrawingContext,
        item: &CollectItem,
        bytes: &[u8],
        width: u32,
    ) {
        if let CollectKind::Clear {
            background,
        } = item.kind
        {
            dispatch.initialize(borrow.output(), screen, context, true, false);
            context.clear_with(background);
            dispatch.send(borrow.output(), screen, ScreenOutputCommand::ClearCharacters(width), context);
            return;
        }
        dispatch.initialize(borrow.output(), screen, context, false, true);
        let obscured = context
            .flags()
            .contains(DrawingFlags::PANE_OBSCURED);
        if !obscured && item.wrapped {
            context
                .flags_mut()
                .insert(DrawingFlags::WRAPPED);
        }
        let command = if obscured {
            ScreenOutputCommand::RedrawLine(width)
        } else {
            ScreenOutputCommand::Cells {
                cell: &item.cell,
                bytes,
            }
        };
        dispatch.send(borrow.output(), screen, command, context);
    }

    /// Flushes scrolls before collected rows, or discards items already represented by a deferred redraw.
    /// Port of `screen_write_collect_flush()`; synchronized output marks dirty rows before discard.
    /// A successful scroll-only flush leaves line items pending; a full incremental flush restores
    /// the cursor after all rows. Redraw checks and terminal callbacks release the writer screen.
    fn flush(
        &mut self,
        borrow: WriterBorrow<'_>,
        screen: &mut WriterScreen<'_>,
        dispatch: &mut WriterDispatchState,
        scroll_only: bool,
        from: &str,
    ) {
        let rows = screen
            .grid()
            .height();
        let pane_redrawn = match dispatch.pane_key() {
            None => false,
            Some(key) => screen.released(|| {
                borrow
                    .screens()
                    .drawing_suppressed(key)
            }),
        };
        if !pane_redrawn {
            if screen
                .mode()
                .contains(ScreenMode::SYNC)
            {
                if self
                    .scroll
                    .lines()
                    != 0
                {
                    self.defer_scroll(borrow, screen, dispatch);
                }
                for y in 0..rows {
                    if !screen
                        .write_line_mut(y)
                        .items()
                        .is_empty()
                    {
                        dispatch.should_draw_lines(borrow.output(), screen, y, 1);
                    }
                }
            } else if self
                .scroll
                .lines()
                == 0
                || self.flush_scrolled(borrow, screen, dispatch)
            {
                self.scroll
                    .reset();
                if scroll_only {
                    return;
                }
                let cursor = screen.cursor();
                let mut sent = 0;
                for y in 0..rows {
                    sent += self.flush_line(borrow, screen, dispatch, y);
                }
                screen.set_cursor(cursor);
                crate::log_debug!("screen_write_collect_flush: flushed {} items ({})", sent, from);
                return;
            }
        }
        CollectBuffer::clear(screen, 0, rows);
        self.scroll
            .reset();
    }
}

/// Intersects a collected half-open span with an uncovered window span, returning screen columns.
/// Extracted from `screen_write_collect_flush_line()`; `pane_x` is the signed window offset.
/// Disjoint or empty intersections return `None`. The intersection cannot start before the
/// collected item's nonnegative column, so the returned bounds index existing line storage.
fn intersect_columns(item: Range<i32>, visible: Range<i32>, pane_x: i32) -> Option<Range<u32>> {
    if item.start + pane_x >= visible.end || item.end + pane_x <= visible.start {
        return None;
    }
    let start = if visible.start > item.start + pane_x {
        visible.start - pane_x
    } else {
        item.start
    };
    let end = if item.end + pane_x > visible.end {
        visible.end - pane_x
    } else {
        item.end
    };
    if end <= start {
        return None;
    }
    Some(start as u32..end as u32)
}

/// A value view of the screen-owned scroll region, never a second mutable copy of it.
#[derive(Clone, Copy, Debug)]
struct ScrollRegion {
    upper: u32,
    lower: u32,
    rows: u32,
}

impl ScrollRegion {
    /// Snapshots the inclusive region bounds and row count without retaining a screen borrow.
    fn read(screen: &Screen) -> Self {
        let (upper, lower) = screen.scroll_region();
        Self {
            upper,
            lower,
            rows: screen.scroll_region_rows(),
        }
    }

    /// Interprets a zero scroll parameter as one row and caps nonzero counts at the region height.
    fn count(self, count: u32) -> u32 {
        if count == 0 { 1 } else { count.min(self.rows) }
    }

    fn cursor_outside(self, row: u32) -> bool {
        row < self.upper || row > self.lower
    }
}

/// Classification of a Jamo addition: non-Jamo, syllable starter, valid continuation or rejected continuation.
/// Mirrors tmux's `hanguljamo_state` values used by screen-cell combination; it owns no text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct HangulJamoState(u32);
impl HangulJamoState {
    pub const HANGULJAMO_STATE_NOT_HANGULJAMO: Self = Self(0);
    pub const HANGULJAMO_STATE_CHOSEONG: Self = Self(1);
    pub const HANGULJAMO_STATE_COMPOSABLE: Self = Self(2);
    pub const HANGULJAMO_STATE_NOT_COMPOSABLE: Self = Self(3);
}

/// U+1F1E6 to U+1F1FF, the letters flags are spelled with.
#[inline]
fn is_regional_indicator(codepoint: u32) -> bool {
    (0x1f1e6..=0x1f1ff).contains(&codepoint)
}

/// Regional indicators encoded anywhere in `bytes` (F0 9F 87 A6 to F0 9F 87 BF).
fn regional_indicator_count(bytes: &[u8]) -> usize {
    bytes
        .windows(4)
        .filter(|sequence| matches!(sequence, [0xf0, 0x9f, 0x87, 0xa6..=0xbf]))
        .count()
}

/// Whether `add` joins `with`: a second regional indicator completing a flag, or an
/// emoji that takes a skin tone next to a skin tone modifier.
pub fn should_combine(with: &Utf8Char, add: &Utf8Char) -> bool {
    let Some(with_codepoint) = character_to_wide(with) else {
        return false;
    };
    let Some(add_codepoint) = character_to_wide(add) else {
        return false;
    };
    if is_regional_indicator(add_codepoint) && is_regional_indicator(with_codepoint) {
        return regional_indicator_count(with.as_bytes()) == 1 && regional_indicator_count(add.as_bytes()) == 1;
    }
    let takes_skin_tone = matches!(
        add_codepoint,
        0x261d
            | 0x26f9
            | 0x270a..=0x270d
            | 0x1f44b..=0x1f450
            | 0x1f466..=0x1f469
            | 0x1f46e
            | 0x1f470..=0x1f478
            | 0x1f47c
            | 0x1f481..=0x1f483
            | 0x1f485..=0x1f487
            | 0x1f4aa
            | 0x1f575
            | 0x1f57a
            | 0x1f590
            | 0x1f595
            | 0x1f596
            | 0x1f645..=0x1f647
            | 0x1f64b..=0x1f64f
            | 0x1f6b4..=0x1f6b6
            | 0x1f926
            | 0x1f937..=0x1f939
            | 0x1f93d
            | 0x1f93e
            | 0x1f9b5
            | 0x1f9b6
            | 0x1f9b8
            | 0x1f9b9
            | 0x1f9cd..=0x1f9cf
            | 0x1f9d1..=0x1f9df
    );
    takes_skin_tone && (0x1f3fb..=0x1f3ff).contains(&with_codepoint)
}

/// The Hangul Jamo blocks (U+1100-U+11FF, U+A960-U+A97F, U+D7B0-U+D7FF) split by the
/// part of a syllable a letter can be and by age.
#[derive(Clone, Copy, PartialEq, Eq)]
enum JamoSubclass {
    NotJamo,
    Choseong,
    OldChoseong,
    ChoseongFiller,
    JungseongFiller,
    Jungseong,
    OldJungseong,
    Jongseong,
    OldJongseong,
    ExtendedOldChoseong,
    ExtendedOldJungseong,
    ExtendedOldJongseong,
}

/// The part of a syllable a Jamo letter is: initial consonant, vowel or final consonant.
#[derive(Clone, Copy, PartialEq, Eq)]
enum JamoClass {
    NotJamo,
    Choseong,
    Jungseong,
    Jongseong,
}

impl From<JamoSubclass> for JamoClass {
    /// Collapses modern, old and filler subclasses into their syllable position.
    fn from(subclass: JamoSubclass) -> Self {
        match subclass {
            JamoSubclass::Choseong
            | JamoSubclass::ChoseongFiller
            | JamoSubclass::OldChoseong
            | JamoSubclass::ExtendedOldChoseong => Self::Choseong,
            JamoSubclass::Jungseong
            | JamoSubclass::JungseongFiller
            | JamoSubclass::OldJungseong
            | JamoSubclass::ExtendedOldJungseong => Self::Jungseong,
            JamoSubclass::Jongseong | JamoSubclass::OldJongseong | JamoSubclass::ExtendedOldJongseong => {
                Self::Jongseong
            }
            JamoSubclass::NotJamo => Self::NotJamo,
        }
    }
}

/// The subclass of the three-byte UTF-8 sequence `bytes`.
fn jamo_subclass(bytes: [u8; 3]) -> JamoSubclass {
    match bytes {
        [0xe1, 0x84, 0x80..=0x92] => JamoSubclass::Choseong,
        [0xe1, 0x84, 0x93..=0xbf] => JamoSubclass::OldChoseong,
        [0xe1, 0x85, 0x9f] => JamoSubclass::ChoseongFiller,
        [0xe1, 0x85, 0xa0] => JamoSubclass::JungseongFiller,
        [0xe1, 0x85, 0x80..=0x9e] => JamoSubclass::OldChoseong,
        [0xe1, 0x85, 0xa1..=0xb5] => JamoSubclass::Jungseong,
        [0xe1, 0x85, 0xb6..=0xbf] => JamoSubclass::OldJungseong,
        [0xe1, 0x86, 0x80..=0xa7] => JamoSubclass::OldJungseong,
        [0xe1, 0x86, 0xa8..=0xbf] => JamoSubclass::Jongseong,
        [0xe1, 0x87, 0x80..=0x82] => JamoSubclass::Jongseong,
        [0xe1, 0x87, 0x83..=0xbf] => JamoSubclass::OldJongseong,
        [0xea, 0xa5, 0xa0..=0xbc] => JamoSubclass::ExtendedOldChoseong,
        [0xed, 0x9e, 0xb0..=0xbf] => JamoSubclass::ExtendedOldJungseong,
        [0xed, 0x9f, 0x80..=0x86] => JamoSubclass::ExtendedOldJungseong,
        [0xed, 0x9f, 0x8b..=0xbb] => JamoSubclass::ExtendedOldJongseong,
        _ => JamoSubclass::NotJamo,
    }
}

#[inline]
fn jamo_class(bytes: [u8; 3]) -> JamoClass {
    jamo_subclass(bytes).into()
}

/// How `character` relates to `previous`: an initial consonant starts a syllable, and a
/// vowel after an initial consonant or a final consonant after a vowel continues one.
fn jamo_state(previous: &Utf8Char, character: &Utf8Char) -> HangulJamoState {
    let Ok(bytes) = <[u8; 3]>::try_from(character.as_bytes()) else {
        return HangulJamoState::HANGULJAMO_STATE_NOT_HANGULJAMO;
    };
    let class_before = match jamo_class(bytes) {
        JamoClass::NotJamo => return HangulJamoState::HANGULJAMO_STATE_NOT_HANGULJAMO,
        JamoClass::Choseong => return HangulJamoState::HANGULJAMO_STATE_CHOSEONG,
        JamoClass::Jungseong => JamoClass::Choseong,
        JamoClass::Jongseong => JamoClass::Jungseong,
    };
    // `previous` may already hold a combined sequence; its last letter is what counts.
    match previous
        .as_bytes()
        .last_chunk::<3>()
    {
        Some(&last) if jamo_class(last) == class_before => HangulJamoState::HANGULJAMO_STATE_COMPOSABLE,
        _ => HangulJamoState::HANGULJAMO_STATE_NOT_COMPOSABLE,
    }
}

/// How `character` extends the Hangul Jamo sequence ending in `previous`.
pub fn hanguljamo_check_state(previous: &Utf8Char, character: &Utf8Char) -> HangulJamoState {
    jamo_state(previous, character)
}

/// Pending collection, reusable emission storage and target dispatch retained between screen borrows.
/// Owns the non-screen parts of tmux's `screen_write_ctx`; resuming must use the same target screen.
#[derive(Default)]
pub struct WriterState {
    dispatch: WriterDispatchState,
    collect: CollectBuffer,
    flush: FlushState,
}

impl std::fmt::Debug for WriterState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WriterState")
            .field("dispatch", &self.dispatch)
            .field("collect", &self.collect)
            .field("flush", &self.flush)
            .finish()
    }
}

/// Exclusive screen mutation with explicit release boundaries for reentrant terminal emission.
/// Replaces tmux's `screen_write_ctx`: owns writing state and borrows or temporarily takes the screen.
/// Pending output is committed by `finish`, not by dropping the writer.
pub struct ScreenWriter<'screen> {
    borrow: WriterBorrow<'screen>,
    state: WriterState,
    screen: WriterScreen<'screen>,
}

/// Output decisions from storing one cell; selection and wide-cell repairs can forbid an unchanged-cell skip.
struct CellWrite {
    /// No insertion, wide-cell repair or selection requires the unchanged cell to be emitted.
    skip: bool,
    /// Overwriting a wide cell cleared fragments beyond this cell's own columns.
    redraw: bool,
    selected: bool,
    /// Preserve the stored selection flags if an output callback removes the live selection before styling.
    drawn: Cell,
}

impl<'screen> ScreenWriter<'screen> {
    /// Resumes writing with retained state for this screen, initializing its write lines if absent.
    /// The state and screen must belong to the same writing operation; no output is flushed here.
    pub fn resume(
        borrow: WriterBorrow<'screen>,
        screen: impl Into<WriterScreen<'screen>>,
        state: WriterState,
    ) -> Self {
        let mut screen = screen.into();
        if screen
            .write_list()
            .is_empty()
        {
            screen.reset_write_lines();
        }
        Self {
            borrow,
            state,
            screen,
        }
    }

    /// Starts fresh pane-targeted writing; the pane must remain registered throughout the operation.
    /// Port of `screen_write_start_pane()`; releases the screen for the pane identity/position lookup.
    pub fn start_pane(
        borrow: WriterBorrow<'screen>,
        key: PaneKey,
        screen: impl Into<WriterScreen<'screen>>,
    ) -> Self {
        let screen = screen.into();
        let facts = borrow
            .pane()
            .expect("pane facts were supplied");
        let (id, position) = (facts.id, facts.position);
        let state = WriterState {
            dispatch: WriterDispatchState::for_pane(key),
            ..WriterState::default()
        };
        let writer = Self::resume(borrow, screen, state);
        let grid = writer
            .screen
            .grid();
        crate::log_debug!(
            "screen_write_start_pane: size {}x{}, pane %{} (at {},{})",
            grid.width(),
            grid.height(),
            id.get(),
            position.x,
            position.y
        );
        writer
    }

    /// Starts fresh writing with target-specific context initialization at emission boundaries.
    /// Port of `screen_write_start_callback()`; the initializer may re-enter the released screen.
    pub(crate) fn start_callback(
        borrow: WriterBorrow<'screen>,
        screen: impl Into<WriterScreen<'screen>>,
        initialize: Option<InitDrawingContext>,
        target: WriterTarget,
    ) -> Self {
        let state = WriterState {
            dispatch: WriterDispatchState::for_callback(initialize, target),
            ..WriterState::default()
        };
        let writer = Self::resume(borrow, screen, state);
        let grid = writer
            .screen
            .grid();
        crate::log_debug!("screen_write_start_callback: size {}x{}, with callback", grid.width(), grid.height());
        writer
    }

    /// Starts fresh non-pane writing with default output setup and no client selector.
    /// Port of `screen_write_start()`; screen changes still occur even when nothing is emitted.
    pub fn start(borrow: WriterBorrow<'screen>, screen: impl Into<WriterScreen<'screen>>) -> Self {
        let writer = Self::resume(borrow, screen, WriterState::default());
        let grid = writer
            .screen
            .grid();
        crate::log_debug!("screen_write_start: size {}x{}, no pane", grid.width(), grid.height());
        writer
    }

    /// Starts detached scratch writing with the same role borrow, but no output target or pending state.
    pub fn start_scratch<'scratch>(&self, screen: &'scratch mut Screen) -> ScreenWriter<'scratch>
    where
        'screen: 'scratch,
    {
        ScreenWriter::start(self.borrow, screen)
    }

    /// Moves the pane's base screen out for exclusive writing; emission boundaries return it temporarily.
    pub fn start_moved(borrow: WriterBorrow<'screen>, pane: PaneKey) -> Self {
        let screen = borrow
            .screens()
            .take_base(pane);
        Self::start_pane(
            borrow,
            pane,
            WriterScreen::Moved {
                store: borrow.screens(),
                pane,
                screen: Some(screen),
            },
        )
    }

    /// Restores a moved screen to its owner while `run` may re-enter it, then takes it back.
    /// No screen borrow may survive this boundary; borrowed caller-owned screens stay in place.
    pub fn released<R>(&mut self, run: impl FnOnce() -> R) -> R {
        self.screen
            .released(run)
    }

    /// Commits the pending run, flushes output, then returns any moved screen to its owner.
    /// Port of `screen_write_stop()`; these emission steps are explicit and never done from Drop.
    pub fn finish(&mut self) {
        self.collect_end();
        self.collect_flush(false, "screen_write_stop");
        self.screen
            .restore();
    }

    /// Transfers persistent collection/dispatch storage out of this writer without implicitly flushing it.
    /// Callers that need emission must call `finish()` first; moved-screen ownership is restored on drop.
    pub fn into_state(self) -> WriterState {
        self.state
    }

    /// Reuses only emission storage; target identity, collection and synchronization start fresh.
    pub(crate) fn reuse_buffers(&mut self, previous: &mut WriterState) {
        mem::swap(
            &mut self
                .state
                .flush
                .emission,
            &mut previous
                .flush
                .emission,
        );
        self.state
            .dispatch
            .reuse_drawing_buffer(&mut previous.dispatch);
    }

    /// Borrows the currently owned target screen; the reference must end before any release callback.
    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    /// Exclusively borrows the target; direct changes do not themselves collect or emit terminal output.
    pub fn screen_mut(&mut self) -> &mut Screen {
        &mut self.screen
    }

    /// Reads the registered pane's signed window origin while the screen is released, or zero without a pane.
    fn pane_offset(&mut self) -> Point<i32> {
        let output = self
            .borrow
            .output();
        let dispatch = &self
            .state
            .dispatch;
        self.screen
            .released(|| dispatch.pane_offset(output))
    }
    fn pane_key(&self) -> Option<PaneKey> {
        self.state
            .dispatch
            .pane_key()
    }

    /// Moves specified axes, allowing the pending-wrap column; `None` preserves the corresponding axis.
    /// Port of `screen_write_set_cursor()`; pane output releases the screen to coalesce an offset deadline.
    pub fn set_cursor(&mut self, x: Option<u32>, y: Option<u32>) {
        self.state
            .dispatch
            .set_cursor(
                self.borrow
                    .output(),
                &mut self.screen,
                x,
                y,
            );
    }

    /// Captures the old cursor/region before target initialization and first synchronization emission.
    /// Port of `screen_write_initctx()`; style and initialization callbacks run with the screen released.
    pub(super) fn init_tty_context(
        &mut self,
        context: &mut DrawingContext,
        is_sync: bool,
        check_obscured: bool,
    ) {
        self.state
            .dispatch
            .initialize(
                self.borrow
                    .output(),
                &mut self.screen,
                context,
                is_sync,
                check_obscured,
            );
    }

    /// Captures command drawing data before releasing the screen for synchronous client callbacks.
    /// The command payload must not borrow the screen; an absent client selector emits nothing.
    fn dispatch(&mut self, command: ScreenOutputCommand<'_>, context: &mut DrawingContext) {
        self.state
            .dispatch
            .send(
                self.borrow
                    .output(),
                &mut self.screen,
                command,
                context,
            );
    }

    /// Queries uncovered window-coordinate spans with the screen released for pane/layout access.
    fn uncovered_ranges(&mut self, x: i32, y: i32, width: u32) -> DrawingRanges {
        self.state
            .dispatch
            .uncovered_ranges(
                self.borrow
                    .output(),
                &mut self.screen,
                x,
                y,
                width,
            )
    }

    /// Suppresses incremental output for redraw/drop or sync, recording synchronized dirty rows.
    /// Port of `screen_write_should_draw_lines()`; releases the screen and must be rechecked after callbacks.
    fn should_draw_lines(&mut self, y: u32, count: u32) -> bool {
        self.state
            .dispatch
            .should_draw_lines(
                self.borrow
                    .output(),
                &mut self.screen,
                y,
                count,
            )
    }

    fn should_draw_line(&mut self, y: u32) -> bool {
        self.should_draw_lines(y, 1)
    }

    /// Redraws uncovered spans of a screen-relative row; requires a registered pane target.
    /// Port of `screen_write_redraw_line()`; visibility queries and client output release the screen.
    pub(super) fn redraw_line(&mut self, context: &mut DrawingContext, y: u32) {
        self.state
            .dispatch
            .redraw_line(
                self.borrow
                    .output(),
                &mut self.screen,
                context,
                y,
            );
    }

    /// Sends the held scroll first so unchanged rows move without being painted again.
    pub(super) fn flush_sync_dirty(&mut self) -> u32 {
        let borrow = self.borrow;
        let key = self
            .pane_key()
            .expect("synchronized writer has a pane");
        let scroll = self.released(|| {
            borrow
                .screens()
                .with_pane_mut(key, |screens| {
                    screens
                        .sync_output_mut()
                        .take_scroll()
                })
                .expect("synchronized pane screens are registered")
        });
        let mut context = DrawingContext::default();
        self.init_tty_context(&mut context, true, true);
        if let Some(scroll) = scroll {
            self.apply_sync_scroll(key, &mut context, scroll);
        }
        // Keep the tracker installed while scroll fallbacks fan out to clients, then take the final rows.
        let dirty = self.released(|| {
            if borrow
                .screens()
                .pane_redraw_pending(key)
            {
                return Vec::new();
            }
            borrow
                .screens()
                .with_pane_mut(key, |screens| std::mem::take(screens.sync_dirty_rows_mut()))
                .expect("synchronized pane screens are registered")
        });
        let mut lines = 0;
        for (row, dirty) in dirty
            .into_iter()
            .enumerate()
        {
            if dirty {
                self.redraw_line(&mut context, row as u32);
                lines += 1;
            }
        }
        lines
    }

    /// Applies a taken sync scroll once, or marks its rows for redraw when geometry/visibility prevents it.
    /// Port of `screen_write_sync_apply_scroll()`; the pane must remain registered, and its tracker stays
    /// installed through output callbacks. Restores the context's live scroll bounds after emission.
    fn apply_sync_scroll(
        &mut self,
        key: PaneKey,
        context: &mut DrawingContext,
        scroll: super::dirty_rows::SyncScroll,
    ) {
        let borrow = self.borrow;
        let height = self
            .screen
            .grid()
            .height();
        let facts = borrow
            .pane()
            .expect("pane facts were supplied");
        let bottom = facts
            .position
            .y
            + facts
                .size
                .height as i32;
        let window_height = facts
            .window_size
            .height;
        let redraw = borrow
            .screens()
            .pane_redraw_pending(key);
        if redraw {
            return;
        }
        if scroll.lower >= height || scroll.upper > scroll.lower {
            self.released(|| {
                borrow
                    .screens()
                    .with_pane_mut(key, |screens| {
                        screens
                            .sync_output_mut()
                            .mark(height, 0, height)
                    })
                    .expect("synchronized pane screens are registered")
            });
            return;
        }
        if context
            .flags()
            .contains(DrawingFlags::PANE_OBSCURED)
            || facts.overlay_scrollbar_visible()
        {
            self.released(|| {
                borrow
                    .screens()
                    .with_pane_mut(key, |screens| {
                        screens
                            .sync_output_mut()
                            .redraw_scroll_region()
                    })
                    .expect("synchronized pane screens are registered")
            });
            return;
        }
        context.set_scroll_region((scroll.upper, scroll.lower));
        if bottom > window_height as i32 {
            *context.scroll_lower_mut() -= (bottom - window_height as i32) as u32;
        }
        context.clear_with(scroll.background);
        self.state
            .dispatch
            .send_sync_scroll(borrow.output(), &mut self.screen, context, scroll.count);
        context.set_scroll_region(
            self.screen
                .scroll_region(),
        );
    }

    /// Emits directly unless the context marks a live pane obscured, then redraws the requested scope.
    /// Both paths release the screen for callbacks; pane redraw/drop can stop client fan-out.
    fn dispatch_or_redraw(
        &mut self,
        context: &mut DrawingContext,
        command: ScreenOutputCommand<'_>,
        redraw: Redraw,
    ) {
        self.state
            .dispatch
            .dispatch_or_redraw(
                self.borrow
                    .output(),
                &mut self.screen,
                context,
                command,
                redraw,
            );
    }

    /// Initializes synchronized drawing state, then executes the target's redraw route if installed.
    /// The output service runs with the screen released and records damage for every target row.
    pub(in crate::emulator) fn request_redraw(&mut self) {
        let mut context = DrawingContext::default();
        self.init_tty_context(&mut context, true, false);
        if context
            .redraw_route()
            .is_some()
        {
            let output = self
                .borrow
                .output();
            let rows = context
                .size()
                .height;
            self.released(|| output.redraw(&context, 0, rows));
        }
    }

    /// Enables synchronized output and arms the registered pane's one-second expiry; `None` is a no-op.
    /// Port of `screen_write_start_sync()`; deadline access occurs with the screen released.
    pub(crate) fn start_sync(&mut self, pane: Option<PaneKey>) {
        let Some(key) = pane else { return };
        self.screen_mut()
            .insert_mode(ScreenMode::SYNC);
        let borrow = self.borrow;
        self.released(|| {
            let id = borrow
                .pane()
                .expect("pane facts were supplied")
                .id;
            let screens = borrow.screens();
            let order = screens
                .with_pane(key, |screens| screens.sync_deadline_order())
                .flatten()
                .expect("registered pane has a synchronized-output deadline order");
            let deadlines = borrow.deadlines();
            deadlines
                .records()
                .borrow_mut()
                .register(
                    DeadlineOwner::Pane(key),
                    DeadlineKind::PaneSynchronizedOutput,
                    order,
                    Instant::now() + Duration::from_secs(1),
                );
            crate::log_debug!("screen_write_start_sync: %{} started sync mode", id.get());
        });
    }

    /// Flushes held collection before stopping pane sync and redrawing dirty rows outside the screen borrow.
    /// Port of `screen_write_end_sync()`; a non-pane writer has no synchronization owner to stop.
    pub(crate) fn end_sync(&mut self) {
        let Some(key) = self.pane_key() else { return };
        if self
            .screen
            .mode()
            .contains(ScreenMode::SYNC)
        {
            self.collect_flush(false, "screen_write_end_sync");
        }
        let borrow = self.borrow;
        self.released(|| screen_write_stop_sync(borrow, key));
    }

    /// Commits a pending ASCII run, moves the cursor, then clears trailing wide-character padding.
    /// Port of `screen_write_collect_end()`; an empty run does nothing, and cursor movement may release the screen.
    pub(crate) fn collect_end(&mut self) {
        let Some(end) = self
            .state
            .collect
            .commit(&mut self.screen)
        else {
            return;
        };
        self.set_cursor(Some(end), None);
        self.state
            .collect
            .clear_tail(&mut self.screen);
    }

    /// Collects plain one-column bytes, leaving the right margin to direct writes when wrapping is off.
    /// Port of `screen_write_collect_add()`; callers end collection when attributes change. A wrap commits
    /// the old run before scrolling and moving the cursor; selected/insert/charset cells bypass collection.
    pub(crate) fn collect_add(&mut self, cell: &Cell) {
        let character = &cell.character;
        let screen = &*self.screen;
        let columns = screen
            .grid()
            .width();
        // Direct writes preserve repeated overwrites of the last column without wrapping.
        let at_nowrap_margin = !screen
            .mode()
            .contains(ScreenMode::WRAP)
            && screen.cursor_x()
                + self
                    .state
                    .collect
                    .pending_width()
                >= columns.saturating_sub(1);
        let collectable = character.width() == 1
            && character.len() == 1
            && character.first_byte() < 0x7f
            && !cell
                .flags
                .contains(CellFlags::TAB)
            && !cell
                .attributes
                .contains(CellAttributes::CHARSET)
            && !at_nowrap_margin
            && !screen
                .mode()
                .contains(ScreenMode::INSERT)
            && screen
                .selection()
                .is_none();
        if !collectable {
            self.collect_end();
            self.collect_flush(false, "screen_write_collect_add");
            self.write_cell(cell);
            return;
        }
        let Some(last_column) = columns.checked_sub(1) else {
            self.write_cell(cell);
            return;
        };
        if self
            .screen
            .cursor_x()
            > last_column
            || self
                .state
                .collect
                .pending_width()
                > last_column.saturating_sub(
                    self.screen
                        .cursor_x(),
                )
        {
            self.collect_end();
        }
        if self
            .screen
            .cursor_x()
            > last_column
        {
            crate::log_debug!(
                "screen_write_collect_add: wrapped at {},{}",
                self.screen
                    .cursor_x(),
                self.screen
                    .cursor_y()
            );
            self.state
                .collect
                .wrap();
            self.linefeed(true, Colour::Default);
            self.set_cursor(Some(0), None);
        }
        self.state
            .collect
            .push(&mut self.screen, cell);
    }

    fn collect_clear(&mut self, y: u32, count: u32) {
        CollectBuffer::clear(&mut self.screen, y, count);
    }
    /// Queues a clear on the current row, replacing overlapping collected runs; zero width does nothing.
    /// Port of `screen_write_collect_insert_clear()`; grid clearing must already have occurred.
    fn collect_insert_clear(&mut self, x: u32, width: u32, background: Colour) {
        self.state
            .collect
            .insert_clear(&mut self.screen, x, width, background);
    }
    /// Flushes pending scrolls before collected rows, releasing the screen at each output boundary.
    /// Port of `screen_write_collect_flush()`; redraw/drop/sync discard collection, while sync also
    /// marks dirty rows. `scroll_only` leaves row output queued; `from` identifies the caller in logs.
    fn collect_flush(&mut self, scroll_only: bool, from: &str) {
        self.state
            .flush
            .flush(
                self.borrow,
                &mut self.screen,
                &mut self
                    .state
                    .dispatch,
                scroll_only,
                from,
            );
    }

    /// Adds screen mode bits without replacing other modes or flushing output.
    /// Port of `screen_write_mode_set()`; records the change in the debug log.
    pub(crate) fn mode_set(&mut self, mode: ScreenMode) {
        self.screen
            .insert_mode(mode);
        crate::log_debug!("screen_write_mode_set: {}", mode);
    }

    /// Removes screen mode bits without replacing other modes or flushing output.
    /// Port of `screen_write_mode_clear()`; records the change in the debug log.
    pub(crate) fn mode_clear(&mut self, mode: ScreenMode) {
        self.screen
            .remove_mode(mode);
        crate::log_debug!("screen_write_mode_clear: {}", mode);
    }

    /// Moves upward by at least one row, clamped at the region top or screen top when above the region.
    /// Port of `screen_write_cursorup()`; resolves a pending-wrap column and updates the pane offset deadline.
    pub(crate) fn cursor_up(&mut self, count: u32) {
        let screen = &*self.screen;
        let Point {
            x,
            y,
        } = screen.cursor();
        let (upper, _) = screen.scroll_region();
        let room = if y < upper { y } else { y - upper };
        let count = count
            .max(1)
            .min(room);
        let column = if x
            == screen
                .grid()
                .width()
        {
            x.checked_sub(1)
        } else {
            Some(x)
        };
        self.set_cursor(column, Some(y - count));
    }

    /// Moves downward by at least one row, clamped at the region bottom or screen bottom when below it.
    /// Port of `screen_write_cursordown()`; resolves pending wrap even when no vertical room remains.
    pub(crate) fn cursor_down(&mut self, count: u32) {
        let screen = &*self.screen;
        let Point {
            x,
            y,
        } = screen.cursor();
        let (_, lower) = screen.scroll_region();
        let width = screen
            .grid()
            .width();
        let room = if y > lower {
            screen
                .grid()
                .height()
                .saturating_sub(y.saturating_add(1))
        } else {
            lower - y
        };
        let count = count
            .max(1)
            .min(room);
        if x != width && count == 0 {
            return;
        }
        let column = if x == width { x.checked_sub(1) } else { Some(x) };
        self.set_cursor(column, Some(y + count));
    }

    /// Moves right by at least one column, bounded by the last column without wrapping.
    /// Port of `screen_write_cursorright()`; nonzero movement uses normal cursor/deadline handling.
    pub(crate) fn cursor_right(&mut self, count: u32) {
        let screen = &*self.screen;
        let Point {
            x,
            y,
        } = screen.cursor();
        let room = x
            .checked_add(1)
            .and_then(|next| {
                screen
                    .grid()
                    .width()
                    .checked_sub(next)
            })
            .unwrap_or(u32::MAX);
        let count = count
            .max(1)
            .min(room);
        if count != 0 {
            self.set_cursor(Some(x + count), Some(y));
        }
    }

    /// Moves left by at least one column, clamped at zero without changing the row.
    /// Port of `screen_write_cursorleft()`; nonzero movement uses normal cursor/deadline handling.
    pub(crate) fn cursor_left(&mut self, count: u32) {
        let Point {
            x,
            y,
        } = self
            .screen
            .cursor();
        let count = count
            .max(1)
            .min(x);
        if count != 0 {
            self.set_cursor(Some(x - count), Some(y));
        }
    }

    /// Moves left, or to the preceding row's last column only when that row was wrapped.
    /// Port of `screen_write_backspace()`; the screen's top-left corner is unchanged.
    pub(crate) fn backspace(&mut self) {
        let screen = &*self.screen;
        let Point {
            mut x,
            mut y,
        } = screen.cursor();
        if x == 0 {
            if y == 0 {
                return;
            }
            let grid = screen.grid();
            if grid
                .line(grid.history_size() + y - 1)
                .flags()
                .contains(LineFlags::WRAPPED)
            {
                y -= 1;
                self.set_cursor(
                    grid.width()
                        .checked_sub(1),
                    Some(y),
                );
                return;
            }
        } else {
            x -= 1;
        }
        self.set_cursor(Some(x), Some(y));
    }

    /// Clamps requested coordinates to the screen, preserving axes supplied as `None`.
    /// Port of `screen_write_cursormove()`; `origin` applies the region offset only under origin mode.
    /// Uses normal cursor/deadline handling after logging the pre-move position.
    pub fn cursor_move(&mut self, mut x: Option<u32>, mut y: Option<u32>, origin: bool) {
        let screen = &*self.screen;
        let grid = screen.grid();
        let (columns, rows) = (grid.width(), grid.height());
        let (upper, lower) = screen.scroll_region();
        if origin
            && screen
                .mode()
                .contains(ScreenMode::ORIGIN)
            && let Some(row) = y
        {
            y = Some(if row > lower - upper { lower } else { row + upper });
        }
        if let Some(column) = x
            && columns != 0
            && column >= columns
        {
            x = Some(columns - 1);
        }
        if let Some(row) = y
            && rows != 0
            && row >= rows
        {
            y = Some(rows - 1);
        }
        crate::log_debug!(
            "screen_write_cursormove: from {},{} to {},{}",
            screen.cursor_x(),
            screen.cursor_y(),
            x.unwrap_or(u32::MAX),
            y.unwrap_or(u32::MAX)
        );
        self.set_cursor(x, y);
    }

    /// Moves to visible column zero through the writer cursor path, without changing the row.
    /// Port of `screen_write_carriagereturn()`.
    pub fn carriage_return(&mut self) {
        self.set_cursor(Some(0), None);
    }

    /// Moves up one row, scrolling the region downward only at its upper bound.
    /// Port of `screen_write_reverseindex()`; scrolling mutates the grid before flushing and emitting
    /// or redrawing the visible region with the supplied clearing background.
    pub(crate) fn reverse_index(&mut self, bg: Colour) {
        let screen = &mut *self.screen;
        let (upper, lower) = screen.scroll_region();
        if screen.cursor_y() != upper {
            let row = screen.cursor_y();
            if row > 0 {
                self.set_cursor(None, Some(row - 1));
            }
            return;
        }
        screen
            .grid_mut()
            .view_scroll_region_down(upper, lower, bg);
        self.collect_flush(false, "screen_write_reverseindex");
        let mut context = DrawingContext::default();
        self.init_tty_context(&mut context, true, true);
        context.clear_with(bg);
        if !self.should_draw_lines(
            self.screen
                .scroll_region()
                .0,
            self.screen
                .scroll_region_rows(),
        ) {
            return;
        }
        self.dispatch_or_redraw(&mut context, ScreenOutputCommand::ReverseIndex, Redraw::Pane);
    }

    /// Sets inclusive region bounds after clamping, flushing output and moving the cursor to the top-left.
    /// Port of `screen_write_scrollregion()`; empty screens and single-row/inverted regions do nothing.
    pub fn scroll_region(&mut self, upper: u32, lower: u32) {
        let Some(last_row) = self
            .screen
            .grid()
            .height()
            .checked_sub(1)
        else {
            return;
        };
        let (upper, lower) = (upper.min(last_row), lower.min(last_row));
        if upper >= lower {
            return;
        }
        self.collect_flush(false, "screen_write_scrollregion");
        self.set_cursor(Some(0), Some(0));
        self.screen
            .set_scroll_region(upper, lower);
    }

    /// Marks a wrapped source row when requested, then advances or scrolls at the region bottom.
    /// Port of `screen_write_linefeed()`; a background change flushes old scrolls first. New scrolls
    /// move both grid and collected rows, then accumulate for later emission without changing the column.
    pub fn linefeed(&mut self, wrapped: bool, bg: Colour) {
        let screen = &mut *self.screen;
        let cursor_y = screen.cursor_y();
        let grid = screen.grid();
        let (line_index, rows) = (grid.history_size() + cursor_y, grid.height());
        if wrapped {
            screen
                .grid_mut()
                .line_mut(line_index)
                .insert_flags(LineFlags::WRAPPED);
        }
        let (upper, lower) = screen.scroll_region();
        crate::log_debug!(
            "screen_write_linefeed: at {},{} (region {}-{})",
            screen.cursor_x(),
            cursor_y,
            upper,
            lower
        );
        if bg
            != self
                .state
                .flush
                .scroll()
                .background()
        {
            self.collect_flush(true, "screen_write_linefeed");
            self.state
                .flush
                .scroll()
                .set_background(bg);
        }
        if cursor_y
            != self
                .screen
                .scroll_region()
                .1
        {
            if cursor_y < rows.saturating_sub(1) {
                self.set_cursor(None, Some(cursor_y + 1));
            }
            return;
        }
        let (upper, lower) = self
            .screen
            .scroll_region();
        self.screen
            .grid_mut()
            .view_scroll_region_up(
                self.borrow
                    .history(),
                upper,
                lower,
                bg,
            );
        CollectBuffer::scroll(&mut self.screen, bg);
        self.state
            .flush
            .scroll()
            .add(1);
    }

    /// Scrolls the region upward and collects its row movement for later emission.
    /// Port of `screen_write_scrollup()`; zero means one row, nonzero counts are capped at region height,
    /// and a background change flushes prior scrolls before mutating grid and collection.
    pub(crate) fn scroll_up(&mut self, count: u32, bg: Colour) {
        let count = ScrollRegion::read(&self.screen).count(count);
        if bg
            != self
                .state
                .flush
                .scroll()
                .background()
        {
            self.collect_flush(true, "screen_write_scrollup");
            self.state
                .flush
                .scroll()
                .set_background(bg);
        }
        for _ in 0..count {
            let (upper, lower) = self
                .screen
                .scroll_region();
            self.screen
                .grid_mut()
                .view_scroll_region_up(
                    self.borrow
                        .history(),
                    upper,
                    lower,
                    bg,
                );
            CollectBuffer::scroll(&mut self.screen, bg);
        }
        self.state
            .flush
            .scroll()
            .add(count);
    }

    /// Scrolls the region downward, flushes collection, then emits or redraws visible rows.
    /// Port of `screen_write_scrolldown()`; captures the old drawing context before grid mutation.
    /// Zero means one row and nonzero counts are capped at the region height.
    pub(crate) fn scroll_down(&mut self, count: u32, bg: Colour) {
        let mut context = DrawingContext::default();
        self.init_tty_context(&mut context, true, true);
        context.clear_with(bg);
        let count = ScrollRegion::read(&self.screen).count(count);
        for _ in 0..count {
            let (upper, lower) = self
                .screen
                .scroll_region();
            self.screen
                .grid_mut()
                .view_scroll_region_down(upper, lower, bg);
        }
        self.collect_flush(false, "screen_write_scrolldown");
        if !self.should_draw_lines(
            self.screen
                .scroll_region()
                .0,
            self.screen
                .scroll_region_rows(),
        ) {
            return;
        }
        self.dispatch_or_redraw(&mut context, ScreenOutputCommand::ScrollDown(count), Redraw::Pane);
    }

    /// Fills the visible grid with default-styled `E`, resets cursor/region, then emits or redraws it.
    /// Port of `screen_write_alignmenttest()`; clears collected rows before output and respects sync/redraw suppression.
    pub(crate) fn alignment_test(&mut self) {
        let screen = &mut *self.screen;
        let grid = screen.grid();
        let (columns, rows) = (grid.width(), grid.height());
        let mut cell = GRID_DEFAULT_CELL;
        cell.character = Utf8Char::from_byte(b'E');
        for y in 0..rows {
            for x in 0..columns {
                screen
                    .grid_mut()
                    .view_set_cell(x, y, &cell);
            }
        }
        self.set_cursor(Some(0), Some(0));
        self.screen
            .set_scroll_region(
                0,
                rows.checked_sub(1)
                    .unwrap_or(u32::MAX),
            );
        self.collect_clear(
            0,
            rows.checked_sub(1)
                .unwrap_or(u32::MAX),
        );
        let mut context = DrawingContext::default();
        self.init_tty_context(&mut context, true, true);
        if !self.should_draw_lines(0, rows) {
            return;
        }
        self.dispatch_or_redraw(&mut context, ScreenOutputCommand::AlignmentTest, Redraw::Pane);
    }

    /// Clears the cursor row while retaining OSC 133 shell marks, then replaces its collection with a clear.
    /// Port of `screen_write_clearline()`; an unstored row with a default background needs no change.
    pub(crate) fn clear_line(&mut self, bg: Colour) {
        let screen = &mut *self.screen;
        let cursor_y = screen.cursor_y();
        let grid = screen.grid();
        let (columns, line_index) = (grid.width(), grid.history_size() + cursor_y);
        let line = grid.line(line_index);
        if line.stored_cell_count() == 0 && bg.is_default_or_terminal() {
            return;
        }
        let marks = line
            .flags()
            .intersection(LineFlags::OSC133);
        let osc133 = line.marks();
        screen
            .grid_mut()
            .view_clear(0, cursor_y, columns, 1, bg);
        let line = screen
            .grid_mut()
            .line_mut(line_index);
        line.restore_shell_marks(marks, osc133);
        self.state
            .collect
            .clear_line(screen, columns, bg);
    }

    /// Clears from the cursor through the last column and queues that span for emission.
    /// Port of `screen_write_clearendofline()`; delegates a whole row at column zero and ignores a cursor
    /// beyond the screen or beyond stored cells when clearing with a default background.
    pub fn clear_end_of_line(&mut self, bg: Colour) {
        let screen = &mut *self.screen;
        let grid = screen.grid();
        let (columns, history_size) = (grid.width(), grid.history_size());
        let cursor_x = screen.cursor_x();
        if cursor_x == 0 {
            self.clear_line(bg);
            return;
        }
        let stored = screen
            .grid()
            .line(history_size + screen.cursor_y())
            .stored_cell_count();
        if cursor_x >= columns || cursor_x >= stored && bg.is_default_or_terminal() {
            return;
        }
        let width = columns - cursor_x;
        let cursor_y = screen.cursor_y();
        screen
            .grid_mut()
            .view_clear(cursor_x, cursor_y, width, 1, bg);
        self.collect_insert_clear(cursor_x, width, bg);
    }

    /// Clears from column zero through the cursor and queues that span, without moving the cursor.
    /// Port of `screen_write_clearstartofline()`; at or beyond the last column it clears the whole row.
    pub(crate) fn clear_start_of_line(&mut self, bg: Colour) {
        let screen = &mut *self.screen;
        let columns = screen
            .grid()
            .width();
        let cursor_x = screen.cursor_x();
        if columns == 0 || cursor_x >= columns - 1 {
            self.clear_line(bg);
            return;
        }
        let width = cursor_x + 1;
        let cursor_y = screen.cursor_y();
        screen
            .grid_mut()
            .view_clear(0, cursor_y, width, 1, bg);
        self.collect_insert_clear(0, width, bg);
    }

    /// Reads the maintained clear policy only for a pane whose grid has history enabled.
    /// Returns false for non-pane targets or disabled history without borrowing the screen store.
    fn scrolls_on_clear(&mut self) -> bool {
        let Some(pane) = self.pane_key() else { return false };
        if !self
            .screen
            .grid()
            .grid_flags()
            .contains(GridFlags::HISTORY)
        {
            return false;
        }
        self.borrow
            .screens()
            .with_pane(pane, |screens| {
                screens
                    .settings()
                    .scroll_on_clear
            })
            .expect("writer pane screens are registered")
    }

    /// Queues screen-relative clears only for uncovered parts of an already cleared grid span.
    /// Pane-origin and visibility queries release the screen; spans before its origin are not queued.
    fn collect_visible_clears(&mut self, x: u32, y: u32, width: u32, bg: Colour) {
        let Point {
            x: pane_x,
            y: pane_y,
        } = self.pane_offset();
        let ranges = self.uncovered_ranges(
            (i64::from(pane_x) + i64::from(x)) as i32,
            (i64::from(pane_y) + i64::from(y)) as i32,
            width,
        );
        for range in ranges
            .iter()
            .filter(|range| !range.is_empty())
        {
            let Ok(relative_x) = u32::try_from(i64::from(range.start) - i64::from(pane_x)) else {
                continue;
            };
            self.collect_insert_clear(relative_x, range.end - range.start, bg);
        }
    }

    /// Queues uncovered clears for each row, moving the cursor to column zero as it walks.
    /// The caller restores its cursor afterward; each visibility query may re-enter the released screen.
    fn collect_visible_line_clears(&mut self, rows: Range<u32>, bg: Colour) {
        let columns = self
            .screen
            .grid()
            .width();
        for y in rows {
            self.set_cursor(Some(0), Some(y));
            self.collect_visible_clears(0, y, columns, bg);
        }
    }

    /// Clears from the cursor to the screen end, optionally moving a whole-screen clear into history.
    /// Port of `screen_write_clearendofscreen()`; an empty screen does nothing. After grid mutation and
    /// collection flush, obscured output queues only uncovered clears and restores the cursor.
    pub(crate) fn clear_end_of_screen(&mut self, bg: Colour) {
        let grid = self
            .screen
            .grid();
        let (columns, rows) = (grid.width(), grid.height());
        if rows == 0 {
            return;
        }
        let Point {
            x: cursor_x,
            y: cursor_y,
        } = self
            .screen
            .cursor();
        let mut context = DrawingContext::default();
        self.init_tty_context(&mut context, true, true);
        context.clear_with(bg);
        let below = cursor_y + 1;
        let remaining = rows.saturating_sub(below);
        if cursor_x == 0 && cursor_y == 0 && self.scrolls_on_clear() {
            self.screen
                .grid_mut()
                .view_clear_history(
                    self.borrow
                        .history(),
                    bg,
                );
        } else {
            if cursor_x < columns {
                self.screen
                    .grid_mut()
                    .view_clear(cursor_x, cursor_y, columns - cursor_x, 1, bg);
            }
            self.screen
                .grid_mut()
                .view_clear(0, below, columns, remaining, bg);
        }
        self.collect_clear(below, remaining);
        self.collect_flush(false, "screen_write_clearendofscreen");
        if !self.should_draw_lines(cursor_y, rows - cursor_y) {
            return;
        }
        if !context
            .flags()
            .contains(DrawingFlags::PANE_OBSCURED)
        {
            self.dispatch(ScreenOutputCommand::ClearEndOfScreen, &mut context);
            return;
        }
        if cursor_x < columns {
            self.collect_visible_clears(cursor_x, cursor_y, columns - cursor_x, bg);
        }
        self.collect_visible_line_clears(below..rows, bg);
        self.set_cursor(Some(cursor_x), Some(cursor_y));
    }

    /// Clears through the cursor from the screen start, then flushes earlier collected rows.
    /// Port of `screen_write_clearstartofscreen()`; an empty screen does nothing. Obscured output retains
    /// the upstream live-cursor walk, queues uncovered spans and restores the original cursor.
    pub(crate) fn clear_start_of_screen(&mut self, bg: Colour) {
        let grid = self
            .screen
            .grid();
        let (columns, rows) = (grid.width(), grid.height());
        if rows == 0 {
            return;
        }
        let Point {
            x: cursor_x,
            y: cursor_y,
        } = self
            .screen
            .cursor();
        let mut context = DrawingContext::default();
        self.init_tty_context(&mut context, true, true);
        context.clear_with(bg);
        if cursor_y > 0 {
            self.screen
                .grid_mut()
                .view_clear(0, 0, columns, cursor_y, bg);
        }
        let cursor_width = if cursor_x >= columns { columns } else { cursor_x + 1 };
        self.screen
            .grid_mut()
            .view_clear(0, cursor_y, cursor_width, 1, bg);
        self.collect_clear(0, cursor_y);
        self.collect_flush(false, "screen_write_clearstartofscreen");
        if !self.should_draw_lines(0, cursor_y + 1) {
            return;
        }
        if !context
            .flags()
            .contains(DrawingFlags::PANE_OBSCURED)
        {
            self.dispatch(ScreenOutputCommand::ClearStartOfScreen, &mut context);
            return;
        }
        // The C walk is bounded by the live cursor, which each iteration moves.
        let mut y = 0;
        while y < self
            .screen
            .cursor_y()
        {
            self.set_cursor(Some(0), Some(y));
            self.collect_visible_clears(0, y, columns, bg);
            y += 1;
        }
        self.set_cursor(
            Some(0),
            Some(
                self.screen
                    .cursor_y(),
            ),
        );
        self.collect_visible_clears(
            0,
            cursor_y,
            self.screen
                .cursor_x()
                + 1,
            bg,
        );
        self.set_cursor(Some(cursor_x), Some(cursor_y));
    }

    /// Clears the visible grid, using history when enabled by the pane's `scroll-on-clear` option.
    /// Port of `screen_write_clearscreen()`; clears collected rows before output. Obscured panes queue
    /// uncovered clears and restore the cursor; redraw/drop/sync suppress terminal output.
    pub fn clear_screen(&mut self, bg: Colour) {
        let grid = self
            .screen
            .grid();
        let (columns, rows) = (grid.width(), grid.height());
        let mut context = DrawingContext::default();
        self.init_tty_context(&mut context, true, true);
        context.clear_with(bg);
        if self.scrolls_on_clear() {
            self.screen
                .grid_mut()
                .view_clear_history(
                    self.borrow
                        .history(),
                    bg,
                );
        } else {
            self.screen
                .grid_mut()
                .view_clear(0, 0, columns, rows, bg);
        }
        self.collect_clear(0, rows);
        if !self.should_draw_lines(0, rows) {
            return;
        }
        if !context
            .flags()
            .contains(DrawingFlags::PANE_OBSCURED)
        {
            self.dispatch(ScreenOutputCommand::ClearScreen, &mut context);
            return;
        }
        let Point {
            x: cursor_x,
            y: cursor_y,
        } = self
            .screen
            .cursor();
        self.collect_visible_line_clears(0..rows, bg);
        self.set_cursor(Some(cursor_x), Some(cursor_y));
    }

    /// Clears retained grid history without erasing visible rows or emitting terminal bytes.
    /// Port of `screen_write_clearhistory()`; the target screen must be initialized.
    pub(crate) fn clear_history(&mut self) {
        self.screen
            .grid_mut()
            .clear_history();
    }
    /// Flushes collected output before asking the target to perform a full redraw.
    /// Port of `screen_write_fullredraw()`; initialization and redraw callbacks may re-enter the screen.
    pub(crate) fn full_redraw(&mut self) {
        self.collect_flush(false, "screen_write_fullredraw");
        self.request_redraw();
    }

    /// Applies a cursor-row grid edit bounded to remaining columns, interpreting zero as one column.
    /// Captures the old context before editing, then flushes and emits or redraws the row. A wrap-pending
    /// cursor is ignored; supplied closures select the matching grid operation and terminal command.
    fn edit_characters(
        &mut self,
        count: u32,
        background: Colour,
        edit_grid: impl FnOnce(&mut Grid, u32, u32, u32),
        command: impl FnOnce(u32) -> ScreenOutputCommand<'static>,
        from: &str,
    ) {
        let columns = self
            .screen
            .grid()
            .width();
        if self
            .screen
            .cursor_x()
            >= columns
        {
            return;
        }
        let count = count
            .max(1)
            .min(
                columns
                    - self
                        .screen
                        .cursor_x(),
            );
        let mut context = DrawingContext::default();
        self.init_tty_context(&mut context, false, true);
        context.clear_with(background);
        let Point {
            x: cursor_x,
            y: cursor_y,
        } = self
            .screen
            .cursor();
        edit_grid(
            self.screen
                .grid_mut(),
            cursor_x,
            cursor_y,
            count,
        );
        self.collect_flush(false, from);
        if !self.should_draw_line(
            self.screen
                .cursor_y(),
        ) {
            return;
        }
        self.dispatch_or_redraw(
            &mut context,
            command(count),
            Redraw::Line(
                self.screen
                    .cursor_y(),
            ),
        );
    }

    /// Inserts blank columns at the cursor, shifting cells right and discarding overflow.
    /// Port of `screen_write_insertcharacter()`; uses bounded character editing and visible output/redraw.
    pub(crate) fn insert_character(&mut self, count: u32, bg: Colour) {
        self.edit_characters(
            count,
            bg,
            |grid, x, y, count| grid.view_insert_cells(x, y, count, bg),
            ScreenOutputCommand::InsertCharacters,
            "screen_write_insertcharacter",
        );
    }
    /// Deletes columns at the cursor, shifting cells left and filling the vacated tail with `bg`.
    /// Port of `screen_write_deletecharacter()`; uses bounded character editing and visible output/redraw.
    pub(crate) fn delete_character(&mut self, count: u32, bg: Colour) {
        self.edit_characters(
            count,
            bg,
            |grid, x, y, count| grid.view_delete_cells(x, y, count, bg),
            ScreenOutputCommand::DeleteCharacters,
            "screen_write_deletecharacter",
        );
    }
    /// Clears columns at the cursor without shifting the remaining row.
    /// Port of `screen_write_clearcharacter()`; uses bounded character editing and visible output/redraw.
    pub fn clear_character(&mut self, count: u32, bg: Colour) {
        self.edit_characters(
            count,
            bg,
            |grid, x, y, count| grid.view_clear(x, y, count, 1, bg),
            ScreenOutputCommand::ClearCharacters,
            "screen_write_clearcharacter",
        );
    }

    /// Inserts blank rows at the cursor through the region bottom, or screen bottom outside the region.
    /// Port of `screen_write_insertline()`; zero means one row, no room is a no-op. Grid mutation precedes
    /// the collection flush and direct command or obscured-pane redraw.
    pub fn insert_line(&mut self, count: u32, bg: Colour) {
        let screen = &*self.screen;
        let cursor_y = screen.cursor_y();
        let (_, lower) = screen.scroll_region();
        let outside = ScrollRegion::read(screen).cursor_outside(cursor_y);
        let bottom = if outside {
            screen
                .grid()
                .height()
        } else {
            lower
                .checked_add(1)
                .unwrap_or(0)
        };
        let room = bottom.saturating_sub(cursor_y);
        let count = count
            .max(1)
            .min(room);
        if count == 0 {
            return;
        }
        let mut context = DrawingContext::default();
        self.init_tty_context(&mut context, true, true);
        context.clear_with(bg);
        if outside {
            self.screen
                .grid_mut()
                .view_insert_lines(cursor_y, count, bg);
        } else {
            let (_, lower) = self
                .screen
                .scroll_region();
            self.screen
                .grid_mut()
                .view_insert_lines_region(lower, cursor_y, count, bg);
        }
        self.collect_flush(false, "screen_write_insertline");
        if !self.should_draw_lines(cursor_y, room) {
            return;
        }
        self.dispatch_or_redraw(&mut context, ScreenOutputCommand::InsertLines(count), Redraw::Pane);
    }

    /// Deletes cursor rows through the region bottom, or screen bottom outside the region, filling with `bg`.
    /// Port of `screen_write_deleteline()`; zero means one row, no room is a no-op. Grid mutation precedes
    /// the collection flush and direct command or obscured-pane redraw.
    pub fn delete_line(&mut self, count: u32, bg: Colour) {
        let screen = &*self.screen;
        let cursor_y = screen.cursor_y();
        let (upper, lower) = screen.scroll_region();
        let outside = ScrollRegion::read(screen).cursor_outside(cursor_y);
        let (room, draw_from, draw_rows) = if outside {
            (
                screen
                    .grid()
                    .height()
                    .saturating_sub(cursor_y),
                upper,
                screen.scroll_region_rows(),
            )
        } else {
            let below = lower - cursor_y + 1;
            (below, cursor_y, below)
        };
        let count = count
            .max(1)
            .min(room);
        if count == 0 {
            return;
        }
        let mut context = DrawingContext::default();
        self.init_tty_context(&mut context, true, true);
        context.clear_with(bg);
        if outside {
            self.screen
                .grid_mut()
                .view_delete_lines(cursor_y, count, bg);
        } else {
            let (_, lower) = self
                .screen
                .scroll_region();
            self.screen
                .grid_mut()
                .view_delete_lines_region(lower, cursor_y, count, bg);
        }
        self.collect_flush(false, "screen_write_deleteline");
        if !self.should_draw_lines(draw_from, draw_rows) {
            return;
        }
        self.dispatch_or_redraw(&mut context, ScreenOutputCommand::DeleteLines(count), Redraw::Pane);
    }

    /// Resets tabs/region and replaces modes with cursor/wrap plus explicitly requested extended keys.
    /// Port of `screen_write_reset()`; clears the screen before returning the cursor to the top-left.
    pub(crate) fn reset(&mut self, extended_keys: bool) {
        let rows = self
            .screen
            .grid()
            .height();
        self.screen
            .reset_tabs();
        self.scroll_region(
            0,
            rows.checked_sub(1)
                .unwrap_or(u32::MAX),
        );
        self.screen
            .set_mode(ScreenMode::CURSOR | ScreenMode::WRAP);
        if extended_keys {
            let mode = self
                .screen
                .mode()
                .difference(ScreenMode::EXTENDED_KEY_MODES)
                | ScreenMode::EXTENDED_KEYS;
            self.screen
                .set_mode(mode);
        }
        self.clear_screen(Colour::Default);
        self.set_cursor(Some(0), Some(0));
    }

    /// Reads the maintained alternate-screen policy without releasing the base; non-pane writers allow it.
    fn alternate_screen_allowed(&mut self) -> bool {
        let Some(pane) = self.pane_key() else { return true };
        self.borrow
            .screens()
            .with_pane(pane, |screens| {
                screens
                    .settings()
                    .alternate_screen
            })
            .expect("writer pane screens are registered")
    }

    /// Flushes collection before entering an allowed alternate screen, optionally saving cursor/style.
    /// Port of `screen_write_alternateon()`; an already active alternate screen needs no redraw. Pane
    /// layout repair is performed by the pane-input caller before it resumes the parser and target redraw.
    /// Returns whether the pane-input caller must repair layout; non-pane targets redraw here instead.
    pub(crate) fn alternate_on(&mut self, cell: &Cell, cursor: bool) -> bool {
        if !self.alternate_screen_allowed() {
            return false;
        }
        self.collect_flush(false, "screen_write_alternateon");
        if !self
            .screen
            .alternate_on(cell, cursor)
        {
            return false;
        }
        if self
            .pane_key()
            .is_none()
        {
            self.request_redraw();
            return false;
        }
        true
    }

    /// Flushes collection before leaving an allowed alternate screen, optionally restoring cursor/style.
    /// Port of `screen_write_alternateoff()`; an inactive alternate screen needs no redraw. Pane layout
    /// repair is performed by the pane-input caller before it resumes the parser and target redraw.
    /// Returns whether the pane-input caller must repair layout; non-pane targets redraw here instead.
    pub(crate) fn alternate_off(&mut self, cell: Option<&mut Cell>, cursor: bool) -> bool {
        if !self.alternate_screen_allowed() {
            return false;
        }
        self.collect_flush(false, "screen_write_alternateoff");
        if !self
            .screen
            .alternate_off(cell, cursor)
        {
            return false;
        }
        if self
            .pane_key()
            .is_none()
        {
            self.request_redraw();
            return false;
        }
        true
    }

    /// Places a cell in the grid, advances the cursor, then emits only the visible change.
    /// Port of `screen_write_cell()`; ignores padding and consumes combining input first. Scroll flush,
    /// insertion and wrap precede old-cursor capture; overwrite/padding/selection precede output.
    /// Terminal callbacks run without grid borrows, and drawing eligibility is rechecked after them.
    pub fn write_cell(&mut self, cell: &Cell) {
        // Step 1: consume padding/combining input before flushing scrolls or changing cursor placement.
        let grid = self
            .screen
            .grid();
        let (columns, rows) = (grid.width(), grid.height());
        let character = &cell.character;
        let flags = &cell.flags;
        let width = u32::from(character.width());
        if flags.contains(CellFlags::PADDING) || self.combine(cell) {
            return;
        }

        // Step 2: flush scrolls, make insert space and wrap before capturing the command's old cursor.
        self.collect_flush(true, "screen_write_cell");
        if columns == 0 || rows == 0 {
            return;
        }
        let screen = &*self.screen;
        if !screen
            .mode()
            .contains(ScreenMode::WRAP)
            && width > 1
            && (width > columns || screen.cursor_x() != columns && screen.cursor_x() > columns - width)
        {
            return;
        }
        let skip = self.insert_and_wrap_cell(width, columns);
        let Point {
            x,
            y,
        } = self
            .screen
            .cursor();
        if width <= columns && x > columns - width || y >= rows {
            return;
        }

        // Step 3: capture the old cursor before repairing and storing the selected grid cell.
        let mut context = DrawingContext::default();
        self.init_tty_context(&mut context, false, false);
        let change = self.store_cell(
            cell,
            width,
            Point {
                x,
                y,
            },
            skip,
        );

        // Step 4: resolve visible spans before advancing the cursor, without retaining a grid borrow.
        let Point {
            x: pane_x,
            y: pane_y,
        } = self.pane_offset();
        let ranges = self.uncovered_ranges(
            (i64::from(pane_x) + i64::from(x)) as i32,
            (i64::from(pane_y) + i64::from(y)) as i32,
            width,
        );
        let screen = &*self.screen;
        let not_wrap = u32::from(
            !screen
                .mode()
                .contains(ScreenMode::WRAP),
        );
        let next_x = if width > columns - not_wrap || x + width <= columns - not_wrap {
            x + width
        } else {
            columns - not_wrap
        };
        self.set_cursor(Some(next_x), None);

        // Step 5: emit only after grid borrows end, rechecking eligibility at the original callback boundaries.
        self.emit_cell(cell, change, &ranges, pane_x, y, &mut context);
    }

    /// Makes insert-mode space, then wraps and flushes before the cell command captures its old cursor.
    /// Part of `screen_write_cell()`; returns whether an unchanged cell may still skip terminal output.
    #[inline]
    fn insert_and_wrap_cell(&mut self, width: u32, columns: u32) -> bool {
        // Step 1: insert before wrapping, preserving which row receives the inserted space.
        let mut skip = true;
        let screen = &*self.screen;
        if screen
            .mode()
            .contains(ScreenMode::INSERT)
        {
            let Point {
                x,
                y,
            } = screen.cursor();
            self.screen
                .grid_mut()
                .view_insert_cells(x, y, width, Colour::Default);
            skip = false;
        }
        // Step 2: wrap and flush before the caller captures the cell's old cursor.
        let screen = &*self.screen;
        if screen
            .mode()
            .contains(ScreenMode::WRAP)
            && width <= columns
            && screen.cursor_x() > columns - width
        {
            crate::log_debug!("screen_write_cell: wrapped at {},{}", screen.cursor_x(), screen.cursor_y());
            self.linefeed(true, Colour::Default);
            self.set_cursor(Some(0), None);
            self.collect_flush(false, "screen_write_cell");
        }
        skip
    }

    /// Repairs overwritten wide cells and stores the cell with the live selection flag before visibility queries.
    /// Part of `screen_write_cell()`; the cursor and in-bounds target have already been resolved.
    #[inline]
    fn store_cell(&mut self, cell: &Cell, width: u32, position: Point<u32>, mut skip: bool) -> CellWrite {
        let Point {
            x,
            y,
        } = position;
        // Step 1: repair old wide-cell fragments before installing the new cell's padding.
        let grid = self
            .screen
            .grid();
        let line_index = grid.history_size() + y;
        let line = grid.line(line_index);
        let mut redraw = false;
        if line
            .flags()
            .contains(LineFlags::EXTENDED)
        {
            let current = grid.view_cell(x, y);
            if self.overwrite(&current, width) {
                redraw = true;
                skip = false;
            }
        }

        let screen = &mut *self.screen;
        for padding_x in x + 1..x + width {
            crate::log_debug!("screen_write_cell: new padding at {},{}", padding_x, y);
            let grid = screen.grid_mut();
            grid.view_set_padding(padding_x, y, cell.background);
            skip = false;
        }
        // Step 2: test unchanged storage only after all padding repairs have ruled out skipping.
        if skip {
            let grid = screen.grid();
            let line = grid.line(line_index);
            skip = line.holds_cell(x, cell);
        }

        // Step 3: keep selection on the stored cell, even if its unselected contents were unchanged.
        let selected = screen.check_selection(x, y);
        let mut drawn = Cell::default();
        if selected
            != cell
                .flags
                .contains(CellFlags::SELECTED)
        {
            drawn = *cell;
            drawn
                .flags
                .set(CellFlags::SELECTED, selected);
            screen
                .grid_mut()
                .view_set_cell(x, y, &drawn);
        } else if !skip {
            screen
                .grid_mut()
                .view_set_cell(x, y, cell);
        }
        if selected {
            skip = false;
        }
        CellWrite {
            skip,
            redraw,
            selected,
            drawn,
        }
    }

    /// Emits insertion before the new cell, or redraws an obscured inserted row and stops incremental output.
    /// Part of `screen_write_cell()`; the screen cursor has advanced, but context retains the old cursor.
    #[inline]
    fn emit_cell_insertion(&mut self, width: u32, y: u32, context: &mut DrawingContext) -> bool {
        if !self
            .screen
            .mode()
            .contains(ScreenMode::INSERT)
        {
            return true;
        }
        self.collect_flush(false, "screen_write_cell");
        let obscured = self
            .screen
            .released(|| {
                self.state
                    .dispatch
                    .pane_is_obscured(
                        self.borrow
                            .output(),
                    )
            });
        if obscured {
            if self.should_draw_line(y) {
                self.redraw_line(context, y);
            }
            return false;
        }
        if self.should_draw_line(y) {
            self.dispatch(ScreenOutputCommand::InsertCharacters(width), context);
        }
        true
    }

    /// Emits a stored cell or its redraw fallback; partially obscured wide cells become visible spaces.
    /// Part of `screen_write_cell()`; retains the original eligibility rechecks after output callbacks.
    ///
    /// # Panics
    /// Panics if a visible span does not map to a nonnegative pane column.
    #[inline]
    fn emit_cell(
        &mut self,
        cell: &Cell,
        change: CellWrite,
        ranges: &DrawingRanges,
        pane_x: i32,
        y: u32,
        context: &mut DrawingContext,
    ) {
        let width = u32::from(
            cell.character
                .width(),
        );
        if !self.emit_cell_insertion(width, y, context) {
            return;
        }
        if change.skip || !self.should_draw_line(y) {
            return;
        }
        if change.redraw
            && self
                .pane_key()
                .is_some()
        {
            self.redraw_line(context, y);
            return;
        }
        let mut drawn = change.drawn;
        if change.selected {
            self.screen
                .select_cell(&mut drawn, cell);
        } else {
            drawn = *cell;
        }
        if visible_width(ranges) >= width {
            if self.should_draw_line(y) {
                self.dispatch(ScreenOutputCommand::Cell(&drawn), context);
            }
            return;
        }
        drawn.character = Utf8Char::from_byte(b' ');
        if !self.should_draw_line(y) {
            return;
        }
        for range in ranges
            .iter()
            .filter(|range| !range.is_empty())
        {
            for offset in 0..range.end - range.start {
                let column = u32::try_from(i64::from(range.start) - i64::from(pane_x) + i64::from(offset))
                    .expect("visible pane column");
                let row = context
                    .cursor()
                    .y;
                context.move_cursor(Point {
                    x: column,
                    y: row,
                });
                self.dispatch(ScreenOutputCommand::Cell(&drawn), context);
            }
        }
    }

    /// Consumes combining/filler input or appends it to the preceding complete cell when eligible.
    /// Port of `screen_write_combine()`; true means consumed, including unusable zero-width input.
    /// Flushes before mutation, preserves padding on widening, and emits only fully visible combinations.
    /// Width changes invalidate the TTY cursor cache; hidden combinations do not move the screen cursor.
    fn combine(&mut self, cell: &Cell) -> bool {
        // Step 1: classify filler/zero-width input before reading the preceding complete cell.
        let character = &cell.character;
        let Point {
            x,
            y,
        } = self
            .screen
            .cursor();
        if character.is_hangul_filler() {
            return true;
        }
        let variation_selector = character.is_emoji_variation_selector();
        let emulator = self
            .borrow
            .emulator();
        let mut force_wide = variation_selector
            && emulator
                .settings()
                .variation_selector_always_wide;
        let zero_width = character.is_zwj() || variation_selector || character.width() == 0;
        if character.len() < 2 || x == 0 {
            return zero_width;
        }
        crate::log_debug!(
            "screen_write_combine: character {} at {},{} (width {})",
            LogBytes::new(character.as_bytes()),
            x,
            y,
            character.width()
        );
        // Step 2: validate the previous cell and composition rule before flushing pending output.
        let grid = self
            .screen
            .grid();
        let mut last_width = 1;
        let mut last = grid.view_cell(x - last_width, y);
        if x != 1
            && last
                .flags
                .contains(CellFlags::PADDING)
        {
            last_width = 2;
            last = grid.view_cell(x - last_width, y);
        }
        let last_character = &last.character;
        if last_width != u32::from(last_character.width())
            || last
                .flags
                .contains(CellFlags::PADDING)
        {
            return zero_width;
        }
        if !zero_width {
            match hanguljamo_check_state(last_character, character) {
                HangulJamoState::HANGULJAMO_STATE_NOT_COMPOSABLE => return true,
                HangulJamoState::HANGULJAMO_STATE_CHOSEONG => return false,
                HangulJamoState::HANGULJAMO_STATE_NOT_HANGULJAMO => {
                    if should_combine(last_character, character) || should_combine(character, last_character) {
                        force_wide = true;
                    } else if !last_character.ends_with_zwj() {
                        return false;
                    }
                }
                _ => {}
            }
        }
        if last_character.len() + character.len() > Utf8Char::CAPACITY {
            return zero_width;
        }

        // Step 3: flush, append and redraw only after the complete composition has been accepted.
        self.write_combined_cell(
            character,
            last,
            last_width,
            force_wide,
            Point {
                x,
                y,
            },
        );
        true
    }

    /// Commits an accepted combination before visibility checks, widening its padding when necessary.
    /// Part of `screen_write_combine()`; the preceding cell and byte capacity have already been checked.
    /// Fully visible output restores the possibly widened cursor; hidden combinations leave it untouched.
    #[inline]
    fn write_combined_cell(
        &mut self,
        character: &Utf8Char,
        mut last: Cell,
        mut last_width: u32,
        force_wide: bool,
        cursor: Point<u32>,
    ) {
        let Point {
            mut x,
            y,
        } = cursor;
        // Step 1: flush before updating the copied cell; widening also installs its new padding.
        self.collect_flush(false, "screen_write_combine");
        let last_character = &mut last.character;
        crate::log_debug!(
            "screen_write_combine: {} -> {} at {},{} (offset {}, width {})",
            LogBytes::new(character.as_bytes()),
            LogBytes::new(last_character.as_bytes()),
            x - last_width,
            y,
            last_width,
            last_character.width()
        );
        last_character.push_bytes(character.as_bytes());
        let widened = force_wide && last_character.width() == 1;
        if widened {
            last_character.set_width(2);
            last_width = 2;
            x += 1;
        }
        let start = x - last_width;
        let screen = &mut *self.screen;
        screen
            .grid_mut()
            .view_set_cell(start, y, &last);
        if widened {
            screen
                .grid_mut()
                .view_set_padding(x - 1, y, last.background);
        }

        // Step 2: resolve visibility with the screen released before moving the cursor for output.
        let Point {
            x: pane_x,
            y: pane_y,
        } = self.pane_offset();
        let ranges = self.uncovered_ranges(
            (i64::from(pane_x) + i64::from(start)) as i32,
            (i64::from(pane_y) + i64::from(y)) as i32,
            last_width,
        );
        if visible_width(&ranges) < last_width {
            return;
        }
        // Step 3: invalidate the cached TTY cursor on widening, emit, then restore the screen cursor.
        self.set_cursor(Some(start), Some(y));
        let mut context = DrawingContext::default();
        self.init_tty_context(&mut context, false, false);
        if widened {
            context
                .flags_mut()
                .insert(DrawingFlags::CELL_INVALIDATE);
        }
        if self.should_draw_line(y) {
            self.dispatch(ScreenOutputCommand::Cell(&last), &mut context);
        }
        self.set_cursor(Some(x), Some(y));
    }

    /// Blanks fragments of wide characters touched by a write at the live cursor, retaining their backgrounds.
    /// Port of `screen_write_overwrite()`; returns true when extra cells were cleared and need line redraw.
    fn overwrite(&mut self, current: &Cell, width: u32) -> bool {
        let screen = &mut *self.screen;
        let Point {
            x: cursor_x,
            y,
        } = screen.cursor();
        let grid = screen.grid_mut();
        let mut blanked = false;
        if current
            .flags
            .contains(CellFlags::PADDING)
        {
            let mut x = cursor_x;
            while x > 0 {
                let cell = grid.view_cell(x, y);
                if !cell
                    .flags
                    .contains(CellFlags::PADDING)
                {
                    break;
                }
                crate::log_debug!("screen_write_overwrite: padding at {},{}", x, y);
                grid.clear_cell_keeping_background(x, y);
                x -= 1;
            }
            crate::log_debug!("screen_write_overwrite: character at {},{}", x, y);
            grid.clear_cell_keeping_background(x, y);
            blanked = true;
        }
        if width != 1
            || current
                .character
                .width()
                != 1
            || current
                .flags
                .contains(CellFlags::PADDING)
        {
            let mut x = cursor_x + width;
            while x < grid.width() {
                let cell = grid.view_cell(x, y);
                if !cell
                    .flags
                    .contains(CellFlags::PADDING)
                {
                    break;
                }
                crate::log_debug!("screen_write_overwrite: overwrite at {},{}", x, y);
                grid.clear_cell_keeping_background(x, y);
                blanked = true;
                x += 1;
            }
        }
        blanked
    }

    /// Draws a horizontal line `width` long, joining vertical borders at either end.
    /// Port of `screen_write_hline()`; restores the cursor after cell output. `width` must be nonzero.
    pub fn hline(&mut self, width: u32, left: bool, right: bool, lines: BoxLines, template: Option<&Cell>) {
        let Point {
            x: cursor_x,
            y: cursor_y,
        } = self
            .screen()
            .cursor();
        let mut cell = border_cell(template);
        cell.attributes
            .insert(CellAttributes::CHARSET);

        let first = if left {
            BorderCellType::RightTee
        } else {
            BorderCellType::Horizontal
        };
        first.set_box_cell(lines, &mut cell);
        self.write_cell(&cell);
        BorderCellType::Horizontal.set_box_cell(lines, &mut cell);
        for _ in 1..width - 1 {
            self.write_cell(&cell);
        }
        let last = if right {
            BorderCellType::LeftTee
        } else {
            BorderCellType::Horizontal
        };
        last.set_box_cell(lines, &mut cell);
        self.write_cell(&cell);

        self.set_cursor(Some(cursor_x), Some(cursor_y));
    }

    /// Draws a vertical ACS line `height` long, with tees at the top or bottom.
    /// Port of `screen_write_vline()`; restores the cursor after cell output. `height` must be nonzero.
    pub fn vline(&mut self, height: u32, top: bool, bottom: bool, template: Option<&Cell>) {
        let Point {
            x: cursor_x,
            y: cursor_y,
        } = self
            .screen()
            .cursor();
        let mut cell = border_cell(template);
        cell.attributes
            .insert(CellAttributes::CHARSET);

        self.put_char(&cell, if top { b'w' } else { b'x' });
        for y in 1..height - 1 {
            self.set_cursor(Some(cursor_x), Some(cursor_y + y));
            self.put_char(&cell, b'x');
        }
        self.set_cursor(Some(cursor_x), Some(cursor_y + height - 1));
        self.put_char(&cell, if bottom { b'v' } else { b'x' });

        self.set_cursor(Some(cursor_x), Some(cursor_y));
    }

    /// Draws only the border of a `width` by `height` box and returns its final styled cell.
    /// Border phase of `screen_write_box()`; both dimensions must be at least two. Palette mapping is
    /// disabled; the caller restores the cursor after any title output to preserve emission order.
    pub fn draw_box_border(
        &mut self,
        width: u32,
        height: u32,
        lines: BoxLines,
        template: Option<&Cell>,
    ) -> Cell {
        let Point {
            x: cursor_x,
            y: cursor_y,
        } = self
            .screen()
            .cursor();
        let mut cell = border_cell(template);
        cell.attributes
            .insert(CellAttributes::CHARSET);
        cell.flags
            .insert(CellFlags::NO_PALETTE);

        // Step 1: the top edge.
        BorderCellType::DownRight.set_box_cell(lines, &mut cell);
        self.write_cell(&cell);
        BorderCellType::Horizontal.set_box_cell(lines, &mut cell);
        for _ in 1..width - 1 {
            self.write_cell(&cell);
        }
        BorderCellType::DownLeft.set_box_cell(lines, &mut cell);
        self.write_cell(&cell);

        // Step 2: the bottom edge.
        self.set_cursor(Some(cursor_x), Some(cursor_y + height - 1));
        BorderCellType::UpRight.set_box_cell(lines, &mut cell);
        self.write_cell(&cell);
        BorderCellType::Horizontal.set_box_cell(lines, &mut cell);
        for _ in 1..width - 1 {
            self.write_cell(&cell);
        }
        BorderCellType::UpLeft.set_box_cell(lines, &mut cell);
        self.write_cell(&cell);

        // Step 3: both sides.
        BorderCellType::Vertical.set_box_cell(lines, &mut cell);
        let right_x = cursor_x + width - 1;
        for y in 1..height - 1 {
            let row = cursor_y + y;
            self.set_cursor(Some(cursor_x), Some(row));
            self.write_cell(&cell);
            self.set_cursor(Some(right_x), Some(row));
            self.write_cell(&cell);
        }

        cell
    }

    /// Writes one byte using the template's style and the normal cell mutation/emission rules.
    /// Port of `screen_write_putc()`; leaves the caller's template unchanged.
    pub fn put_char(&mut self, template: &Cell, character: u8) {
        let mut cell = *template;
        cell.character = Utf8Char::from_byte(character);
        self.write_cell(&cell);
    }

    /// Builds and renders a NUL-terminated message with no column limit, using the template's style.
    /// Port of `screen_write_puts()`; message building completes before any screen output.
    pub fn puts(&mut self, template: &Cell, build: impl FnOnce(&mut ByteWriter)) {
        self.nputs(-1, template, build);
    }
    /// Builds a message before rendering up to `maxlen` columns; zero/negative values are unbounded.
    /// Port of `screen_write_nputs()`; decoding and output follow the byte-message path.
    pub fn nputs(&mut self, maxlen: isize, template: &Cell, build: impl FnOnce(&mut ByteWriter)) {
        self.nputs_bytes(maxlen, template, &build_message(build));
    }

    /// Renders message bytes through their first NUL, bounding printed columns only when `maxlen` is positive.
    /// Port of `screen_write_vnputs()`; skips unusable UTF-8 and stops at truncation. A wide character crossing
    /// the limit is replaced by remaining spaces; SOH toggles charset and newline performs linefeed/return.
    pub fn nputs_bytes(&mut self, maxlen: isize, template: &Cell, message: &[u8]) {
        // Step 1: keep message decoding local; each unit reuses the template cell's character storage.
        let mut cell = *template;
        let mut units = MessageUnits::new(message);
        let mut size = 0;
        while let Some(unit) = units.next(
            self.screen
                .grid()
                .widths(),
            &mut cell.character,
        ) {
            // Step 2: enforce the same column budget for decoded characters and individual bytes.
            let width = match unit {
                MessageUnit::Character => usize::from(
                    cell.character
                        .width(),
                ),
                MessageUnit::Byte(_) => 1,
            };
            if crosses_column_bound(maxlen, size, width) {
                if let MessageUnit::Character = unit {
                    while size < maxlen as usize {
                        self.put_char(&cell, b' ');
                        size += 1;
                    }
                }
                break;
            }
            // Step 3: draw complete characters or interpret controls without charging them printed columns.
            match unit {
                MessageUnit::Character => {
                    size += width;
                    self.write_cell(&cell);
                }
                MessageUnit::Byte(byte) => {
                    if byte == 0x01 {
                        cell.attributes
                            .toggle(CellAttributes::CHARSET);
                    } else if byte == b'\n' {
                        self.linefeed(false, Colour::Default);
                        self.carriage_return();
                    } else if prints_as_one_column(byte) {
                        size += 1;
                        self.put_char(&cell, byte);
                    }
                }
            }
        }
    }

    /// Builds styled text and wraps at spaces/newlines within the supplied column/width and row budget.
    /// Port of `screen_write_text()`; writes complete characters through the normal cell path. Returns false
    /// if text remains or the last allowed row cannot accept the requested continuation. On success, `more`
    /// leaves the cursor on the current row unless full; otherwise it advances to the next row at `column`.
    pub fn write_text(
        &mut self,
        column: u32,
        width: u32,
        lines: u32,
        more: bool,
        template: &Cell,
        build: impl FnOnce(&mut ByteWriter),
    ) -> bool {
        // Step 1: build complete characters and the row budget before any callback can observe output.
        let first_line = self
            .screen
            .cursor_y();
        let last_line = if lines == 0 {
            first_line.checked_sub(1)
        } else {
            first_line.checked_add(lines - 1)
        };
        let mut cell = *template;
        let widths = self
            .screen
            .grid()
            .widths();
        let text = widths.characters(&build_message(build));
        let mut left = column + width
            - self
                .screen
                .cursor_x();
        let mut start = 0;
        loop {
            // Step 2: find a fitting line, preferring an explicit newline or the last fitting space.
            let (end, next) = Self::text_line_end(&text, start, left);
            // Step 3: draw complete cells before deciding whether to continue on the next row.
            for character in &text[start..end] {
                cell.character = *character;
                self.write_cell(&cell);
            }
            start = next;
            if Some(
                self.screen
                    .cursor_y(),
            ) == last_line
                || text[start].is_empty()
            {
                break;
            }
            self.cursor_move(
                Some(column),
                Some(
                    self.screen
                        .cursor_y()
                        + 1,
                ),
                false,
            );
            left = width;
        }
        // Step 4: report unconsumed text before applying the caller's continuation-cursor policy.
        let filled_last_line = column + width
            == self
                .screen
                .cursor_x();
        if Some(
            self.screen
                .cursor_y(),
        ) == last_line
            && (!more || filled_last_line)
            || !text[start].is_empty()
        {
            return false;
        }
        if !more || filled_last_line {
            self.cursor_move(
                Some(column),
                Some(
                    self.screen
                        .cursor_y()
                        + 1,
                ),
                false,
            );
        }
        true
    }

    /// Finds a fitting character span and the next start, consuming a delimiter but not a split word.
    /// Part of `screen_write_text()`; `text` has an empty sentinel and `start` indexes that array.
    ///
    /// # Panics
    /// Panics if the starting index or required empty sentinel is missing.
    #[inline]
    fn text_line_end(text: &[Utf8Char], start: usize, left: u32) -> (usize, usize) {
        let is_byte = |character: &Utf8Char, byte: u8| character.len() == 1 && character.first_byte() == byte;
        // Step 1: measure complete characters up to the newline or available column bound.
        let mut used = 0;
        let mut end = start;
        while !text[end].is_empty() && !is_byte(&text[end], b'\n') {
            let character_width = u32::from(text[end].width());
            if used + character_width > left {
                break;
            }
            used += character_width;
            end += 1;
        }
        // Step 2: prefer a fitting space; a word with no space keeps the measured hard boundary.
        if text[end].is_empty() {
            return (end, end);
        }
        if is_byte(&text[end], b'\n') || is_byte(&text[end], b' ') {
            return (end, end + 1);
        }
        match (start + 1..=end)
            .rev()
            .find(|&index| is_byte(&text[index], b' '))
        {
            Some(space) => (space, space + 1),
            None => (end, end),
        }
    }

    /// Sends an external clipboard selection through the initialized target; does not alter screen selection.
    /// Port of `screen_write_setselection()`; initialization and client dispatch release the screen.
    pub fn set_selection(&mut self, clip: &[u8], data: &[u8]) {
        let mut context = DrawingContext::default();
        self.init_tty_context(&mut context, false, false);
        self.dispatch(
            ScreenOutputCommand::SetSelection {
                clip,
                data,
            },
            &mut context,
        );
    }

    /// Sends unmodified terminal bytes, optionally selecting clients whose sessions merely link the pane window.
    /// Port of `screen_write_rawstring()`; initialization and dispatch release the screen, with no grid mutation.
    pub(crate) fn raw_string(&mut self, data: &[u8], allow_invisible_panes: bool) {
        let mut context = DrawingContext::default();
        self.init_tty_context(&mut context, false, false);
        if allow_invisible_panes {
            context
                .flags_mut()
                .insert(DrawingFlags::INVISIBLE_PANES);
        }
        self.dispatch(ScreenOutputCommand::RawString(data), &mut context);
    }

    /// Copies source grid coordinates, including history rows, into an already large enough target region.
    /// Port of `screen_write_fast_copy()`; bypasses selection styling and stops each row at stored/width/visibility
    /// bounds. Output callbacks release the target screen; the original target cursor is restored afterward.
    pub fn fast_copy(&mut self, source: &Screen, x: u32, y: u32, width: u32, height: u32) {
        // Step 1: retain the original target cursor and resolve pane placement before walking source rows.
        let cursor = self
            .screen
            .cursor();
        if width == 0 || height == 0 {
            return;
        }
        let Point {
            x: pane_x,
            y: pane_y,
        } = self.pane_offset();
        let mut context = DrawingContext::default();
        // Step 2: copy and emit cells in source order, stopping at storage, width or visibility bounds.
        let source_grid = source.grid();
        for source_y in y..y + height {
            if source_y >= source_grid.history_size() + source_grid.height() {
                break;
            }
            self.screen
                .set_cursor_x(cursor.x);
            self.init_tty_context(&mut context, false, false);
            let ranges = self.uncovered_ranges(
                pane_x
                    + self
                        .screen
                        .cursor_x() as i32,
                pane_y
                    + self
                        .screen
                        .cursor_y() as i32,
                width,
            );
            self.fast_copy_line(source_grid, source_y, x..x + width, pane_x, &ranges, &mut context);
            let next_y = self
                .screen
                .cursor_y()
                + 1;
            self.screen
                .set_cursor_y(next_y);
        }
        // Step 3: restore the target cursor after all row output and its reentrant callbacks complete.
        self.screen
            .set_cursor(cursor);
    }

    /// Copies one source row in order, stopping at storage/width bounds or after storing an invisible cell.
    /// Part of `screen_write_fast_copy()`; context and visibility were initialized for the target row.
    /// Each emitted cell advances both cursors by one, including wide cells and padding, as in C.
    #[inline]
    fn fast_copy_line(
        &mut self,
        source: &Grid,
        source_y: u32,
        columns: Range<u32>,
        pane_x: i32,
        ranges: &DrawingRanges,
        context: &mut DrawingContext,
    ) {
        for source_x in columns.clone() {
            // Step 1: stop at the original storage and complete-character bounds before changing the grid.
            let source_stored = source
                .line(source_y)
                .stored_cell_count();
            let target_grid = self
                .screen
                .grid();
            let target_stored = target_grid
                .line(
                    self.screen
                        .cursor_y(),
                )
                .stored_cell_count();
            if source_x >= source_stored
                && self
                    .screen
                    .cursor_x()
                    >= target_stored
            {
                break;
            }
            let cell = source.cell(source_x, source_y);
            if source_x
                + u32::from(
                    cell.character
                        .width(),
                )
                > columns.end
            {
                break;
            }
            // Step 2: store before checking visibility; even the first hidden cell must reach the grid.
            let Point {
                x: target_x,
                y: target_y,
            } = self
                .screen
                .cursor();
            self.screen
                .grid_mut()
                .view_set_cell(target_x, target_y, &cell);
            // Floating origins may be negative: C tests visibility after unsigned conversion.
            if !self
                .borrow
                .output()
                .position_is_visible(
                    ranges,
                    self.screen
                        .cursor_x()
                        .wrapping_add_signed(pane_x),
                )
            {
                break;
            }
            // Step 3: output without a grid borrow, then advance the captured and live cursors in order.
            *context.flags_mut() &= DrawingFlags::SYNC;
            self.dispatch(ScreenOutputCommand::Cell(&cell), context);
            let mut next_cursor = context.cursor();
            next_cursor.x += 1;
            context.move_cursor(next_cursor);
            let next_x = self
                .screen
                .cursor_x()
                + 1;
            self.screen
                .set_cursor_x(next_x);
        }
    }

    /// Copies a cleared preview region around a visible source cursor, or from its top-left otherwise.
    /// Port of `screen_write_preview()`; the target must be large enough. `None` includes all source rows;
    /// a cursor highlight is written afterward in reverse style and advances the target cursor normally.
    pub fn preview_rows(&mut self, source: &Screen, width: u32, height: Option<u32>) {
        let Point {
            x: cursor_x,
            y: cursor_y,
        } = self
            .screen
            .cursor();
        let source_cursor = source.cursor();
        let shows_cursor = source
            .mode()
            .contains(ScreenMode::CURSOR);
        let grid = source.grid();
        let (source_width, source_height, history_size) = (grid.width(), grid.height(), grid.history_size());
        let copy_height = height.unwrap_or(source_height);
        let view_start = |cursor: u32, view: u32, size: u32| {
            let mut start = cursor.saturating_sub(view / 3);
            if view > size.saturating_sub(start) {
                start = size.saturating_sub(view);
            }
            start
        };
        let (x, y) = if shows_cursor {
            (
                view_start(source_cursor.x, width, source_width),
                height.map_or(0, |rows| view_start(source_cursor.y, rows, source_height)),
            )
        } else {
            (0, 0)
        };
        self.fast_copy(source, x, history_size + y, width, copy_height);
        if shows_cursor {
            let mut cell = source
                .grid()
                .view_cell(source_cursor.x, source_cursor.y);
            cell.attributes
                .insert(CellAttributes::REVERSE);
            self.set_cursor(Some(cursor_x + (source_cursor.x - x)), Some(cursor_y + (source_cursor.y - y)));
            self.write_cell(&cell);
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn obscured_collected_text_redraws_only_the_clipped_span() {
        use crate::emulator::test_support::input::PaneFixture;
        use crate::kernel::geometry::Point;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        for (x, expected) in [(-2, b"S1;ZC1;1;2345".as_slice()), (18, b"S1;ZC1;19;01")] {
            let fixture = PaneFixture::new(1);
            fixture
                .core()
                .mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .pane_mut(fixture.pane())
                        .unwrap()
                        .set_position(Point {
                            x,
                            y: 0,
                        });
                });
            fixture.parse(b"012345");
            assert_eq!(fixture.tty_bytes(0), expected, "pane x={x}");
        }
    }

    #[test]
    fn insert_mode_redraws_visible_spans_without_shifting_an_obscuring_pane() {
        use super::*;
        use crate::emulator::test_support::input::PaneFixture;
        use crate::kernel::geometry::Size;
        use crate::mux::spawn::SpawnFlags;
        use crate::server::layout_fix::resize_pane;
        use crate::tty::term::TermCaps;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let core = fixture.core();
        let mux = core.mux_borrow();
        let client = core
            .client_borrow()
            .with_clients(|clients| clients.client_keys()[0]);
        core.client_borrow()
            .with_clients_mut(|clients| {
                let mut term = Box::new(TermCaps::new(b"test", None));
                for capability in [b"cup=C%i%p1%d;%p2%d;".as_slice(), b"ich=INSERT%p1%d;", b"sgr0=Z"] {
                    term.apply(capability, false);
                }
                clients
                    .client_mut(client)
                    .unwrap()
                    .tty_mut()
                    .install_term(term);
            });
        fixture.parse(b"abcdefghijklmnopqrst");
        let before = fixture
            .tty_bytes(0)
            .len();
        let window = mux.with_registry(|registry| {
            registry
                .pane(fixture.pane())
                .unwrap()
                .window_key()
                .unwrap()
        });
        let floating =
            crate::server::pane_create::add_pane(core.server_borrow(), window, None, 0, SpawnFlags::FLOATING);
        mux.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window)
                .unwrap();
            let cell = window
                .layout_mut()
                .create(None);
            window
                .layout_mut()
                .set_floating(cell, true);
            let pane = registry
                .pane_mut(floating)
                .unwrap();
            pane.set_layout_cell(Some(cell));
            pane.set_position(Point {
                x: 6,
                y: 0,
            });
            pane.options_mut()
                .set_number(b"pane-border-lines", 6);
        });
        resize_pane(
            core.server_borrow(),
            floating,
            Size {
                width: 8,
                height: 2,
            },
        );

        fixture.parse(b"\x1b[1;1H\x1b[4hX\x1b[4l");

        let output = fixture.tty_bytes(0);
        let emitted = &output[before..];
        assert!(
            !emitted
                .windows(6)
                .any(|bytes| bytes == b"INSERT"),
            "{emitted:?}"
        );
        assert!(
            emitted
                .windows(6)
                .any(|bytes| bytes == b"Xabcde"),
            "{emitted:?}"
        );
        assert!(
            emitted
                .windows(6)
                .any(|bytes| bytes == b"nopqrs"),
            "{emitted:?}"
        );
        mux.with_registry_and_screens(|_, screens| {
            let pane = screens
                .get(fixture.pane())
                .unwrap();
            assert_eq!(
                pane.base()
                    .grid()
                    .view_string_cells(0, 0, 20),
                b"Xabcdefghijklmnopqrs"
            );
        });
    }

    #[test]
    fn alternate_entry_delivers_preexisting_pending_resize() {
        use crate::emulator::test_support::input::PaneFixture;
        use crate::process::PaneResize;
        use crate::runtime::test_support::pending_endpoint;
        use rustix::termios::{Winsize, tcgetwinsize};

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(0);
        let core = fixture.core();
        let mux = core.mux_borrow();
        let pty = crate::platform::pty::open_pty(
            None,
            Some(Winsize {
                ws_col: 80,
                ws_row: 24,
                ws_xpixel: 0,
                ws_ypixel: 0,
            }),
        )
        .unwrap();
        let (master, slave) = pty.into_parts();
        mux.with_pane_process_mut(fixture.pane(), |record| {
            let io = record.io_mut();
            io.install_endpoint(*pending_endpoint(master, true, true));
            io.queue_resize(PaneResize::new(20, 5, 80, 24));
        });

        fixture.parse(b"\x1b[?1049h");

        let size = tcgetwinsize(&slave).unwrap();
        assert_eq!((size.ws_col, size.ws_row), (20, 5));
        assert_eq!(
            mux.with_pane_process(fixture.pane(), |record| record
                .io()
                .has_pending_resizes()),
            Some(false)
        );
        assert!(
            !mux.deadlines()
                .is_armed(
                    crate::runtime::DeadlineOwner::Pane(fixture.pane()),
                    crate::runtime::DeadlineKind::PaneResize
                )
        );
    }

    #[test]
    fn nowrap_collects_before_the_right_margin_and_overwrites_the_last_cell() {
        use super::*;
        use crate::emulator::test_support::screen_write::ScreenOptions;

        let options = ScreenOptions::install();
        let core = options.core();
        for width in [2, 5] {
            let mut screen = Screen::default();
            screen.init(
                core.ui_borrow()
                    .screen_resources(),
                width,
                2,
                0,
            );
            core.ui_borrow()
                .with_writer(|borrow| {
                    let mut writer = ScreenWriter::start(borrow, &mut screen);
                    writer
                        .screen_mut()
                        .remove_mode(ScreenMode::WRAP);
                    let mut cell = GRID_DEFAULT_CELL;
                    for _ in 0..width - 1 {
                        cell.character = Utf8Char::from_byte(b'A');
                        writer.collect_add(&cell);
                    }
                    assert_eq!(
                        writer
                            .state
                            .collect
                            .pending_width(),
                        width - 1
                    );
                    assert_eq!(
                        writer
                            .screen()
                            .cursor_x(),
                        0
                    );
                    for byte in b"BC" {
                        cell.character = Utf8Char::from_byte(*byte);
                        writer.collect_add(&cell);
                        assert_eq!(
                            writer
                                .state
                                .collect
                                .pending_width(),
                            0
                        );
                        assert_eq!(
                            writer
                                .screen()
                                .cursor(),
                            Point {
                                x: width - 1,
                                y: 0
                            }
                        );
                    }
                    writer.finish();
                });
            assert_eq!(
                screen
                    .grid()
                    .view_cell(width - 1, 0)
                    .character
                    .as_bytes(),
                b"C"
            );
            for x in 0..width - 1 {
                assert_eq!(
                    screen
                        .grid()
                        .view_cell(x, 0)
                        .character
                        .as_bytes(),
                    b"A"
                );
            }
        }
    }

    mod collect_buffer {
        //! Collected commands are pinned through their written terminal bytes and final grid.

        use super::super::{Colour, Point, Screen};
        use crate::app::core::CoreState;
        use crate::emulator::drawing_context::DrawingContext;
        use crate::emulator::screen_output::{DrawingRanges, Redraw, ScreenOutput, ScreenOutputCommand};
        use crate::emulator::screen_write::WriterScreen;
        use crate::emulator::screen_write::{ScreenWriter, WriterTarget};
        use crate::emulator::writer_dispatch_state::WriterDispatchState;
        use crate::kernel::cell::Cell;
        use crate::kernel::cell::GRID_DEFAULT_CELL;
        use crate::kernel::colour::AnsiColour;
        use crate::text::utf8::Utf8Char;
        use crate::tty::term::TermCaps;
        use std::io::Write;

        fn record_cell(out: &mut Vec<u8>, cell: &Cell) -> std::io::Result<()> {
            out.extend_from_slice(
                cell.character
                    .as_bytes(),
            );
            write!(
                out,
                "/{:x}/{:x}/{:?}/{:?}",
                cell.attributes
                    .bits(),
                cell.flags
                    .bits(),
                cell.foreground,
                cell.background
            )
        }

        /// Observes reply ordering at the actual flush initializer, forwarding all emission unchanged.
        struct ReplyOrderedOutput<'a> {
            core: &'a CoreState,
            dispatch: crate::ui::screen_dispatch::ScreenDispatch<'a>,
            initializations: std::cell::Cell<usize>,
        }

        impl ScreenOutput for ReplyOrderedOutput<'_> {
            fn initialize(
                &self,
                state: &mut WriterDispatchState,
                screen: &mut WriterScreen<'_>,
                context: &mut DrawingContext,
                is_sync: bool,
                check_obscured: bool,
            ) {
                self.core
                    .mux_borrow()
                    .with_registry_and_pane_process(|registry, processes| {
                        let pane = registry
                            .pane_keys()
                            .next()
                            .expect("reply pane is registered");
                        let record = processes
                            .get(pane)
                            .unwrap();
                        let endpoint = record
                            .io()
                            .endpoint()
                            .unwrap();
                        assert_eq!(endpoint.pending_write_bytes(), b"\x1b[1;2R".len(), "reply was overtaken");
                    });
                self.initializations
                    .set(
                        self.initializations
                            .get()
                            + 1,
                    );
                ScreenOutput::initialize(&self.dispatch, state, screen, context, is_sync, check_obscured);
            }
            fn send(
                &self,
                state: &mut WriterDispatchState,
                screen: &mut WriterScreen<'_>,
                command: ScreenOutputCommand<'_>,
                context: &mut DrawingContext,
            ) {
                ScreenOutput::send(&self.dispatch, state, screen, command, context);
            }
            fn redraw_line(
                &self,
                state: &mut WriterDispatchState,
                screen: &mut WriterScreen<'_>,
                context: &mut DrawingContext,
                y: u32,
            ) {
                ScreenOutput::redraw_line(&self.dispatch, state, screen, context, y);
            }
            fn redraw_pane(
                &self,
                state: &mut WriterDispatchState,
                screen: &mut WriterScreen<'_>,
                context: &mut DrawingContext,
            ) {
                ScreenOutput::redraw_pane(&self.dispatch, state, screen, context);
            }
            fn dispatch_or_redraw(
                &self,
                state: &mut WriterDispatchState,
                screen: &mut WriterScreen<'_>,
                context: &mut DrawingContext,
                command: ScreenOutputCommand<'_>,
                redraw: Redraw,
            ) {
                ScreenOutput::dispatch_or_redraw(&self.dispatch, state, screen, context, command, redraw);
            }
            fn redraw(&self, context: &DrawingContext, row: u32, count: u32) {
                ScreenOutput::redraw(&self.dispatch, context, row, count);
            }
            fn pane_is_obscured(&self, state: &mut WriterDispatchState) -> bool {
                ScreenOutput::pane_is_obscured(&self.dispatch, state)
            }
            fn uncovered_ranges(
                &self,
                state: &WriterDispatchState,
                screen: &mut WriterScreen<'_>,
                x: i32,
                y: i32,
                width: u32,
            ) -> DrawingRanges {
                ScreenOutput::uncovered_ranges(&self.dispatch, state, screen, x, y, width)
            }
            fn position_is_visible(&self, ranges: &[std::ops::Range<u32>], x: u32) -> bool {
                ScreenOutput::position_is_visible(&self.dispatch, ranges, x)
            }
            fn pane_offset(&self, state: &WriterDispatchState) -> Point<i32> {
                ScreenOutput::pane_offset(&self.dispatch, state)
            }
            fn should_draw_lines(
                &self,
                state: &WriterDispatchState,
                screen: &mut WriterScreen<'_>,
                y: u32,
                count: u32,
            ) -> bool {
                ScreenOutput::should_draw_lines(&self.dispatch, state, screen, y, count)
            }
            fn set_cursor(
                &self,
                state: &WriterDispatchState,
                screen: &mut WriterScreen<'_>,
                x: Option<u32>,
                y: Option<u32>,
            ) {
                ScreenOutput::set_cursor(&self.dispatch, state, screen, x, y);
            }
            fn send_sync_scroll(
                &self,
                state: &mut WriterDispatchState,
                screen: &mut WriterScreen<'_>,
                context: &mut DrawingContext,
                count: u32,
            ) {
                ScreenOutput::send_sync_scroll(&self.dispatch, state, screen, context, count);
            }
        }

        /// Exercises overlapping runs, wraps, wide cells, edits, region scrolls,
        /// oversized scroll counts and text still pending at finish.
        fn drive(writer: &mut ScreenWriter<'_>) {
            let plain = GRID_DEFAULT_CELL;
            let mut red = plain;
            red.foreground = Colour::Basic(AnsiColour::Red);
            let blue = Colour::Basic(AnsiColour::Blue);
            type_ascii(writer, b"hello world", &plain);
            writer.collect_end();
            writer.cursor_move(Some(2), Some(0), false);
            type_ascii(writer, b"XY", &red);
            writer.collect_end();
            writer.cursor_move(Some(0), Some(0), false);
            type_ascii(writer, b"ab", &plain);
            writer.collect_end();
            writer.cursor_move(Some(9), Some(0), false);
            type_ascii(writer, b"Z", &red);
            writer.collect_end();
            writer.cursor_move(Some(7), Some(0), false);
            writer.clear_end_of_line(blue);
            writer.cursor_move(Some(1), Some(0), false);
            writer.clear_start_of_line(Colour::Default);

            writer.cursor_move(Some(6), Some(1), false);
            type_ascii(writer, b"wrapping-run", &plain);
            writer.collect_end();
            writer.nputs(-1, &plain, |out| out.bytes("\u{4e16}a".as_bytes()));

            writer.cursor_move(Some(0), Some(3), false);
            type_ascii(writer, b"line3", &plain);
            writer.collect_end();
            writer.insert_line(1, Colour::Default);
            writer.cursor_move(Some(4), Some(3), false);
            type_ascii(writer, b"mid", &red);
            writer.collect_end();
            writer.insert_character(2, blue);
            writer.delete_character(1, Colour::Default);
            writer.clear_character(2, blue);
            writer.delete_line(1, Colour::Default);

            writer.scroll_region(1, 4);
            writer.cursor_move(Some(0), Some(4), false);
            for text in [&b"one"[..], b"two", b"three"] {
                type_ascii(writer, text, &plain);
                writer.collect_end();
                writer.carriage_return();
                writer.linefeed(false, Colour::Default);
            }
            writer.scroll_up(2, blue);
            type_ascii(writer, b"after", &red);
            writer.collect_end();
            writer.linefeed(false, blue);
            writer.scroll_up(9, Colour::Default);
            type_ascii(writer, b"kept", &plain);
            writer.collect_end();

            writer.scroll_region(0, 5);
            writer.cursor_move(Some(3), Some(5), false);
            type_ascii(writer, b"tail", &red);
            writer.collect_end();
            writer.clear_line(blue);
            writer.cursor_move(Some(2), Some(2), false);
            type_ascii(writer, b"pending", &plain);
        }

        fn type_ascii(writer: &mut ScreenWriter<'_>, text: &[u8], template: &Cell) {
            for &byte in text {
                let mut cell = *template;
                cell.character = Utf8Char::from_byte(byte);
                writer.collect_add(&cell);
            }
        }

        fn fnv1a(bytes: &[u8]) -> u64 {
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
                    // Wraps like C: FNV-1a multiplies modulo 2^64.
                    (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
                })
        }

        /// Given collected edits, wraps and scrolls, when dispatched, then the terminal and final grid stay pinned.
        #[test]
        fn collected_bytes_and_grid_keep_order_and_clipping() {
            use crate::kernel::geometry::Size;
            use crate::tty::test_support::tty_bytes;

            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = crate::emulator::test_support::input::PaneFixture::new(1);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let client = core
                .client_borrow()
                .with_clients(|clients| clients.client_keys()[0]);
            mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                let window = pane
                    .window_key()
                    .unwrap();
                registry
                    .window_mut(window)
                    .unwrap()
                    .set_size(Size {
                        width: 12,
                        height: 6,
                    });
            });
            crate::server::layout_fix::resize_pane(
                core.server_borrow(),
                fixture.pane(),
                Size {
                    width: 12,
                    height: 6,
                },
            );
            mux.with_registry_mut(|registry| {
                registry
                    .pane_mut(fixture.pane())
                    .unwrap()
                    .id();
                mux.screens()
                    .remove_flags(fixture.pane(), crate::emulator::pane_screens::ScreenFlags::REDRAW);
            });
            let mut term = Box::new(TermCaps::new(b"test", None));
            for capability in [
                b"cup=C%i%p1%d;%p2%d;".as_slice(),
                b"sgr0=Z",
                b"setaf=F%p1%d;",
                b"setab=B%p1%d;",
                b"colors=8",
                b"bce=1",
                b"el=E",
                b"el1=L",
                b"ech=X%p1%d;",
                b"ich=I%p1%d;",
                b"dch=D%p1%d;",
                b"il=A%p1%d;",
                b"il1=A",
                b"dl=Q%p1%d;",
                b"dl1=Q",
                b"csr=R%p1%d;%p2%d;",
                b"indn=N%p1%d;",
                b"ri=U",
                b"clear=K",
            ] {
                term.apply(capability, false);
            }
            core.client_borrow()
                .with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    client.mark_utf8();
                    let tty = client.tty_mut();
                    tty.install_term(term);
                    tty.set_size(
                        Size {
                            width: 12,
                            height: 6,
                        },
                        Size::default(),
                    );
                });
            let mut screen = Screen::default();
            screen.init(
                core.ui_borrow()
                    .screen_resources(),
                12,
                6,
                0,
            );

            // When
            core.ui_borrow()
                .with_pane_writer(fixture.pane(), |borrow| {
                    let mut writer = ScreenWriter::start_pane(borrow, fixture.pane(), &mut screen);
                    drive(&mut writer);
                    writer.finish();
                });

            // Then
            let output = tty_bytes(core, client);
            let mut grid = Vec::new();
            let cursor = screen.cursor();
            let (upper, lower) = screen.scroll_region();
            writeln!(grid, "cursor {},{} region {}-{}", cursor.x, cursor.y, upper, lower).unwrap();
            for y in 0..6 {
                for x in 0..12 {
                    let cell = screen
                        .grid()
                        .view_cell(x, y);
                    record_cell(&mut grid, &cell).unwrap();
                    grid.push(b' ');
                }
                grid.push(b'\n');
            }
            assert_eq!(
                output,
                b"C3;7;Z\xe4\xb8\x96aC1;2;LC1;3;F1;XYZo wB4;EC2;7;Zwrapping-run\r\nline3R0;5;C4;6;A1;C4;5;F1;midZB4;I2;ZD1;B4;X2;ZQ1;C1;1;R1;4;C1;1;N3;B4;N3;ZN4;\r\nE\r\nE\r\nEC5;5;LC5;6;keptEC3;3;pendingB4;C6;1;E",
                "collected output order or clipping changed",
            );
            assert_eq!(fnv1a(&grid), 14_634_537_783_506_196_108, "grid: {}", String::from_utf8_lossy(&grid));
        }

        /// Given collected text around a query, when parsed, then the reply precedes all TTY commands.
        #[test]
        fn reply_precedes_collected_output() {
            use crate::emulator::input::{InputOwner, InputParserHandle, input_parse_screen};
            use crate::emulator::test_support::input::PaneFixture;
            use crate::runtime::ModelLink;
            use crate::runtime::NativeEndpoint;
            use crate::tty::test_support::tty_bytes;

            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let ui = core.ui_borrow();
            let server = core.server_borrow();
            let (stream, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
            let endpoint = NativeEndpoint::create(stream.into(), ModelLink::Role, true, true);
            core.mux_borrow()
                .with_pane_process_mut(fixture.pane(), |record| {
                    record
                        .io_mut()
                        .install_endpoint(endpoint)
                })
                .unwrap();
            let parser =
                server.with_input(None, |input| InputParserHandle::new(input, InputOwner::Pane(fixture.pane())));
            let mut screen = Screen::default();
            screen.init(ui.screen_resources(), 80, 24, 0);
            let client = core
                .client_borrow()
                .with_clients(|clients| clients.client_keys()[0]);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    let tty = client.tty_mut();
                    let mut term = Box::new(TermCaps::new(b"test", None));
                    term.apply(b"cup=C%i%p1%d;%p2%d;", false);
                    term.apply(b"sgr0=Z", false);
                    tty.install_term(term);
                });
            // When
            ui.emulator()
                .with_input_parser(parser.owner(), |parser| {
                    ui.with_pane_writer(fixture.pane(), |borrow| {
                        let mut writer = ScreenWriter::start_pane(borrow, fixture.pane(), &mut screen);
                        server.with_input(None, |input| {
                            crate::emulator::test_support::input::PendingInput::parse_collecting(
                                parser,
                                input,
                                &mut writer,
                                b"A\x1b[6nB",
                            )
                        });
                        writer.collect_end();
                        assert!(tty_bytes(core, client).is_empty(), "text escaped before the observed flush");
                        let output = ReplyOrderedOutput {
                            core,
                            dispatch: crate::ui::screen_dispatch::ScreenDispatch::new(ui),
                            initializations: std::cell::Cell::new(0),
                        };
                        for row in 0..24 {
                            ui.with_pane_writer(fixture.pane(), |borrow| {
                                writer
                                    .state
                                    .flush
                                    .flush_line(
                                        crate::emulator::writer_borrow::WriterBorrow::new(
                                            borrow.screens(),
                                            borrow.emulator(),
                                            borrow.deadlines(),
                                            &output,
                                            borrow.history(),
                                            borrow.pane(),
                                        ),
                                        &mut writer.screen,
                                        &mut writer
                                            .state
                                            .dispatch,
                                        row,
                                    );
                            });
                        }
                        assert!(
                            output
                                .initializations
                                .get()
                                > 0,
                            "initialization boundary was not exercised"
                        );
                        writer.finish();
                    });
                })
                .unwrap();
            // Then
            let output = tty_bytes(core, client);
            assert_eq!(output, b"C1;1;ZAB", "collected bytes changed");
            // The byte oracle uses the production capture constructor, not a reply recorder on the live parser.
            let captured = crate::emulator::test_support::input::reply_parser(core, InputOwner::default());
            screen.set_cursor(Point::default());
            ui.emulator()
                .with_input_parser(captured.owner(), |parser| {
                    server.with_input(None, |input| {
                        input_parse_screen(
                            input,
                            parser,
                            &mut screen,
                            None,
                            WriterTarget::Detached,
                            b"A\x1b[6nB",
                        )
                    });
                    assert_eq!(
                        crate::emulator::test_support::input::ReplyCapture::take_replies(parser),
                        b"\x1b[1;2R",
                        "reply bytes changed"
                    );
                })
                .unwrap();
            server.with_input(None, |input| captured.release(input));
            server.with_input(None, |input| parser.release(input));
            assert_eq!(crate::emulator::test_support::input::registered_parser_count(core), 1);
        }
    }

    mod character_combination {
        use super::super::{HangulJamoState, Utf8Char, hanguljamo_check_state, jamo_state, should_combine};

        mod codepoint_boundaries {
            use super::*;

            /// Given extended UTF-8 at the wchar boundary, when combined, then it is not an emoji rule.
            #[test]
            fn extended_codepoints_do_not_alias_regional_indicators() {
                // Given
                let indicator = character("\u{1f1e6}");
                for bytes in [
                    b"\xf4\x8f\xbf\xbf".as_slice(),
                    b"\xf4\x90\x80\x80",
                    b"\xfd\xbf\xbf\xbf\xbf\xbf",
                    b"\xfe\x80\x80\x80\x80\x80",
                ] {
                    let extended = Utf8Char::from_parts(bytes, 1);
                    // When / Then
                    assert!(!should_combine(&indicator, &extended), "{bytes:?}");
                    assert!(!should_combine(&extended, &indicator), "{bytes:?}");
                }
                assert!(should_combine(&indicator, &character("\u{1f1ff}")));
            }
        }

        fn character(text: &str) -> Utf8Char {
            Utf8Char::from_parts(text.as_bytes(), 1)
        }

        mod jamo_states {
            use super::*;

            /// Given Jamo and non-Jamo input, when the public check runs, then only syllable continuations compose.
            #[test]
            fn public_check_distinguishes_all_four_states() {
                for (previous, next, expected) in [
                    ("", "\u{1100}", HangulJamoState::HANGULJAMO_STATE_CHOSEONG),
                    ("\u{1100}", "\u{1161}", HangulJamoState::HANGULJAMO_STATE_COMPOSABLE),
                    ("a", "\u{1161}", HangulJamoState::HANGULJAMO_STATE_NOT_COMPOSABLE),
                    ("\u{1100}", "a", HangulJamoState::HANGULJAMO_STATE_NOT_HANGULJAMO),
                ] {
                    assert!(hanguljamo_check_state(&character(previous), &character(next)) == expected);
                }
            }
        }

        #[test]
        fn flags_pair_once_and_skin_tones_follow_the_emoji_that_take_them() {
            let letter_a = character("\u{1f1e6}");
            let letter_b = character("\u{1f1e7}");
            assert!(should_combine(&letter_a, &letter_b));
            assert!(!should_combine(&character("\u{1f1e6}\u{1f1e7}"), &letter_b));

            let skin_tone = character("\u{1f3fd}");
            assert!(should_combine(&skin_tone, &character("\u{1f44b}")));
            assert!(should_combine(&skin_tone, &character("\u{1f9df}")));
            assert!(!should_combine(&skin_tone, &character("\u{1f600}")));
            assert!(!should_combine(&character("\u{1f44b}"), &skin_tone));
            // Bytes that do not decode never combine.
            assert!(!should_combine(&Utf8Char::from_parts(b"\xff", 1), &letter_b));
        }

        #[test]
        fn hand_symbols_combine_with_every_skin_tone_but_other_symbols_do_not() {
            for tone in 0x1f3fb..=0x1f3ff {
                let modifier = character(
                    &char::from_u32(tone)
                        .unwrap()
                        .to_string(),
                );
                for base in [0x261d, 0x26f9, 0x270a, 0x270b, 0x270c, 0x270d] {
                    let symbol = character(
                        &char::from_u32(base)
                            .unwrap()
                            .to_string(),
                    );
                    assert!(should_combine(&modifier, &symbol), "U+{base:04X} + U+{tone:04X}");
                    assert!(!should_combine(&symbol, &modifier), "skin-tone matching is directional");
                }
                assert!(!should_combine(&modifier, &character("\u{270e}")), "U+270E + U+{tone:04X}");
            }
        }

        #[test]
        fn jamo_compose_initial_vowel_final() {
            let initial = character("\u{1100}");
            let vowel = character("\u{1161}");
            let last = character("\u{11a8}");
            let state = |previous: &Utf8Char, next: &Utf8Char| jamo_state(previous, next);
            assert!(state(&Utf8Char::EMPTY, &initial) == HangulJamoState::HANGULJAMO_STATE_CHOSEONG);
            assert!(state(&initial, &vowel) == HangulJamoState::HANGULJAMO_STATE_COMPOSABLE);
            assert!(
                state(&character("\u{1100}\u{1161}"), &last) == HangulJamoState::HANGULJAMO_STATE_COMPOSABLE
            );
            assert!(state(&initial, &last) == HangulJamoState::HANGULJAMO_STATE_NOT_COMPOSABLE);
            assert!(state(&character("a"), &vowel) == HangulJamoState::HANGULJAMO_STATE_NOT_COMPOSABLE);
            assert!(state(&initial, &character("a")) == HangulJamoState::HANGULJAMO_STATE_NOT_HANGULJAMO);
            // Extended blocks and fillers classify like their base letters.
            assert!(
                state(&character("\u{a960}"), &character("\u{d7b0}"))
                    == HangulJamoState::HANGULJAMO_STATE_COMPOSABLE
            );
            assert!(
                state(&character("\u{115f}"), &character("\u{1160}"))
                    == HangulJamoState::HANGULJAMO_STATE_COMPOSABLE
            );
        }
    }

    mod flush_state {
        use super::super::{FlushState, intersect_columns, mem};
        use crate::kernel::geometry::Point;

        #[test]
        fn empty_collected_lines_do_not_query_visibility() {
            use crate::emulator::screen::Screen;
            use crate::emulator::screen_write::WriterScreen;
            use crate::emulator::test_support::input::PaneFixture;
            use crate::emulator::writer_dispatch_state::WriterDispatchState;

            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mut screen = Screen::default();
            screen.init(
                core.ui_borrow()
                    .screen_resources(),
                20,
                5,
                0,
            );
            screen.reset_write_lines();
            let mut screen = WriterScreen::from(&mut screen);
            let mut dispatch = WriterDispatchState::for_pane(fixture.pane());
            let mut flush = FlushState::default();
            core.mux_borrow()
                .with_registry_mut(|_| {
                    for row in 0..5 {
                        assert_eq!(
                            core.ui_borrow()
                                .with_writer(|borrow| flush.flush_line(borrow, &mut screen, &mut dispatch, row)),
                            0
                        );
                    }
                });
        }

        mod collected_scroll {
            use super::super::super::{CollectedScroll, Screen};
            use crate::emulator::test_support::screen_write::ScreenOptions;

            mod scroll_limits {
                use super::*;

                /// Given a scroll region, when a collected scroll is limited, then it cannot exceed the inclusive rows.
                #[test]
                fn collected_scroll_uses_the_screens_region() {
                    // Given
                    let options = ScreenOptions::install();
                    let mut screen = Screen::default();
                    screen.init(
                        options
                            .core()
                            .ui_borrow()
                            .screen_resources(),
                        8,
                        5,
                        0,
                    );
                    screen.set_scroll_region(1, 3);
                    let mut scroll = CollectedScroll::default();
                    scroll.add(7);

                    // When
                    scroll.limit(&screen);

                    // Then
                    assert_eq!(scroll.lines(), 3, "scroll exceeded the region");
                    assert_eq!(screen.scroll_region_rows(), 3, "inclusive region height changed");
                    screen.free();
                }
            }
        }

        mod collected_columns {
            use super::*;
            use crate::emulator::test_support::input::PaneFixture;

            /// Given half-open spans, when clipped at signed pane offsets, then only collected columns survive.
            #[test]
            fn intersections_preserve_boundaries_and_signed_offsets() {
                // Given
                for (item, visible, pane_x, expected) in [
                    (2..8, 0..10, 0, Some(2..8)),
                    (2..8, 4..6, 0, Some(4..6)),
                    (2..8, 0..5, 0, Some(2..5)),
                    (2..8, 5..10, 0, Some(5..8)),
                    (0..6, 0..20, -2, Some(2..6)),
                    (0..6, 0..20, 18, Some(0..2)),
                    (2..8, 0..2, 0, None),
                    (2..8, 8..10, 0, None),
                    (2..8, 4..4, 0, None),
                    (4..4, 0..10, 0, None),
                    (0..6, 0..20, -6, None),
                    (0..6, 0..20, 20, None),
                ] {
                    // When / Then
                    assert_eq!(intersect_columns(item, visible, pane_x), expected, "pane x={pane_x}");
                }
            }

            /// Given a collected run, when flushed at a pane offset, then clipping preserves its visible bytes.
            #[test]
            fn pane_offsets_clip_runs_without_a_missing_cursor_column() {
                // Given
                for (x, expected) in
                    // A pane crossing the window edge is obscured, so its run is redrawn as a line (attributes
                    // reset before the cursor moves) rather than written as cells.
                    [(0, b"S1;C1;1;Z012345".as_slice()), (-2, b"S1;ZC1;1;2345"), (18, b"S1;ZC1;19;01")]
                {
                    let runtime = crate::runtime::build_current_thread().unwrap();
                    let _entered = runtime.enter();
                    let fixture = PaneFixture::new(1);
                    fixture
                        .core()
                        .mux_borrow()
                        .with_registry_mut(|registry| {
                            registry
                                .pane_mut(fixture.pane())
                                .unwrap()
                                .set_position(Point {
                                    x,
                                    y: 0,
                                });
                        });

                    // When
                    fixture.parse(b"012345");

                    // Then
                    assert_eq!(fixture.tty_bytes(0), expected, "pane x={x}");
                }
            }

            /// Given a collected run outside the window rows, when flushed, then no terminal bytes are emitted.
            #[test]
            fn rows_outside_the_window_emit_nothing() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(1);
                fixture
                    .core()
                    .mux_borrow()
                    .with_registry_mut(|registry| {
                        registry
                            .pane_mut(fixture.pane())
                            .unwrap()
                            .set_position(Point {
                                x: 0,
                                y: 5,
                            });
                    });

                // When
                fixture.parse(b"hidden");

                // Then
                assert!(
                    fixture
                        .tty_bytes(0)
                        .is_empty(),
                    "hidden row emitted terminal bytes"
                );
            }
        }

        mod emission {
            use super::*;

            /// Given emitted bytes, when the next command is buffered, then its allocation is reused.
            #[test]
            fn emission_buffer_keeps_its_allocation_across_commands() {
                // Given
                let mut state = FlushState::default();
                let mut buffer = mem::take(&mut state.emission);
                buffer.extend_from_slice(b"first command");
                let pointer = buffer.as_ptr();
                let capacity = buffer.capacity();
                buffer.clear();
                state.emission = buffer;
                // When
                let mut buffer = mem::take(&mut state.emission);
                assert!(buffer.is_empty(), "reused emission contains bytes");
                buffer.extend_from_slice(b"next");
                // Then
                assert_eq!(buffer.as_ptr(), pointer, "emission allocation changed");
                assert_eq!(buffer.capacity(), capacity, "emission capacity changed");
            }
        }
    }

    use super::*;
    use crate::emulator::test_support::screen_write::ScreenOptions;

    mod border_lines {
        use super::*;
        use crate::emulator::test_support::screen_write::{render, row_bytes};

        /// Given all box styles and end joins, when a horizontal line is drawn, then its junction bytes stay fixed.
        #[test]
        fn all_horizontal_styles_preserve_end_joins() {
            // Given
            let styles = [
                (BoxLines::BOX_LINES_DEFAULT, ["t", "q", "u"], true),
                (BoxLines::BOX_LINES_SINGLE, ["t", "q", "u"], true),
                (BoxLines::BOX_LINES_SIMPLE, ["+", "-", "+"], false),
                (BoxLines::BOX_LINES_DOUBLE, ["╠", "═", "╣"], false),
                (BoxLines::BOX_LINES_HEAVY, ["┣", "━", "┫"], false),
                (BoxLines::BOX_LINES_ROUNDED, ["├", "─", "┤"], false),
                (BoxLines::BOX_LINES_PADDED, [" ", " ", " "], false),
            ];
            for (lines, glyphs, charset) in styles {
                for (left, right) in [(false, false), (true, false), (false, true), (true, true)] {
                    // When
                    let rows = render(3, 1, |writer| writer.hline(3, left, right, lines, None));
                    // Then
                    let expected = [glyphs[usize::from(!left)], glyphs[1], glyphs[if right { 2 } else { 1 }]];
                    for (cell, glyph) in rows[0]
                        .iter()
                        .zip(expected)
                    {
                        assert_eq!(
                            cell.character
                                .as_bytes(),
                            glyph.as_bytes(),
                            "style {lines:?}"
                        );
                        assert_eq!(
                            cell.attributes
                                .contains(CellAttributes::CHARSET),
                            charset
                        );
                    }
                }
            }
        }

        /// Given a styled line at an offset, when drawn with tees, then its cells and cursor are preserved.
        #[test]
        fn horizontal_lines_keep_style_and_restore_the_cursor() {
            // Given
            let template = Cell {
                attributes: CellAttributes::BRIGHT,
                foreground: Colour::Palette(2),
                ..Cell::default()
            };
            for width in [2, 5] {
                for (left, right) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    for lines in [BoxLines::BOX_LINES_DEFAULT, BoxLines::BOX_LINES_SIMPLE] {
                        let rows = render(10, 3, |writer| {
                            writer.cursor_move(Some(2), Some(1), false);

                            // When
                            writer.hline(width, left != 0, right != 0, lines, Some(&template));

                            // Then
                            assert_eq!(
                                writer
                                    .screen()
                                    .cursor(),
                                Point {
                                    x: 2,
                                    y: 1
                                }
                            );
                        });
                        let charset = lines == BoxLines::BOX_LINES_DEFAULT;
                        let mut expected = vec![if charset { b'q' } else { b'-' }; width as usize];
                        if left != 0 {
                            expected[0] = if charset { b't' } else { b'+' };
                        }
                        if right != 0 {
                            expected[width as usize - 1] = if charset { b'u' } else { b'+' };
                        }
                        assert_eq!(row_bytes(&rows[1][2..2 + width as usize]), expected);
                        for cell in &rows[1][2..2 + width as usize] {
                            assert_eq!(cell.foreground, template.foreground);
                            assert!(
                                cell.attributes
                                    .contains(CellAttributes::BRIGHT)
                            );
                            assert_eq!(
                                cell.attributes
                                    .contains(CellAttributes::CHARSET),
                                charset
                            );
                        }
                        assert_eq!(row_bytes(&rows[0]), b"");
                        assert_eq!(row_bytes(&rows[2]), b"");
                    }
                }
            }
        }

        /// Given a styled vertical line, when drawn with either tee, then only its column changes.
        #[test]
        fn vertical_lines_keep_style_and_restore_the_cursor() {
            // Given
            let template = Cell {
                attributes: CellAttributes::BRIGHT,
                foreground: Colour::Palette(2),
                ..Cell::default()
            };
            for height in [2, 4] {
                for (top, bottom) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let rows = render(6, 6, |writer| {
                        writer.cursor_move(Some(2), Some(1), false);

                        // When
                        writer.vline(height, top != 0, bottom != 0, Some(&template));

                        // Then
                        assert_eq!(
                            writer
                                .screen()
                                .cursor(),
                            Point {
                                x: 2,
                                y: 1
                            }
                        );
                    });
                    for y in 0..height as usize {
                        let expected = if y == 0 && top != 0 {
                            b'w'
                        } else if y == height as usize - 1 && bottom != 0 {
                            b'v'
                        } else {
                            b'x'
                        };
                        let cell = &rows[y + 1][2];
                        assert_eq!(
                            cell.character
                                .as_bytes(),
                            &[expected]
                        );
                        assert_eq!(cell.foreground, template.foreground);
                        assert!(
                            cell.attributes
                                .contains(CellAttributes::BRIGHT | CellAttributes::CHARSET)
                        );
                        assert_eq!(row_bytes(&rows[y + 1][..2]), b"");
                        assert_eq!(row_bytes(&rows[y + 1][3..]), b"");
                    }
                    assert_eq!(row_bytes(&rows[0]), b"");
                    assert_eq!(row_bytes(&rows[height as usize + 1]), b"");
                }
            }
        }
    }

    mod boxes {
        use super::*;
        use crate::emulator::test_support::screen_write::{render_with_core, row_bytes};
        use crate::format::FormatDrawInputs;
        use crate::format::box_drawing::BoxDrawing;
        use std::ffi::CStr;

        #[test]
        fn a_title_wider_than_a_narrow_box_lands_where_c_puts_it() {
            // A box narrower than 4 hands `format_draw` an available width of
            // `width - 4`, which wraps to UINT_MAX in C. The title then starts two
            // columns in and runs past the box, and a right-aligned title wraps its
            // column to the left of the box. Debug builds used to panic here.
            let draw = |title: &'static CStr| {
                let rows = render_with_core(20, 4, |core, writer| {
                    writer.cursor_move(Some(8), Some(0), false);
                    BoxDrawing::draw_box(
                        &FormatDrawInputs {
                            style_links: core
                                .format_borrow()
                                .style_links(),
                            screen_resources: core
                                .ui_borrow()
                                .screen_resources(),
                        },
                        writer,
                        3,
                        3,
                        BoxLines::BOX_LINES_DEFAULT,
                        None,
                        Some(title.to_bytes()),
                    );
                });
                rows[0].clone()
            };
            let default_aligned = draw(c"pop");
            assert_eq!(row_bytes(&default_aligned[10..13]), b"pop");
            let right_aligned = draw(c"#[align=right]pop");
            assert_eq!(row_bytes(&right_aligned[6..9]), b"pop");
        }

        /// Given each border style and a minimum-sized box, when drawn, then corners, sides and style match.
        #[test]
        fn all_border_styles_keep_the_interior_and_cursor() {
            // Given
            let template = Cell {
                attributes: CellAttributes::BRIGHT,
                foreground: Colour::Palette(2),
                ..Cell::default()
            };
            let cases = [
                (BoxLines::BOX_LINES_DEFAULT, ["l", "q", "k", "x", "m", "j"]),
                (BoxLines::BOX_LINES_SINGLE, ["l", "q", "k", "x", "m", "j"]),
                (BoxLines::BOX_LINES_SIMPLE, ["+", "-", "+", "|", "+", "+"]),
                (BoxLines::BOX_LINES_DOUBLE, ["╔", "═", "╗", "║", "╚", "╝"]),
                (BoxLines::BOX_LINES_HEAVY, ["┏", "━", "┓", "┃", "┗", "┛"]),
                (BoxLines::BOX_LINES_ROUNDED, ["╭", "─", "╮", "│", "╰", "╯"]),
                (BoxLines::BOX_LINES_PADDED, [" ", " ", " ", " ", " ", " "]),
            ];
            for (lines, glyphs) in cases {
                for (width, height) in [(2, 2), (6, 4)] {
                    let rows = render_with_core(10, 6, |core, writer| {
                        writer.cursor_move(Some(2), Some(1), false);

                        // When
                        BoxDrawing::draw_box(
                            &FormatDrawInputs {
                                style_links: core
                                    .format_borrow()
                                    .style_links(),
                                screen_resources: core
                                    .ui_borrow()
                                    .screen_resources(),
                            },
                            writer,
                            width,
                            height,
                            lines,
                            Some(&template),
                            None,
                        );

                        // Then
                        assert_eq!(
                            writer
                                .screen()
                                .cursor(),
                            Point {
                                x: 2,
                                y: 1
                            }
                        );
                    });
                    for y in 0..height as usize {
                        for x in 0..width as usize {
                            let glyph = match (x, y) {
                                (0, 0) => glyphs[0],
                                (x, 0) if x == width as usize - 1 => glyphs[2],
                                (_, 0) => glyphs[1],
                                (0, y) if y == height as usize - 1 => glyphs[4],
                                (x, y) if x == width as usize - 1 && y == height as usize - 1 => glyphs[5],
                                (_, y) if y == height as usize - 1 => glyphs[1],
                                (0, _) => glyphs[3],
                                (x, _) if x == width as usize - 1 => glyphs[3],
                                _ => {
                                    assert_eq!(rows[y + 1][x + 2], GRID_DEFAULT_CELL);
                                    continue;
                                }
                            };
                            let cell = &rows[y + 1][x + 2];
                            assert_eq!(
                                cell.character
                                    .as_bytes(),
                                glyph.as_bytes()
                            );
                            assert_eq!(cell.foreground, template.foreground);
                            assert!(
                                cell.attributes
                                    .contains(CellAttributes::BRIGHT)
                            );
                            assert!(
                                cell.flags
                                    .contains(CellFlags::NO_PALETTE)
                            );
                            let charset =
                                matches!(lines, BoxLines::BOX_LINES_DEFAULT | BoxLines::BOX_LINES_SINGLE);
                            assert_eq!(
                                cell.attributes
                                    .contains(CellAttributes::CHARSET),
                                charset
                            );
                        }
                    }
                }
            }
        }
    }

    mod screen_access {
        use super::*;
        use crate::emulator::test_support::input::PaneFixture;

        /// Given a borrowed screen, when its cursor is changed through the writer, then writing uses that screen.
        #[test]
        fn borrowed_screen_changes_survive_finish() {
            // Given
            let options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(
                options
                    .core()
                    .ui_borrow()
                    .screen_resources(),
                8,
                2,
                0,
            );
            options
                .core()
                .ui_borrow()
                .with_writer(|borrow| {
                    let mut writer = ScreenWriter::start(borrow, &mut screen);

                    // When
                    writer
                        .screen_mut()
                        .set_cursor_x(2);
                    writer.put_char(&GRID_DEFAULT_CELL, b'B');
                    assert_eq!(
                        writer
                            .screen()
                            .cursor_x(),
                        3,
                        "writer did not use the changed cursor"
                    );
                    writer.finish();
                });

            // Then
            assert_eq!(screen.cursor_x(), 3, "finish lost the cursor change");
            let cell = screen
                .grid()
                .view_cell(2, 0);
            assert_eq!(
                cell.character
                    .as_bytes(),
                b"B",
                "write used another screen"
            );
            screen.free();
        }

        /// Given a moved pane screen, when changed through the writer, then finish restores those changes.
        #[test]
        fn moved_screen_changes_return_to_the_pane() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            core.ui_borrow()
                .with_pane_writer(fixture.pane(), |borrow| {
                    let mut writer = ScreenWriter::start_moved(borrow, fixture.pane());

                    // When
                    writer
                        .screen_mut()
                        .set_cursor_x(2);
                    writer.put_char(&GRID_DEFAULT_CELL, b'M');
                    assert_eq!(
                        writer
                            .screen()
                            .cursor_x(),
                        3,
                        "moved writer did not use the changed cursor"
                    );
                    writer.finish();
                });

            // Then
            core.mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    let pane = screens
                        .get(fixture.pane())
                        .unwrap();
                    let screen = pane.base();
                    assert_eq!(screen.cursor_x(), 3, "restored screen lost the cursor change");
                    let cell = screen
                        .grid()
                        .view_cell(2, 0);
                    assert_eq!(
                        cell.character
                            .as_bytes(),
                        b"M",
                        "pane lost the write"
                    );
                });
        }
    }

    mod pane_boundaries {
        use super::*;
        use crate::emulator::pane_screens::ScreenFlags;
        use crate::emulator::test_support::input::PaneFixture;
        use crate::kernel::client_flags::ClientFlags;
        use crate::tty::test_support::tty_bytes;

        /// A redraw raised during writing must suppress that batch's later collected output.
        #[test]
        fn redraw_is_visible_before_the_same_writer_finishes() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let key = fixture.pane();
            core.ui_borrow()
                .with_pane_writer(key, |borrow| {
                    let mut writer = ScreenWriter::start_moved(borrow, key);
                    let mut cell = GRID_DEFAULT_CELL;
                    cell.character = Utf8Char::from_byte(b'A');
                    writer.collect_add(&cell);
                    writer.released(|| {
                        assert!(
                            !mux.screens()
                                .drawing_suppressed(key)
                        );
                        mux.screens()
                            .mark_redraw(key);
                        assert!(
                            mux.screens()
                                .drawing_suppressed(key)
                        );
                        assert!(
                            mux.screens()
                                .pane_redraw_pending(key)
                        );
                    });
                    writer.finish();
                });
            assert!(
                fixture
                    .tty_bytes(0)
                    .is_empty()
            );
            mux.screens()
                .with_pane(key, |screens| {
                    assert_eq!(
                        screens
                            .base()
                            .grid()
                            .view_cell(0, 0)
                            .character
                            .as_bytes(),
                        b"A"
                    );
                })
                .unwrap();
        }

        /// DROP suppresses emission, not screen mutation, and clearing it admits subsequent output.
        #[test]
        fn dropped_output_updates_the_grid_without_requesting_redraw() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(2);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let key = fixture.pane();
            mux.screens()
                .insert_flags(key, ScreenFlags::DROP);
            assert!(
                mux.screens()
                    .drawing_suppressed(key)
            );
            assert!(
                !mux.screens()
                    .pane_redraw_pending(key)
            );
            fixture.parse(b"A");
            for index in 0..2 {
                assert!(
                    fixture
                        .tty_bytes(index)
                        .is_empty()
                );
            }
            mux.screens()
                .with_pane(key, |screens| {
                    assert_eq!(
                        screens
                            .base()
                            .grid()
                            .view_cell(0, 0)
                            .character
                            .as_bytes(),
                        b"A"
                    );
                })
                .unwrap();
            mux.screens()
                .remove_flags(key, ScreenFlags::DROP);
            fixture.parse(b"B");
            for index in 0..2 {
                assert!(
                    fixture
                        .tty_bytes(index)
                        .contains(&b'B')
                );
            }
        }

        /// Taking/clearing theme change is idempotent and does not consume style or redraw state.
        #[test]
        fn theme_change_take_and_clear_preserve_other_dirty_state() {
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let key = fixture.pane();
            let id = core
                .mux_borrow()
                .with_registry(|registry| {
                    registry
                        .pane(key)
                        .unwrap()
                        .id()
                });
            let screens = core
                .mux_borrow()
                .screens();
            screens.mark_redraw(key);
            screens.mark_style_changed(key, true);
            screens.mark_style_changed(key, false);
            assert!(
                screens
                    .flags(key)
                    .contains(ScreenFlags::THEMECHANGED)
            );
            assert_eq!(screens.take_theme_changed(key, id), Some(id));
            assert_eq!(screens.take_theme_changed(key, id), Some(id));
            let flags = screens.flags(key);
            assert!(!flags.contains(ScreenFlags::THEMECHANGED));
            assert!(flags.contains(ScreenFlags::STYLECHANGED | ScreenFlags::REDRAW));
            screens.mark_style_changed(key, true);
            assert_eq!(screens.take_theme_changed(key, id), Some(id));
            assert!(
                !screens
                    .flags(key)
                    .contains(ScreenFlags::THEMECHANGED)
            );
        }

        /// Given two attached clients, when a pane needs redraw, then neither receives incremental output.
        #[test]
        fn pane_redraw_stops_dispatch_at_first_client() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            {
                // Given
                let fixture = PaneFixture::new(2);
                let core = fixture.core();
                core.mux_borrow()
                    .screens()
                    .mark_redraw(fixture.pane());

                // When
                fixture.parse(b"A");

                // Then
                for index in 0..2 {
                    assert!(
                        fixture
                            .tty_bytes(index)
                            .is_empty(),
                        "client {index} received incremental output"
                    );
                }
                core.mux_borrow()
                    .with_registry_and_screens(|registry, screens| {
                        let pane = registry
                            .pane(fixture.pane())
                            .unwrap();
                        let cell = screens
                            .get(fixture.pane())
                            .unwrap()
                            .base()
                            .grid()
                            .view_cell(0, 0);
                        assert_eq!(
                            cell.character
                                .as_bytes(),
                            b"A",
                            "redraw discarded the screen update"
                        );
                        assert!(
                            screens
                                .get(pane.model_key())
                                .unwrap()
                                .flags()
                                .contains(ScreenFlags::REDRAW),
                            "redraw flag was cleared"
                        );
                    });
            }
            {
                // Given: a client awaiting full redraw is skipped before the pane callback runs.
                let fixture = PaneFixture::new(2);
                let core = fixture.core();
                let client_keys = core
                    .client_borrow()
                    .with_clients(|clients| clients.client_keys());
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client_keys[0])
                            .unwrap()
                            .request_redraw_of(ClientFlags::REDRAW_WINDOW);
                    });

                // When
                fixture.parse(b"A");

                // Then
                assert!(tty_bytes(core, client_keys[0]).is_empty(), "redraw client was not skipped");
                assert!(tty_bytes(core, client_keys[1]).contains(&b'A'), "other client did not receive A");
            }
        }

        /// Given a cursor-dependent style, when a run flushes, then expansion sees its start cursor.
        #[test]
        fn style_format_sees_cursor_at_flush_start() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let mux = core.mux_borrow();
            mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(fixture.pane())
                    .unwrap();
                pane.options_mut()
                    .set_string(b"window-style", b"fg=#{?#{==:#{cursor_x},1},colour2,colour1}", false);
                mux.screens()
                    .mark_style_changed(pane.model_key(), false);
            });

            // When
            fixture.parse(b"A");

            // Then
            mux.screens()
                .with_pane(fixture.pane(), |screens| {
                    assert_eq!(
                        screens
                            .cached_window_cell(false)
                            .0
                            .foreground,
                        Colour::Palette(1),
                        "style did not see the run's start"
                    );
                });
            mux.with_registry_and_screens(|_, screens| {
                let pane = screens
                    .get(fixture.pane())
                    .unwrap();
                assert_eq!(
                    pane.base()
                        .cursor_x(),
                    1,
                    "flush did not restore the final cursor"
                );
            });
        }
    }

    mod cells {
        use super::*;

        /// Given an empty screen, when a padding cell is written, then neither cursor nor grid changes.
        #[test]
        fn padding_cells_do_not_advance_the_cursor() {
            // Given
            let _options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(
                _options
                    .core()
                    .ui_borrow()
                    .screen_resources(),
                4,
                2,
                0,
            );
            _options
                .core()
                .ui_borrow()
                .with_writer(|borrow| {
                    let mut writer = ScreenWriter::resume(borrow, &mut screen, WriterState::default());
                    let mut cell = GRID_DEFAULT_CELL;
                    cell.flags
                        .insert(CellFlags::PADDING);
                    // When
                    writer.write_cell(&cell);
                    // Then
                    assert_eq!(
                        writer
                            .screen()
                            .cursor(),
                        Point::default(),
                        "padding moved the cursor"
                    );
                    assert_eq!(
                        writer
                            .screen
                            .grid()
                            .view_cell(0, 0),
                        GRID_DEFAULT_CELL,
                        "padding changed the grid"
                    );
                });
        }
    }

    mod cursor {
        use super::*;

        /// Given a screen with a cursor, when moving past its bounds or keeping an axis, then only requested axes change.
        #[test]
        fn cursor_clamps_and_keeps_unrequested_axes() {
            // Given
            let options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(
                options
                    .core()
                    .ui_borrow()
                    .screen_resources(),
                8,
                6,
                0,
            );
            options
                .core()
                .ui_borrow()
                .with_writer(|borrow| {
                    let mut writer = ScreenWriter::start(borrow, &mut screen);

                    // When / Then
                    writer.cursor_move(Some(20), Some(20), false);
                    assert_eq!(
                        writer
                            .screen()
                            .cursor(),
                        Point {
                            x: 7,
                            y: 5
                        },
                        "cursor escaped the screen"
                    );
                    writer.cursor_move(None, Some(2), false);
                    assert_eq!(
                        writer
                            .screen()
                            .cursor(),
                        Point {
                            x: 7,
                            y: 2
                        },
                        "kept column changed"
                    );
                    writer.carriage_return();
                    assert_eq!(
                        writer
                            .screen()
                            .cursor(),
                        Point {
                            x: 0,
                            y: 2
                        },
                        "carriage return changed the row"
                    );
                    writer.finish();
                });
        }

        /// Given origin mode and a limited region, when moving beyond it, then the cursor stops at its bottom.
        #[test]
        fn origin_motion_clamps_to_the_scroll_region() {
            // Given
            let _options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(
                _options
                    .core()
                    .ui_borrow()
                    .screen_resources(),
                8,
                6,
                0,
            );
            screen.set_scroll_region(2, 4);
            screen.insert_mode(ScreenMode::ORIGIN);
            _options
                .core()
                .ui_borrow()
                .with_writer(|borrow| {
                    let mut writer = ScreenWriter::resume(borrow, &mut screen, WriterState::default());
                    // When
                    writer.cursor_move(Some(20), Some(20), true);
                    // Then
                    assert_eq!(
                        writer
                            .screen()
                            .cursor(),
                        Point {
                            x: 7,
                            y: 4
                        },
                        "origin bounds changed"
                    );
                });
        }
    }

    mod editing {
        use super::*;

        /// Given a wrap-pending cursor, when editing characters, then the grid and cursor stay untouched.
        #[test]
        fn edits_at_the_wrap_column_are_ignored() {
            // Given
            let _options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(
                _options
                    .core()
                    .ui_borrow()
                    .screen_resources(),
                4,
                2,
                0,
            );
            screen.set_cursor_x(4);
            _options
                .core()
                .ui_borrow()
                .with_writer(|borrow| {
                    let mut writer = ScreenWriter::resume(borrow, &mut screen, WriterState::default());
                    // When
                    writer.insert_character(9, Colour::Default);
                    writer.delete_character(9, Colour::Default);
                    writer.clear_character(9, Colour::Default);
                    // Then
                    assert_eq!(
                        writer
                            .screen
                            .cursor_x(),
                        4,
                        "editing changed the wrap-pending cursor"
                    );
                    assert_eq!(
                        writer
                            .screen
                            .grid()
                            .view_cell(0, 0),
                        GRID_DEFAULT_CELL,
                        "editing changed the line"
                    );
                });
        }

        /// Given text and a shell mark, when clearing its line, then the text goes but the mark remains.
        #[test]
        fn line_clear_preserves_shell_marks() {
            // Given
            let _options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(
                _options
                    .core()
                    .ui_borrow()
                    .screen_resources(),
                4,
                2,
                0,
            );
            let mut cell = GRID_DEFAULT_CELL;
            cell.character = Utf8Char::from_byte(b'x');
            screen
                .grid_mut()
                .view_set_cell(0, 0, &cell);
            screen
                .grid_mut()
                .line_mut(0)
                .insert_flags(LineFlags::OSC133);
            _options
                .core()
                .ui_borrow()
                .with_writer(|borrow| {
                    let mut writer = ScreenWriter::resume(borrow, &mut screen, WriterState::default());
                    // When
                    writer.clear_line(Colour::Default);
                    // Then
                    assert_eq!(
                        writer
                            .screen
                            .grid()
                            .view_cell(0, 0),
                        GRID_DEFAULT_CELL,
                        "clear retained text"
                    );
                    assert!(
                        writer
                            .screen
                            .grid()
                            .line(0)
                            .flags()
                            .contains(LineFlags::OSC133),
                        "clear lost the shell mark"
                    );
                });
        }
    }

    mod preparation {
        use super::*;

        /// Given a detached screen, when preparing output, then its cursor and region are captured once.
        #[test]
        fn detached_output_captures_state_and_starts_sync_once() {
            // Given
            let _options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(
                _options
                    .core()
                    .ui_borrow()
                    .screen_resources(),
                8,
                6,
                0,
            );
            screen.set_cursor(Point {
                x: 3,
                y: 2,
            });
            screen.set_scroll_region(1, 4);
            _options
                .core()
                .ui_borrow()
                .with_writer(|borrow| {
                    let mut writer = ScreenWriter::resume(borrow, &mut screen, WriterState::default());
                    let mut context = DrawingContext::default();
                    assert_eq!(*context.defaults(), Cell::ZEROED, "empty context must keep C zeroed defaults");
                    // When
                    writer.init_tty_context(&mut context, true, true);
                    // Then
                    assert_eq!(
                        context.cursor(),
                        Point {
                            x: 3,
                            y: 2
                        },
                        "context lost the cursor"
                    );
                    assert_eq!(
                        (context.scroll_upper(), context.scroll_lower()),
                        (1, 4),
                        "context lost the region"
                    );
                    assert_eq!(*context.defaults(), GRID_DEFAULT_CELL, "writer defaults were not installed");
                    assert_eq!(context.flags(), DrawingFlags::SYNC, "first command was not synchronized");
                    writer.init_tty_context(&mut context, true, false);
                    assert!(
                        context
                            .flags()
                            .is_empty(),
                        "synchronization restarted"
                    );
                });
        }
    }

    mod copying {
        use super::*;

        /// Given a zero-height preview, when highlighting is disabled or enabled, then only the highlight advances.
        #[test]
        fn keep_axis_and_empty_preview_without_highlight_preserve_cursor() {
            // Given
            let _options = ScreenOptions::install();
            let ui = _options
                .core()
                .ui_borrow();
            let mut screen = Screen::default();
            let mut source = Screen::default();
            screen.init(ui.screen_resources(), 12, 4, 0);
            source.init(ui.screen_resources(), 12, 4, 0);
            source.remove_mode(ScreenMode::CURSOR);
            ui.with_writer(|borrow| {
                let mut writer = ScreenWriter::resume(borrow, &mut screen, WriterState::default());
                // When / Then
                writer.cursor_move(Some(5), Some(2), false);
                writer.cursor_move(None, Some(3), false);
                assert_eq!(
                    writer
                        .screen()
                        .cursor(),
                    Point {
                        x: 5,
                        y: 3
                    },
                    "kept axis changed"
                );
                writer.preview_rows(&source, 5, Some(0));
                assert_eq!(
                    writer
                        .screen()
                        .cursor(),
                    Point {
                        x: 5,
                        y: 3
                    },
                    "empty preview changed cursor"
                );
                source.insert_mode(ScreenMode::CURSOR);
                writer.preview_rows(&source, 5, Some(0));
                assert_eq!(
                    writer
                        .screen()
                        .cursor(),
                    Point {
                        x: 6,
                        y: 3
                    },
                    "highlight did not advance"
                );
                writer.finish();
            });
            source.free();
            screen.free();
        }
    }

    mod scrolling {
        use super::*;

        /// Given a limited region, when scrolling its bottom row, then only that region moves and flush keeps the cursor.
        #[test]
        fn region_scroll_preserves_outer_rows_and_flush_cursor() {
            // Given
            let options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(
                options
                    .core()
                    .ui_borrow()
                    .screen_resources(),
                4,
                4,
                8,
            );
            options
                .core()
                .ui_borrow()
                .with_writer(|borrow| {
                    let mut writer = ScreenWriter::start(borrow, &mut screen);
                    for (y, byte) in b"ABCD"
                        .iter()
                        .enumerate()
                    {
                        writer.cursor_move(Some(0), Some(y as u32), false);
                        writer.put_char(&GRID_DEFAULT_CELL, *byte);
                    }
                    writer.scroll_region(1, 2);
                    writer.cursor_move(Some(2), Some(2), false);

                    // When
                    writer.linefeed(false, Colour::Default);
                    writer.finish();
                });

            // Then
            assert_eq!(screen.scroll_region(), (1, 2), "scroll region changed");
            assert_eq!(
                screen.cursor(),
                Point {
                    x: 2,
                    y: 2
                },
                "flush changed the cursor"
            );
            assert_eq!(
                screen
                    .grid()
                    .history_size(),
                1,
                "scrolled region row did not enter history"
            );
            assert_eq!(
                screen
                    .grid()
                    .cell(0, 0)
                    .character
                    .first_byte(),
                b'B',
                "history lost the region's top row"
            );
            for (y, byte) in b"AC D"
                .iter()
                .enumerate()
            {
                assert_eq!(
                    screen
                        .grid()
                        .view_cell(0, y as u32)
                        .character
                        .first_byte(),
                    *byte,
                    "row {y}"
                );
            }
            assert!(
                screen
                    .write_list()
                    .iter()
                    .all(|line| line
                        .items()
                        .is_empty()),
                "flush left pending items"
            );
            screen.free();
        }

        /// Given a zero-size screen, when scrolling and clearing, then there are no rows and no cursor movement.
        #[test]
        fn empty_screen_has_no_scroll_or_clear_rows() {
            // Given
            let _options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(
                _options
                    .core()
                    .ui_borrow()
                    .screen_resources(),
                0,
                0,
                0,
            );
            _options
                .core()
                .ui_borrow()
                .with_writer(|borrow| {
                    let mut writer = ScreenWriter::resume(borrow, &mut screen, WriterState::default());
                    assert_eq!(
                        writer
                            .screen
                            .scroll_region_rows(),
                        0,
                        "empty region has rows"
                    );
                    // When
                    writer.scroll_up(9, Colour::Default);
                    writer.clear_end_of_screen(Colour::Default);
                    writer.clear_start_of_screen(Colour::Default);
                    writer.finish();
                });
            // Then
            assert_eq!(screen.cursor(), Point::default(), "empty screen cursor changed");
            screen.free();
        }
    }

    mod modes {
        use super::*;

        /// Given unrelated mode bits, when inserting and removing modes, then reset alone replaces the whole mode.
        #[test]
        fn mode_edits_preserve_bits_and_reset_replaces_them() {
            // Given
            let options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(
                options
                    .core()
                    .ui_borrow()
                    .screen_resources(),
                8,
                6,
                0,
            );
            options
                .core()
                .ui_borrow()
                .with_writer(|borrow| {
                    let mut writer = ScreenWriter::start(borrow, &mut screen);
                    let initial = writer
                        .screen()
                        .mode();

                    // When / Then
                    writer.mode_set(ScreenMode::ORIGIN | ScreenMode::INSERT);
                    assert_eq!(
                        writer
                            .screen()
                            .mode(),
                        initial | ScreenMode::ORIGIN | ScreenMode::INSERT
                    );
                    writer.mode_clear(ScreenMode::INSERT);
                    assert_eq!(
                        writer
                            .screen()
                            .mode(),
                        initial | ScreenMode::ORIGIN
                    );
                    writer.scroll_region(1, 4);
                    writer.cursor_move(Some(3), Some(2), false);
                    writer.reset(false);
                    assert_eq!(
                        writer
                            .screen()
                            .mode(),
                        ScreenMode::CURSOR | ScreenMode::WRAP
                    );
                    assert_eq!(
                        writer
                            .screen()
                            .scroll_region(),
                        (0, 5)
                    );
                    assert_eq!(
                        writer
                            .screen()
                            .cursor(),
                        Point::default()
                    );
                    writer.mode_set(ScreenMode::ORIGIN | ScreenMode::EXTENDED_KEY_MODES);
                    writer.reset(true);
                    assert_eq!(
                        writer
                            .screen()
                            .mode(),
                        ScreenMode::CURSOR | ScreenMode::WRAP | ScreenMode::EXTENDED_KEYS
                    );
                    writer.finish();
                });
        }
    }
}
