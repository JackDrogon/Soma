//! Styled format drawing, segment composition and mouse ranges.
//! Ports the drawing stages of tmux's `format-draw.c`; column measurement and trimming live in `width`.

use std::array;
use std::rc::Rc;

use bstr::BString;
use soma_emulator::hyperlinks::Hyperlinks;
use soma_emulator::screen::screen::Screen;
use soma_emulator::screen_resources::ScreenResources;
use soma_emulator::screen_write::screen_writer::ScreenWriter;
use soma_emulator::style_links::StyleHyperlinkStore;
use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};
use soma_kernel::colour::colour::Colour;
use soma_kernel::geometry::Point;
use soma_kernel::model_key::PaneKey;
use soma_kernel::style::{Align, DefaultType, List, RangeString, RangeType, Style, StyleRange};
use soma_kernel::style_line::StyleRanges;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::log_debug;
use soma_platform::text_diagnostics::Utf8CharExt;
use soma_text::c_string::c_string_bytes;
use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};
use soma_text::width::width_table::WidthTable;

use crate::format_borrow::FormatBorrow;
use crate::format_tree::FormatTree;
use crate::syntax::format_skip_bytes;

/// Concrete role-local resources for a styled draw, supplied at the drawing entry.
/// Screen policy is read for this call, while style links remain live through parsing and resolution.
pub struct FormatDrawInputs<'a> {
    /// Live `link=` URI registry used when resolving hyperlinks in style directives.
    pub style_links: &'a StyleHyperlinkStore,
    /// Shared character, width and hyperlink resources and key policy for temporary segment screens.
    pub screen_resources: ScreenResources,
}

/// Expands a remain-on-exit label with the pane screen released, then draws its owned bytes.
/// The caller retains the returned bytes until its writer has finished.
pub fn draw_exit(
    format: FormatBorrow<'_>,
    inputs: &FormatDrawInputs<'_>,
    pane: PaneKey,
    writer: &mut ScreenWriter<'_>,
    template: &[u8],
    width: u32,
) -> BString {
    let expanded =
        writer.released(|| FormatTree::expand_single(format, None, template, None, None, None, Some(pane)));
    format_draw(inputs, writer, &GRID_DEFAULT_CELL, width, &expanded, None, false);
    expanded
}

/// Per-draw list lifecycle, mirroring `format_draw()`'s -1, 0 and 1 list states.
#[derive(PartialEq, Eq)]
enum ListState {
    NotStarted,
    Active,
    Finished,
}

/// Fixed slot identity for the eight temporary screens in tmux's `format_draw()`.
/// Only the named constants are constructed; their order also indexes widths and log names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DrawSegment(u32);

impl DrawSegment {
    pub(super) const LEFT: Self = Self(0);
    pub(super) const CENTRE: Self = Self(1);
    pub(super) const RIGHT: Self = Self(2);
    pub(super) const ABSOLUTE_CENTRE: Self = Self(3);
    pub(super) const LIST: Self = Self(4);
    pub(super) const LIST_LEFT: Self = Self(5);
    pub(super) const LIST_RIGHT: Self = Self(6);
    pub(super) const AFTER: Self = Self(7);

    /// The segment's slot in the drawing screens, widths and log names.
    pub(super) const fn index(self) -> usize {
        self.0 as usize
    }
}

/// A pending or completed mouse span in one temporary drawing segment's columns.
/// Mirrors tmux's `struct format_range`; composition clips and translates completed spans.
struct FormatDrawRange {
    segment: DrawSegment,
    start: u32,
    end: u32,
    range_type: RangeType,
    range_argument: u32,
    range_string: RangeString,
}

/// Completed segment-local spans, retained in drawing order until composition publishes them.
type FormatDrawRanges = Vec<FormatDrawRange>;

/// Stable diagnostic names for the temporary screen slots; order matches `DrawSegment`.
const SEGMENT_NAMES: [&str; 8] =
    ["LEFT", "CENTRE", "RIGHT", "ABSOLUTE_CENTRE", "LIST", "LIST_LEFT", "LIST_RIGHT", "AFTER"];

/// Call-local style/list scan state, separate from the temporary screen and writer owners.
/// Contains no model or resource borrow; segment indices and alignment values select fixed slots.
struct FormatDrawState {
    current: DrawSegment,
    last: DrawSegment,
    /// Emitted cell widths for diagnostics, distinct from each scratch screen's cursor.
    width: [u32; 8],
    /// Alignment-to-segment mapping changes when the first list finishes.
    map: [DrawSegment; 5],
    focus_start: Option<u32>,
    focus_end: Option<u32>,
    list_state: ListState,
    fill: Option<Colour>,
    list_align: Align,
    current_default: Cell,
    base_default: Cell,
    style: Style,
    /// An open span is intentionally discarded at end of input, not implicitly completed.
    current_range: Option<FormatDrawRange>,
    ranges: FormatDrawRanges,
}

bitflags::bitflags! {
    /// Independent scan policies selected once at the drawing entry.
    struct ScanOptions: u8 {
        /// Retain mouse spans for publication after segment composition.
        const TRACK_RANGES = 1;
        /// Keep base foreground/background even when styles specify colours.
        const DEFAULT_COLOURS = 2;
    }
}

/// Immutable source and decoding policy for one `format_draw()` byte scan.
/// All references remain borrowed from the draw call; constructing this value does not allocate.
struct DrawScan<'a> {
    expanded: &'a [u8],
    widths: &'a WidthTable,
    hyperlinks: Option<&'a Hyperlinks>,
    options: ScanOptions,
}

impl FormatDrawRange {
    /// Port of `format_is_type()`: compares only the identity fields relevant to the range kind.
    fn matches_style(&self, style: &Style) -> bool {
        if self.range_type != style.range_type {
            return false;
        }
        match self.range_type {
            RangeType::None | RangeType::Left | RangeType::Right | RangeType::Control => true,
            RangeType::Pane | RangeType::Window | RangeType::Session => {
                self.range_argument == style.range_argument
            }
            RangeType::User => self.range_string == style.range_string,
        }
    }
}

/// Port of `format_update_ranges()`: clips one segment's spans to the copied interval,
/// removes invisible spans and translates survivors relative to the output origin without reordering.
fn format_update_ranges(
    ranges: &mut FormatDrawRanges,
    segment: DrawSegment,
    offset: u32,
    start: u32,
    width: u32,
) {
    let end = start + width;
    ranges.retain_mut(|range| {
        if range.segment != segment {
            return true;
        }
        if range.end <= start || range.start >= end {
            return false;
        }
        range.start = range
            .start
            .max(start);
        range.end = range
            .end
            .min(end);
        if range.start == range.end {
            return false;
        }
        range.start = range.start - start + offset;
        range.end = range.end - start + offset;
        true
    });
}

/// Composes segments while translating their mouse ranges into the same output coordinates.
struct FormatDrawOutput<'draw, 'screen> {
    writer: &'draw mut ScreenWriter<'screen>,
    origin: Point,
    available: u32,
    ranges: &'draw mut FormatDrawRanges,
}

impl FormatDrawOutput<'_, '_> {
    /// Port of `format_draw_put()`: copies source columns and translates matching mouse spans.
    /// `offset` is relative to the saved output cursor; `start` is relative to the source screen.
    fn put(&mut self, source: &mut Screen, segment: DrawSegment, offset: u32, start: u32, width: u32) {
        let origin = self.origin;
        self.writer
            .cursor_move(format_cursor_column(origin.x, offset), Some(origin.y), false);
        self.writer
            .fast_copy(source, start, 0, width, 1);
        format_update_ranges(self.ranges, segment, offset, start, width);
    }
    /// Port of `format_draw_put_list()`: keeps the focus visible while clipping a list.
    /// Marker screens consume space only on hidden sides; list spans track the remaining copied columns.
    fn put_list(
        &mut self,
        mut offset: u32,
        mut width: u32,
        list: &mut Screen,
        list_left: &mut Screen,
        list_right: &mut Screen,
        focus: (u32, u32),
    ) {
        let mut start;
        if width >= list.cursor_x() {
            self.put(list, DrawSegment::LIST, offset, 0, width);
            return;
        }
        let origin = self.origin;
        let (focus_start, focus_end) = focus;
        let focus_centre = focus_start + (focus_end - focus_start) / 2;
        if focus_centre < width / 2 {
            start = 0;
        } else {
            start = focus_centre - width / 2;
        }
        if start + width > list.cursor_x() {
            start = list.cursor_x() - width;
        }
        if start != 0 && width > list_left.cursor_x() {
            self.writer
                .cursor_move(format_cursor_column(origin.x, offset), Some(origin.y), false);
            self.writer
                .fast_copy(list_left, 0, 0, list_left.cursor_x(), 1);
            offset += list_left.cursor_x();
            start += list_left.cursor_x();
            width -= list_left.cursor_x();
        }
        if start + width < list.cursor_x() && width > list_right.cursor_x() {
            let right_part = width - list_right.cursor_x();
            let column_offset = offset + right_part;
            self.writer
                .cursor_move(format_cursor_column(origin.x, column_offset), Some(origin.y), false);
            self.writer
                .fast_copy(list_right, 0, 0, list_right.cursor_x(), 1);
            width -= list_right.cursor_x();
        }
        self.put(list, DrawSegment::LIST, offset, start, width);
    }
    /// Port of `format_draw_none()`: sacrifices centre, right, then left columns to fit.
    /// Copies left, right and relative centre before overlaying absolute-centre text and updating ranges.
    fn without_list(&mut self, screens: &mut [Screen; 8]) {
        let [left, centre, right, absolute_centre, ..] = screens;
        let available = self.available;
        let mut width_left = left.cursor_x();
        let mut width_centre = centre.cursor_x();
        let mut width_right = right.cursor_x();
        let mut width_absolute_centre = absolute_centre.cursor_x();
        while width_left + width_centre + width_right > available {
            if width_centre > 0 {
                width_centre -= 1;
            } else if width_right > 0 {
                width_right -= 1;
            } else {
                width_left -= 1;
            }
        }
        self.put(left, DrawSegment::LEFT, 0, 0, width_left);
        self.put(
            right,
            DrawSegment::RIGHT,
            available - width_right,
            right.cursor_x() - width_right,
            width_right,
        );
        self.put(
            centre,
            DrawSegment::CENTRE,
            width_left + (available - width_right - width_left) / 2 - width_centre / 2,
            centre.cursor_x() / 2 - width_centre / 2,
            width_centre,
        );
        if width_absolute_centre > available {
            width_absolute_centre = available;
        }
        self.put(
            absolute_centre,
            DrawSegment::ABSOLUTE_CENTRE,
            (available - width_absolute_centre) / 2,
            0,
            width_absolute_centre,
        );
    }
    /// Port of `format_draw_left()`: composes a left-aligned list, defaulting focus to its start.
    /// Trims centre/list/right/after/left in that order; an exhausted list joins `after` to the left
    /// screen with an explicitly finished writer before falling back to no-list composition.
    fn left(&mut self, screens: &mut [Screen; 8], focus: Option<(u32, u32)>) {
        let [left, centre, right, absolute_centre, list, list_left, list_right, after] = screens;
        let available = self.available;
        let mut width_left = left.cursor_x();
        let mut width_centre = centre.cursor_x();
        let mut width_right = right.cursor_x();
        let mut width_absolute_centre = absolute_centre.cursor_x();
        let mut width_list = list.cursor_x();
        let mut width_after = after.cursor_x();
        while width_left + width_centre + width_right + width_list + width_after > available {
            if width_centre > 0 {
                width_centre -= 1;
            } else if width_list > 0 {
                width_list -= 1;
            } else if width_right > 0 {
                width_right -= 1;
            } else if width_after > 0 {
                width_after -= 1;
            } else {
                width_left -= 1;
            }
        }
        if width_list == 0 {
            let mut writer = self
                .writer
                .start_scratch(&mut *left);
            writer.fast_copy(after, 0, 0, width_after, 1);
            writer.finish();
            drop(writer);
            self.without_list(screens);
            return;
        }
        self.put(left, DrawSegment::LEFT, 0, 0, width_left);
        self.put(
            right,
            DrawSegment::RIGHT,
            available - width_right,
            right.cursor_x() - width_right,
            width_right,
        );
        self.put(after, DrawSegment::AFTER, width_left + width_list, 0, width_after);
        let left_block = width_left + width_list + width_after;
        self.put(
            centre,
            DrawSegment::CENTRE,
            left_block + (available - width_right - left_block) / 2 - width_centre / 2,
            centre.cursor_x() / 2 - width_centre / 2,
            width_centre,
        );
        self.put_list(width_left, width_list, list, list_left, list_right, focus.unwrap_or((0, 0)));
        if width_absolute_centre > available {
            width_absolute_centre = available;
        }
        self.put(
            absolute_centre,
            DrawSegment::ABSOLUTE_CENTRE,
            (available - width_absolute_centre) / 2,
            0,
            width_absolute_centre,
        );
    }
    /// Port of `format_draw_centre()`: puts the list at the relative centre with centre text before it.
    /// Trims list/after/centre/right/left in order, defaults focus to the list midpoint and finishes
    /// the temporary merge writer before no-list fallback when no list columns remain.
    fn centre(&mut self, screens: &mut [Screen; 8], focus: Option<(u32, u32)>) {
        let [left, centre, right, absolute_centre, list, list_left, list_right, after] = screens;
        let available = self.available;
        let mut width_left = left.cursor_x();
        let mut width_centre = centre.cursor_x();
        let mut width_right = right.cursor_x();
        let mut width_absolute_centre = absolute_centre.cursor_x();
        let mut width_list = list.cursor_x();
        let mut width_after = after.cursor_x();
        while width_left + width_centre + width_right + width_list + width_after > available {
            if width_list > 0 {
                width_list -= 1;
            } else if width_after > 0 {
                width_after -= 1;
            } else if width_centre > 0 {
                width_centre -= 1;
            } else if width_right > 0 {
                width_right -= 1;
            } else {
                width_left -= 1;
            }
        }
        if width_list == 0 {
            let mut writer = self
                .writer
                .start_scratch(&mut *centre);
            writer.fast_copy(after, 0, 0, width_after, 1);
            writer.finish();
            drop(writer);
            self.without_list(screens);
            return;
        }
        self.put(left, DrawSegment::LEFT, 0, 0, width_left);
        self.put(
            right,
            DrawSegment::RIGHT,
            available - width_right,
            right.cursor_x() - width_right,
            width_right,
        );
        let middle = width_left + (available - width_right - width_left) / 2;
        // The centre block can start left of column 0. C stores that column as
        // u32; screen_write_cursormove then clamps the translated coordinate.
        let list_at = middle - width_list / 2;
        // A wide centre segment can start left of the box when the list takes the middle.
        let centre_at = list_at.wrapping_sub(width_centre);
        self.put(centre, DrawSegment::CENTRE, centre_at, 0, width_centre);
        self.put(after, DrawSegment::AFTER, list_at + width_list, 0, width_after);
        let focus_centre = list.cursor_x() / 2;
        self.put_list(
            list_at,
            width_list,
            list,
            list_left,
            list_right,
            focus.unwrap_or((focus_centre, focus_centre)),
        );
        if width_absolute_centre > available {
            width_absolute_centre = available;
        }
        self.put(
            absolute_centre,
            DrawSegment::ABSOLUTE_CENTRE,
            (available - width_absolute_centre) / 2,
            0,
            width_absolute_centre,
        );
    }
    /// Port of `format_draw_right()`: composes right text, list and after-text against the right edge.
    /// Trims centre/list/right/after/left in order and defaults focus to the list start; no-list
    /// fallback occurs only after the merge into the right screen has been explicitly finished.
    fn right(&mut self, screens: &mut [Screen; 8], focus: Option<(u32, u32)>) {
        let [left, centre, right, absolute_centre, list, list_left, list_right, after] = screens;
        let available = self.available;
        let mut width_left = left.cursor_x();
        let mut width_centre = centre.cursor_x();
        let mut width_right = right.cursor_x();
        let mut width_absolute_centre = absolute_centre.cursor_x();
        let mut width_list = list.cursor_x();
        let mut width_after = after.cursor_x();
        while width_left + width_centre + width_right + width_list + width_after > available {
            if width_centre > 0 {
                width_centre -= 1;
            } else if width_list > 0 {
                width_list -= 1;
            } else if width_right > 0 {
                width_right -= 1;
            } else if width_after > 0 {
                width_after -= 1;
            } else {
                width_left -= 1;
            }
        }
        if width_list == 0 {
            let mut writer = self
                .writer
                .start_scratch(&mut *right);
            writer.fast_copy(after, 0, 0, width_after, 1);
            writer.finish();
            drop(writer);
            self.without_list(screens);
            return;
        }
        self.put(left, DrawSegment::LEFT, 0, 0, width_left);
        self.put(
            right,
            DrawSegment::RIGHT,
            available - width_right,
            right.cursor_x() - width_right,
            width_right,
        );
        self.put(
            after,
            DrawSegment::AFTER,
            available - width_after,
            after.cursor_x() - width_after,
            width_after,
        );
        self.put(right, DrawSegment::RIGHT, available - width_right - width_list - width_after, 0, width_right);
        let right_block = width_right + width_list + width_after;
        self.put(
            centre,
            DrawSegment::CENTRE,
            width_left + (available - right_block - width_left) / 2 - width_centre / 2,
            centre.cursor_x() / 2 - width_centre / 2,
            width_centre,
        );
        self.put_list(
            available - width_list - width_after,
            width_list,
            list,
            list_left,
            list_right,
            focus.unwrap_or((0, 0)),
        );
        if width_absolute_centre > available {
            width_absolute_centre = available;
        }
        self.put(
            absolute_centre,
            DrawSegment::ABSOLUTE_CENTRE,
            (available - width_absolute_centre) / 2,
            0,
            width_absolute_centre,
        );
    }
    /// Port of `format_draw_absolute_centre()`: overlays the absolute-centre/list/after block.
    /// Fits underlying left/centre/right separately, trims overlay list/after/absolute-centre in order,
    /// defaults focus to the list midpoint and translates ranges as each screen is copied.
    fn absolute_centre(&mut self, screens: &mut [Screen; 8], focus: Option<(u32, u32)>) {
        let [left, centre, right, absolute_centre, list, list_left, list_right, after] = screens;
        let available = self.available;
        let mut width_left = left.cursor_x();
        let mut width_centre = centre.cursor_x();
        let mut width_right = right.cursor_x();
        let mut width_absolute_centre = absolute_centre.cursor_x();
        let mut width_list = list.cursor_x();
        let mut width_after = after.cursor_x();
        while width_left + width_centre + width_right > available {
            if width_centre > 0 {
                width_centre -= 1;
            } else if width_right > 0 {
                width_right -= 1;
            } else {
                width_left -= 1;
            }
        }
        while width_list + width_after + width_absolute_centre > available {
            if width_list > 0 {
                width_list -= 1;
            } else if width_after > 0 {
                width_after -= 1;
            } else {
                width_absolute_centre -= 1;
            }
        }
        self.put(left, DrawSegment::LEFT, 0, 0, width_left);
        self.put(
            right,
            DrawSegment::RIGHT,
            available - width_right,
            right.cursor_x() - width_right,
            width_right,
        );
        let middle = width_left + (available - width_right - width_left) / 2;
        // The centre block can start left of column 0. C stores that column as
        // u32; screen_write_cursormove then clamps the translated coordinate.
        // A wide centre segment can start left of the available space.
        let centre_at = middle.wrapping_sub(width_centre);
        self.put(centre, DrawSegment::CENTRE, centre_at, 0, width_centre);
        let focus_centre = list.cursor_x() / 2;
        let mut absolute_centre_offset = (available - width_list - width_absolute_centre) / 2;
        self.put(
            absolute_centre,
            DrawSegment::ABSOLUTE_CENTRE,
            absolute_centre_offset,
            0,
            width_absolute_centre,
        );
        absolute_centre_offset += width_absolute_centre;
        self.put_list(
            absolute_centre_offset,
            width_list,
            list,
            list_left,
            list_right,
            focus.unwrap_or((focus_centre, focus_centre)),
        );
        absolute_centre_offset += width_list;
        self.put(after, DrawSegment::AFTER, absolute_centre_offset, 0, width_after);
    }
}

/// A three-column popup title may start left of its origin after right alignment.
fn format_cursor_column(origin: u32, offset: u32) -> Option<u32> {
    let column = origin.wrapping_add(offset);
    if column == u32::MAX { None } else { Some(column) }
}

/// Port of `format_leading_hashes()`: returns the next scan offset, raw hash count and literal columns.
/// An odd run before `[` leaves the offset on the style-opening hash; an even run leaves it on `[`.
/// Shared by drawing and column operations so their escape rules remain identical.
pub(super) fn format_leading_hashes(expanded: &[u8], start: usize) -> (usize, u32, u32) {
    let mut count = 0;
    while expanded.get(start + count) == Some(&b'#') {
        count += 1;
    }
    if count == 0 {
        return (start, 0, 0);
    }
    let count = count as u32;
    if expanded.get(start + count as usize) != Some(&b'[') {
        return (start + count as usize, count, count.div_ceil(2));
    }
    if count.is_multiple_of(2) {
        return (start + count as usize, count, count / 2);
    }
    (start + count as usize - 1, count, count / 2)
}
/// Port of `format_draw_many()`: replaces the style's character and emits it repeatedly to one segment.
fn draw_repeated_character(writer: &mut ScreenWriter<'_>, style: &mut Style, character: u8, count: u32) {
    style
        .cell
        .character = Utf8Char::from_byte(character);
    for _ in 0..count {
        writer.write_cell(&style.cell);
    }
}
/// Port of `format_draw()`: renders expanded bytes before NUL into the available columns at the cursor.
/// Parses styles into temporary segments, finishes their writers, then composes cells and appends
/// clipped mouse ranges when requested. Invalid styles are skipped; an unterminated style skips
/// composition entirely. Hyperlinks are resolved in drawing order, temporary screens are freed and
/// the original output cursor is restored on both paths; the caller still finishes the output writer.
/// `default_colours` keeps the base default's foreground/background despite parsed colour directives.
pub fn format_draw(
    inputs: &FormatDrawInputs<'_>,
    output: &mut ScreenWriter<'_>,
    base: &Cell,
    available: u32,
    expanded: &[u8],
    output_ranges: Option<&mut StyleRanges>,
    default_colours: bool,
) {
    // Step 1: retain the output resources and cursor before initializing the eight scratch screens.
    let expanded = c_string_bytes(expanded);
    let mut screens: [Screen; 8] = array::from_fn(|_| Screen::default());
    let hyperlinks = output
        .screen()
        .hyperlinks()
        .cloned();
    let resources = &inputs.screen_resources;
    let widths = Rc::clone(
        output
            .screen()
            .grid()
            .widths(),
    );
    let origin = output
        .screen()
        .cursor();
    let mut state = FormatDrawState::new(*base);
    log_debug!("format_draw: {}", LogBytes::new(expanded));
    for screen in &mut screens {
        // A C string larger than u32::MAX truncates its grid width in tmux.
        screen.init(
            ScreenResources {
                widths: Rc::clone(&resources.widths),
                characters: Rc::clone(&resources.characters),
                hyperlink_store: Rc::clone(&resources.hyperlink_store),
                extended_keys: resources.extended_keys,
            },
            expanded.len() as u32,
            1,
            0,
        );
    }
    // Step 2: finish scratch writers before composition; malformed style tails skip composition entirely.
    let mut options = ScanOptions::empty();
    options.set(ScanOptions::TRACK_RANGES, output_ranges.is_some());
    options.set(ScanOptions::DEFAULT_COLOURS, default_colours);
    let scan = DrawScan {
        expanded,
        widths: &widths,
        hyperlinks: hyperlinks.as_ref(),
        options,
    };
    if state.scan(inputs, output, &mut screens, scan) {
        state.compose(output, &mut screens, origin, available, output_ranges);
    }
    // Step 3: free every scratch screen before restoring the caller's cursor on either scan outcome.
    for screen in &mut screens {
        screen.free();
    }
    output.cursor_move(Some(origin.x), Some(origin.y), false);
}

impl FormatDrawState {
    /// Starts the `format_draw()` scan with base defaults, no list/focus and no pending mouse spans.
    fn new(base: Cell) -> Self {
        Self {
            current: DrawSegment::LEFT,
            last: DrawSegment::LEFT,
            width: [0; 8],
            map: [
                DrawSegment::LEFT,
                DrawSegment::LEFT,
                DrawSegment::CENTRE,
                DrawSegment::RIGHT,
                DrawSegment::ABSOLUTE_CENTRE,
            ],
            focus_start: None,
            focus_end: None,
            list_state: ListState::NotStarted,
            fill: None,
            list_align: Align::Default,
            current_default: base,
            base_default: base,
            style: Style::from(base),
            current_range: None,
            ranges: FormatDrawRanges::new(),
        }
    }

    /// Ports `format_draw()`'s byte scan without allocating per character or retaining resource borrows.
    /// False means an unterminated style: scratch writers drop without explicit finish, as on the original exit.
    fn scan(
        &mut self,
        inputs: &FormatDrawInputs<'_>,
        output: &mut ScreenWriter<'_>,
        screens: &mut [Screen; 8],
        source: DrawScan<'_>,
    ) -> bool {
        let DrawScan {
            expanded,
            widths,
            hyperlinks,
            options,
        } = source;
        // Step 1: clear every segment before routing text into its writer.
        let mut writers: Vec<_> = screens
            .iter_mut()
            .map(|screen| output.start_scratch(screen))
            .collect();
        for writer in &mut writers {
            writer.clear_end_of_line(
                self.current_default
                    .background,
            );
        }
        // Step 2: keep byte decoding separate from style transitions; both retain source-order effects.
        let mut index = 0;
        while index < expanded.len() {
            let next = expanded
                .get(index + 1)
                .copied();
            if expanded[index] == b'#' && next != Some(b'[') && next.is_some() {
                index = self.draw_hash_run(
                    expanded,
                    index,
                    &mut writers[self
                        .current
                        .index()],
                );
            } else if expanded[index] != b'#'
                || next != Some(b'[')
                || self
                    .style
                    .ignore
            {
                if !self.draw_character(
                    widths,
                    expanded,
                    &mut index,
                    &mut writers[self
                        .current
                        .index()],
                ) {
                    break;
                }
            } else {
                let Some(end) = format_skip_bytes(None, expanded, index + 2, b"]") else {
                    log_debug!("format_draw: no terminating ] at '{}'", LogBytes::new(&expanded[index + 2..]),);
                    self.ranges
                        .clear();
                    return false;
                };
                let style_bytes = &expanded[index + 2..end];
                self.apply_style(
                    inputs,
                    style_bytes,
                    hyperlinks,
                    options.contains(ScanOptions::DEFAULT_COLOURS),
                    &writers,
                    options.contains(ScanOptions::TRACK_RANGES),
                );
                index = end + 1;
            }
        }
        // Step 3: stop each writer before logging widths and making its screen available for composition.
        for (i, writer) in writers
            .iter_mut()
            .enumerate()
        {
            writer.finish();
            log_debug!("format_draw: width {} is {}", SEGMENT_NAMES[i], self.width[i]);
        }
        drop(writers);
        true
    }

    /// Emits a hash run using `format_draw()`'s paired-escape rule; an odd style opener remains for scanning.
    /// The caller established an in-bounds hash followed by a non-`[` byte.
    fn draw_hash_run(&mut self, expanded: &[u8], mut index: usize, writer: &mut ScreenWriter<'_>) -> usize {
        let (_, hash_count, hash_width) = format_leading_hashes(expanded, index);
        let even = hash_count % 2 == 0;
        if expanded.get(index + hash_count as usize) != Some(&b'[') {
            index += hash_count as usize;
            self.width[self
                .current
                .index()] += hash_width;
            draw_repeated_character(writer, &mut self.style, b'#', hash_width);
            return index;
        }
        if even {
            index += hash_count as usize + 1;
        } else {
            index += hash_count as usize - 1;
        }
        if self
            .style
            .ignore
        {
            return index;
        }
        draw_repeated_character(writer, &mut self.style, b'#', hash_count / 2);
        self.width[self
            .current
            .index()] += hash_count / 2;
        if even {
            self.style
                .cell
                .character = Utf8Char::from_byte(b'[');
            writer.write_cell(
                &self
                    .style
                    .cell,
            );
            self.width[self
                .current
                .index()] += 1;
        }
        index
    }

    /// Decodes and emits one `format_draw()` character, retaining byte fallback and nonprintable skipping.
    /// False ends a truncated scan; no scratch allocation or additional resource borrow is introduced.
    fn draw_character(
        &mut self,
        widths: &WidthTable,
        expanded: &[u8],
        index: &mut usize,
        writer: &mut ScreenWriter<'_>,
    ) -> bool {
        let mut more = self
            .style
            .cell
            .character
            .open(expanded[*index]);
        if more == Utf8DecodeStatus::UTF8_MORE {
            loop {
                *index += 1;
                if *index == expanded.len() || more != Utf8DecodeStatus::UTF8_MORE {
                    break;
                }
                more = self
                    .style
                    .cell
                    .character
                    .append(widths, expanded[*index]);
            }
            if more != Utf8DecodeStatus::UTF8_DONE {
                *index -= self
                    .style
                    .cell
                    .character
                    .decoded_len();
            }
        }
        if more != Utf8DecodeStatus::UTF8_DONE {
            let Some(&byte) = expanded.get(*index) else {
                return false;
            };
            if !(0x20..=0x7e).contains(&byte) {
                *index += 1;
                return true;
            }
            self.style
                .cell
                .character = Utf8Char::from_byte(byte);
            *index += 1;
        }
        writer.write_cell(
            &self
                .style
                .cell,
        );
        self.width[self
            .current
            .index()] += u32::from(
            self.style
                .cell
                .character
                .width(),
        );
        true
    }

    /// Parses one complete style, resolves its hyperlink, then updates list routing and mouse spans.
    /// Invalid styles only log and return; default pushes use the saved pre-parse cell, as in `format_draw()`.
    fn apply_style(
        &mut self,
        inputs: &FormatDrawInputs<'_>,
        bytes: &[u8],
        hyperlinks: Option<&Hyperlinks>,
        default_colours: bool,
        writers: &[ScreenWriter<'_>],
        track_ranges: bool,
    ) {
        let style = &mut self.style;
        let saved_style = *style;
        if style
            .parse(inputs.style_links, self.current_default, bytes)
            .is_err()
        {
            log_debug!("format_draw: invalid style '{}'", LogBytes::new(bytes));
            return;
        }
        log_debug!(
            "format_draw: style '{}' -> '{}'",
            LogBytes::new(bytes),
            LogBytes::new(&style.to_bytes(inputs.style_links))
        );
        if default_colours {
            style
                .cell
                .background = self
                .base_default
                .background;
            style
                .cell
                .foreground = self
                .base_default
                .foreground;
        }
        style
            .cell
            .link = match (style.hyperlink(inputs.style_links), hyperlinks) {
            (Some(target), Some(hyperlinks)) => hyperlinks.put(target.uri(), Some(target.uri())),
            _ => None,
        };
        if style.fill != Colour::Default {
            self.fill = Some(style.fill);
        }
        if style.default_type == DefaultType::Push {
            self.current_default = saved_style.cell;
            style.default_type = DefaultType::Base;
        } else if style.default_type == DefaultType::Pop {
            self.current_default = self.base_default;
            style.default_type = DefaultType::Base;
        } else if style.default_type == DefaultType::Set {
            self.base_default = saved_style.cell;
            self.current_default = saved_style.cell;
            style.default_type = DefaultType::Base;
        }
        self.update_list(writers);
        if self.current != self.last {
            log_debug!(
                "format_draw: change {} -> {}",
                SEGMENT_NAMES[self
                    .last
                    .index()],
                SEGMENT_NAMES[self
                    .current
                    .index()]
            );
            self.last = self.current;
        }
        if track_ranges {
            self.update_range(
                writers[self
                    .current
                    .index()]
                .screen()
                .cursor_x(),
            );
        }
    }

    /// Applies `format_draw()`'s list/focus transitions before mouse-range identity is checked.
    /// Marker entry discards an unfinished focus; the first completed focus survives subsequent lists.
    fn update_list(&mut self, writers: &[ScreenWriter<'_>]) {
        let style = &self.style;
        if self
            .focus_start
            .is_some()
            && self
                .focus_end
                .is_none()
            && (style.list == List::On || style.list == List::Off && self.list_state == ListState::Active)
        {
            self.focus_end = Some(
                writers[DrawSegment::LIST.index()]
                    .screen()
                    .cursor_x(),
            );
        }
        match style.list {
            List::On => {
                if self.list_state != ListState::Active {
                    self.current_range = None;
                    self.list_state = ListState::Active;
                    self.list_align = style.align;
                }
                self.current = DrawSegment::LIST;
            }
            List::Focus => {
                if self.list_state == ListState::Active
                    && self
                        .focus_start
                        .is_none()
                {
                    self.focus_start = Some(
                        writers[DrawSegment::LIST.index()]
                            .screen()
                            .cursor_x(),
                    );
                }
            }
            List::Off => {
                if self.list_state == ListState::Active {
                    self.current_range = None;
                    self.map[self.list_align as usize] = DrawSegment::AFTER;
                    if self.list_align == Align::Left {
                        self.map[Align::Default as usize] = DrawSegment::AFTER;
                    }
                    self.list_state = ListState::Finished;
                }
                self.current = self.map[style.align as usize];
            }
            List::LeftMarker | List::RightMarker => {
                let marker = if style.list == List::LeftMarker {
                    DrawSegment::LIST_LEFT
                } else {
                    DrawSegment::LIST_RIGHT
                };
                if self.list_state == ListState::Active
                    && writers[marker.index()]
                        .screen()
                        .cursor_x()
                        == 0
                {
                    self.current_range = None;
                    if self
                        .focus_end
                        .is_none()
                    {
                        self.focus_start = None;
                    }
                    self.current = marker;
                }
            }
        }
    }

    /// Completes a nonempty changed span and begins the new identity at the selected segment's cursor.
    /// # Panics
    /// Panics if the changed-span predicate ever loses the pending span it just inspected.
    fn update_range(&mut self, column: u32) {
        let changed = self
            .current_range
            .as_ref()
            .is_some_and(|range| !range.matches_style(&self.style));
        if changed {
            let mut range = self
                .current_range
                .take()
                .expect("changed range is present");
            if column != range.start {
                range.end = column;
                self.ranges
                    .push(range);
            }
        }
        if self
            .current_range
            .is_none()
            && self
                .style
                .range_type
                != RangeType::None
        {
            self.current_range = Some(FormatDrawRange {
                segment: self.current,
                start: column,
                end: 0,
                range_type: self
                    .style
                    .range_type,
                range_argument: self
                    .style
                    .range_argument,
                range_string: self
                    .style
                    .range_string,
            });
        }
    }

    /// Logs completed scan metadata, applies fill, then composes segments and publishes translated spans.
    /// Called only after every scratch writer has finished; the caller still owns screen release and cursor restore.
    fn compose(
        &mut self,
        output: &mut ScreenWriter<'_>,
        screens: &mut [Screen; 8],
        origin: Point,
        available: u32,
        output_ranges: Option<&mut StyleRanges>,
    ) {
        let focus = self
            .focus_start
            .zip(self.focus_end);
        if let Some((focus_start, focus_end)) = focus {
            log_debug!("format_draw: focus {focus_start}-{focus_end}");
        }
        for range in &self.ranges {
            log_debug!(
                "format_draw: range {}|{} is {} {}-{}",
                range.range_type as i32,
                range.range_argument,
                SEGMENT_NAMES[range
                    .segment
                    .index()],
                range.start,
                range.end,
            );
        }
        if let Some(fill) = self.fill {
            let mut cell = GRID_DEFAULT_CELL;
            cell.background = fill;
            for _ in 0..available {
                output.put_char(&cell, b' ');
            }
        }
        let mut destination = FormatDrawOutput {
            writer: output,
            origin,
            available,
            ranges: &mut self.ranges,
        };
        match self.list_align {
            Align::Default => destination.without_list(screens),
            Align::Left => destination.left(screens, focus),
            Align::Centre => destination.centre(screens, focus),
            Align::Right => destination.right(screens, focus),
            Align::AbsoluteCentre => destination.absolute_centre(screens, focus),
        }
        if let Some(output_ranges) = output_ranges {
            self.publish_ranges(output_ranges);
        }
    }

    /// Appends composed half-open spans and their original kind-specific diagnostics in drawing order.
    fn publish_ranges(&mut self, output_ranges: &mut StyleRanges) {
        for range in self
            .ranges
            .drain(..)
        {
            let range = StyleRange {
                range_type: range.range_type,
                range_argument: range.range_argument,
                range_string: range.range_string,
                start: range.start,
                end: range.end,
            };
            output_ranges.push(range);
            match range.range_type {
                RangeType::Left => {
                    log_debug!("format_draw: range left at {}-{}", range.start, range.end);
                }
                RangeType::Right => {
                    log_debug!("format_draw: range right at {}-{}", range.start, range.end);
                }
                RangeType::Pane => {
                    log_debug!(
                        "format_draw: range pane|%{} at {}-{}",
                        range.range_argument,
                        range.start,
                        range.end,
                    );
                }
                RangeType::Window => {
                    log_debug!(
                        "format_draw: range window|{} at {}-{}",
                        range.range_argument,
                        range.start,
                        range.end,
                    );
                }
                RangeType::Session => {
                    log_debug!(
                        "format_draw: range session|${} at {}-{}",
                        range.range_argument,
                        range.start,
                        range.end,
                    );
                }
                RangeType::User => {
                    log_debug!(
                        "format_draw: range user|{} at {}-{}",
                        range.range_argument,
                        range.start,
                        range.end,
                    );
                }
                RangeType::Control => {
                    log_debug!(
                        "format_draw: range control|{} at {}-{}",
                        range.range_argument,
                        range.start,
                        range.end,
                    );
                }
                RangeType::None => {}
            }
        }
    }
}
#[cfg(test)]
mod tests {
    mod format_draw_range {
        use super::super::{DrawSegment, FormatDrawRange, RangeString, RangeType, Style, format_update_ranges};

        fn format_range_at(segment: DrawSegment, start: u32, end: u32) -> FormatDrawRange {
            FormatDrawRange {
                segment,
                start,
                end,
                range_type: RangeType::Window,
                range_argument: start,
                range_string: RangeString::default(),
            }
        }

        /// Given ranges of each kind, when compared to a style, then only that kind's identity fields matter.
        #[test]
        fn range_kinds_choose_their_identity_fields() {
            for kind in [
                RangeType::None,
                RangeType::Left,
                RangeType::Right,
                RangeType::Control,
                RangeType::Pane,
                RangeType::Window,
                RangeType::Session,
                RangeType::User,
            ] {
                let range = FormatDrawRange {
                    range_type: kind,
                    ..format_range_at(DrawSegment::LEFT, 0, 1)
                };
                let mut style = Style {
                    range_type: kind,
                    ..Style::default()
                };
                assert!(range.matches_style(&style), "equal identity for {kind:?}");
                style.range_argument = 1;
                assert_eq!(
                    range.matches_style(&style),
                    !matches!(kind, RangeType::Pane | RangeType::Window | RangeType::Session),
                    "argument for {kind:?}"
                );
                style.range_argument = 0;
                style.range_string = RangeString::truncated(b"other");
                assert_eq!(range.matches_style(&style), kind != RangeType::User, "string for {kind:?}");
                style.range_type = if kind == RangeType::None {
                    RangeType::Left
                } else {
                    RangeType::None
                };
                assert!(!range.matches_style(&style), "different kinds must not match");
            }
        }

        #[test]
        fn updating_ranges_removes_and_clips_in_place_without_reordering() {
            let mut ranges = vec![
                format_range_at(DrawSegment::LEFT, 0, 3),
                format_range_at(DrawSegment::RIGHT, 1, 2),
                format_range_at(DrawSegment::LEFT, 2, 5),
                format_range_at(DrawSegment::LEFT, 6, 10),
                format_range_at(DrawSegment::LEFT, 8, 9),
            ];
            format_update_ranges(&mut ranges, DrawSegment::LEFT, 10, 3, 4);
            assert_eq!(ranges.len(), 3);
            assert_eq!((ranges[0].segment, ranges[0].start, ranges[0].end), (DrawSegment::RIGHT, 1, 2));
            assert_eq!((ranges[1].segment, ranges[1].start, ranges[1].end), (DrawSegment::LEFT, 10, 12));
            assert_eq!((ranges[2].segment, ranges[2].start, ranges[2].end), (DrawSegment::LEFT, 13, 14));
        }
    }

    mod format_draw_output {
        use super::super::format_cursor_column;

        /// Given a centre offset left of zero, when translated, then C's sentinel and origin addition remain.
        #[test]
        fn negative_offsets_translate_before_cursor_clamping() {
            assert_eq!(format_cursor_column(0, u32::MAX), None);
            assert_eq!(format_cursor_column(2, u32::MAX), Some(1));
            assert_eq!(format_cursor_column(2, u32::MAX - 1), Some(0));
            assert_eq!(format_cursor_column(2, 3), Some(5));
        }
    }

    use super::DrawSegment;

    /// Given all drawing segments, when selecting a screen slot, then their fixed order is preserved.
    #[test]
    fn every_segment_selects_its_original_screen_slot() {
        for (index, segment) in [
            DrawSegment::LEFT,
            DrawSegment::CENTRE,
            DrawSegment::RIGHT,
            DrawSegment::ABSOLUTE_CENTRE,
            DrawSegment::LIST,
            DrawSegment::LIST_LEFT,
            DrawSegment::LIST_RIGHT,
            DrawSegment::AFTER,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(segment.index(), index);
        }
    }

    mod screen_drawing {
        use soma_config::options::option_def::OptionDef;
        use soma_emulator::screen::screen::Screen;
        use soma_emulator::screen_write::screen_writer::ScreenWriter;
        use soma_kernel::cell::GRID_DEFAULT_CELL;
        use soma_kernel::geometry::Point;
        use soma_kernel::style_line::StyleRanges;

        use super::super::{FormatDrawInputs, format_draw};
        use crate::draw::width::format_width;
        use crate::test_fixtures::FormatFixture;

        /// Given escaped hash runs, when drawn, then repetition and an escaped style opener emit literal cells.
        #[test]
        fn hash_runs_draw_repeated_cells_and_literal_style_openers() {
            // Given
            let fixture = FormatFixture::new();
            let globals = fixture
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"extended-keys").unwrap(), None);
            let emulator = fixture.emulator();
            for (input, expected) in [(b"####tail".as_slice(), b"##tail".as_slice()), (b"##[x]", b"#[x]")] {
                let mut screen = Screen::default();
                screen.init(emulator.screen_resources(), 12, 1, 0);

                // When
                emulator.with_writer(|borrow| {
                    let mut writer = ScreenWriter::start(borrow, &mut screen);
                    format_draw(
                        &FormatDrawInputs {
                            style_links: fixture
                                .borrow()
                                .style_links(),
                            screen_resources: emulator.screen_resources(),
                        },
                        &mut writer,
                        &GRID_DEFAULT_CELL,
                        12,
                        input,
                        None,
                        false,
                    );
                    writer.finish();
                });

                // Then
                let line = screen
                    .grid()
                    .line_text(0)
                    .unwrap();
                assert_eq!(line.as_slice(), expected, "input {input:?}");
            }
        }

        /// Given a list in each alignment, when composed, then all surrounding segments retain their columns.
        #[test]
        fn list_alignments_preserve_segment_positions() {
            // Given
            let fixture = FormatFixture::new();
            let globals = fixture
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"extended-keys").unwrap(), None);
            let emulator = fixture.emulator();
            let cases: [(&[u8], &[u8]); 4] = [
                (b"#[align=left]L#[list=on]123#[list=off]A#[align=centre]C#[align=right]R", b"L123ACR"),
                (b"L#[align=centre]C#[list=on]123#[list=off]A#[align=right]R", b"L  C123AR"),
                (b"L#[align=centre]C#[align=right]R#[list=on]123#[list=off]A", b"L   C  R123A"),
                (
                    b"L#[align=centre]C#[align=right]R#[align=absolute-centre]X#[list=on]123#[list=off]A",
                    b"L  X123A   R",
                ),
            ];
            let mut lines = Vec::new();
            for (format, _) in cases {
                let mut screen = Screen::default();
                screen.init(emulator.screen_resources(), 12, 1, 0);

                // When
                {
                    emulator.with_writer(|borrow| {
                        let mut writer = ScreenWriter::start(borrow, &mut screen);
                        format_draw(
                            &FormatDrawInputs {
                                style_links: fixture
                                    .borrow()
                                    .style_links(),
                                screen_resources: emulator.screen_resources(),
                            },
                            &mut writer,
                            &GRID_DEFAULT_CELL,
                            12,
                            format,
                            None,
                            false,
                        );
                        writer.finish();
                    });
                }

                // Then
                lines.push(
                    screen
                        .grid()
                        .line_text(0)
                        .unwrap(),
                );
                assert_eq!(screen.cursor(), Point::default(), "{format:?}");
            }
            assert_eq!(lines, cases.map(|(_, expected)| expected));
        }

        /// Given a clipped list and markers, when focused or unfocused, then the selected columns stay visible.
        #[test]
        fn clipped_lists_keep_focus_and_markers() {
            // Given
            let fixture = FormatFixture::new();
            let globals = fixture
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"extended-keys").unwrap(), None);
            let emulator = fixture.emulator();
            for (alignment, unfocused) in [
                ("left", b"01234>".as_slice()),
                ("centre", b"<3456>"),
                ("right", b"01234>"),
                ("absolute-centre", b"<3456>"),
            ] {
                for (focus, expected) in [("", unfocused), ("#[list=focus]", b"<3456>")] {
                    let format = format!(
                        "#[align={alignment},list=on]0123{focus}45#[list=on]6789#[list=left-marker]<#[list=right-marker]>#[list=off]"
                    );
                    let mut screen = Screen::default();
                    screen.init(emulator.screen_resources(), 6, 1, 0);

                    // When
                    {
                        emulator.with_writer(|borrow| {
                            let mut writer = ScreenWriter::start(borrow, &mut screen);
                            format_draw(
                                &FormatDrawInputs {
                                    style_links: fixture
                                        .borrow()
                                        .style_links(),
                                    screen_resources: emulator.screen_resources(),
                                },
                                &mut writer,
                                &GRID_DEFAULT_CELL,
                                6,
                                format.as_bytes(),
                                None,
                                false,
                            );
                            writer.finish();
                        });
                    }

                    // Then
                    assert_eq!(
                        screen
                            .grid()
                            .line_text(0)
                            .unwrap()
                            .as_slice(),
                        expected,
                        "{format}"
                    );
                }
            }
        }

        /// Given focus near either edge or the middle, when clipped, then only hidden sides get markers.
        #[test]
        fn focus_clipping_selects_columns_and_available_markers() {
            // Given
            let fixture = FormatFixture::new();
            let globals = fixture
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"extended-keys").unwrap(), None);
            let emulator = fixture.emulator();
            let cases = [
                (b"#[list=focus]01#[list=on]23456789".as_slice(), 6, b"01234>".as_slice()),
                (b"0123#[list=focus]45#[list=on]6789", 6, b"<3456>"),
                (b"01234567#[list=focus]89#[list=on]", 6, b"<56789"),
                (b"0123#[list=focus]45#[list=on]6789", 1, b"5"),
                (b"0123#[list=focus]45#[list=on]6789", 2, b"<5"),
                (b"0123#[list=focus]45#[list=on]6789", 10, b"0123456789"),
            ];
            for (list, width, expected) in cases {
                let mut format = b"#[align=left,list=on]".to_vec();
                format.extend_from_slice(list);
                format.extend_from_slice(b"#[list=left-marker]<#[list=right-marker]>#[nolist]");
                let mut screen = Screen::default();
                screen.init(emulator.screen_resources(), width, 1, 0);

                // When
                {
                    emulator.with_writer(|borrow| {
                        let mut writer = ScreenWriter::start(borrow, &mut screen);
                        format_draw(
                            &FormatDrawInputs {
                                style_links: fixture
                                    .borrow()
                                    .style_links(),
                                screen_resources: emulator.screen_resources(),
                            },
                            &mut writer,
                            &GRID_DEFAULT_CELL,
                            width,
                            &format,
                            None,
                            false,
                        );
                        writer.finish();
                    });
                }

                // Then
                let line = screen
                    .grid()
                    .line_text(0)
                    .unwrap();
                assert_eq!(line.as_slice(), expected, "list {list:?}, width {width}");
            }
        }

        /// Given an open focus, when a marker or list-off is encountered, then the focus is discarded or closed.
        #[test]
        fn markers_discard_open_focus_but_list_off_closes_it() {
            // Given
            let fixture = FormatFixture::new();
            let globals = fixture
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"extended-keys").unwrap(), None);
            let emulator = fixture.emulator();
            let cases: [(&[u8], &[u8]); 3] = [
                (b"01234567#[list=focus]89#[list=left-marker]<#[list=right-marker]>#[nolist]", b"01234>"),
                (b"01234567#[list=focus]89#[list=right-marker]>#[list=left-marker]<#[nolist]", b"01234>"),
                (
                    b"#[list=left-marker]<#[list=right-marker]>#[list=on]01234567#[list=focus]89#[nolist]",
                    b"<56789",
                ),
            ];
            for (list, expected) in cases {
                let mut format = b"#[align=left,list=on]".to_vec();
                format.extend_from_slice(list);
                let mut screen = Screen::default();
                screen.init(emulator.screen_resources(), 6, 1, 0);

                // When
                {
                    emulator.with_writer(|borrow| {
                        let mut writer = ScreenWriter::start(borrow, &mut screen);
                        format_draw(
                            &FormatDrawInputs {
                                style_links: fixture
                                    .borrow()
                                    .style_links(),
                                screen_resources: emulator.screen_resources(),
                            },
                            &mut writer,
                            &GRID_DEFAULT_CELL,
                            6,
                            &format,
                            None,
                            false,
                        );
                        writer.finish();
                    });
                }

                // Then
                let line = screen
                    .grid()
                    .line_text(0)
                    .unwrap();
                assert_eq!(line.as_slice(), expected, "list {list:?}");
            }
        }

        /// Given a closed focus and a reopened list, when focused again, then the first focus remains selected.
        #[test]
        fn reopened_lists_keep_the_first_completed_focus() {
            // Given
            let fixture = FormatFixture::new();
            let globals = fixture
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"extended-keys").unwrap(), None);
            let emulator = fixture.emulator();
            let mut screen = Screen::default();
            screen.init(emulator.screen_resources(), 6, 1, 0);
            let format = b"#[list=focus]#[align=left,list=on]#[list=focus]01#[nolist]#[list=on]234567#[list=focus]89#[list=on]#[list=left-marker]<#[list=right-marker]>#[nolist]";

            // When
            {
                emulator.with_writer(|borrow| {
                    let mut writer = ScreenWriter::start(borrow, &mut screen);
                    format_draw(
                        &FormatDrawInputs {
                            style_links: fixture
                                .borrow()
                                .style_links(),
                            screen_resources: emulator.screen_resources(),
                        },
                        &mut writer,
                        &GRID_DEFAULT_CELL,
                        6,
                        format,
                        None,
                        false,
                    );
                    writer.finish();
                });
            }

            // Then
            let line = screen
                .grid()
                .line_text(0)
                .unwrap();
            assert_eq!(line.as_slice(), b"01234>");
        }

        /// Given hash escapes and an unterminated style, when drawn, then composition is skipped without ranges.
        #[test]
        fn unterminated_styles_skip_composition() {
            // Given
            let fixture = FormatFixture::new();
            let globals = fixture
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"extended-keys").unwrap(), None);
            let emulator = fixture.emulator();
            let mut screen = Screen::default();
            screen.init(emulator.screen_resources(), 16, 1, 0);
            let mut ranges = StyleRanges::default();

            // When
            {
                emulator.with_writer(|borrow| {
                    let mut writer = ScreenWriter::start(borrow, &mut screen);
                    format_draw(
                        &FormatDrawInputs {
                            style_links: fixture
                                .borrow()
                                .style_links(),
                            screen_resources: emulator.screen_resources(),
                        },
                        &mut writer,
                        &GRID_DEFAULT_CELL,
                        16,
                        b"##[x]##tail#[broken",
                        Some(&mut ranges),
                        false,
                    );
                    writer.finish();
                });
            }

            // Then
            assert!(
                ranges
                    .iter()
                    .next()
                    .is_none()
            );
            assert!(
                screen
                    .grid()
                    .line_text(0)
                    .is_none(),
                "an unterminated style skips composition"
            );
            assert_eq!(
                format_width(
                    fixture
                        .mux()
                        .widths(),
                    b"##[x]##tail"
                ),
                9
            );
        }

        /// Given aligned linked text at a nonzero origin, when drawn, then cells, ranges and cursor agree.
        #[test]
        fn alignment_preserves_origin_ranges_and_hyperlinks() {
            // Given
            let fixture = FormatFixture::new();
            let globals = fixture
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"extended-keys").unwrap(), None);
            let emulator = fixture.emulator();
            let mut screen = Screen::default();
            screen.init(emulator.screen_resources(), 18, 3, 0);
            let origin = Point {
                x: 2,
                y: 1,
            };
            screen.set_cursor(origin);
            let base = GRID_DEFAULT_CELL;
            let mut ranges = StyleRanges::default();

            // When
            emulator.with_writer(|borrow| {
                let mut writer = ScreenWriter::start(borrow, &mut screen);
                format_draw(
                &FormatDrawInputs {
                    style_links: fixture.borrow().style_links(),
                    screen_resources: emulator.screen_resources(),
                },
                &mut writer,
                &base,
                12,
                b"#[range=window|3,link=https://example.invalid/]ab#[norange]#[align=centre]cd#[align=right]ef",
                Some(&mut ranges),
                false,
            );
                writer.finish();
            });

            // Then
            assert_eq!(screen.cursor(), origin, "drawing moved the caller's cursor");
            assert_eq!(
                screen
                    .grid()
                    .line_text(1)
                    .unwrap()
                    .as_slice(),
                b"  ab   cd   ef"
            );
            let range = ranges
                .get_range(0)
                .expect("the left segment has a mouse range");
            assert_eq!((range.start, range.end, range.range_argument), (0, 2, 3));
            assert_eq!(
                screen
                    .grid()
                    .hyperlink_uri(
                        2,
                        1,
                        screen
                            .hyperlinks()
                            .unwrap()
                    )
                    .as_ref()
                    .map(|value| value.as_slice()),
                Some(b"https://example.invalid/".as_slice())
            );
        }
    }
}
