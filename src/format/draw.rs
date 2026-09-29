use crate::app::log::LogBytes;
use crate::format::format_skip_bytes;
use crate::platform::bytes::c_string_bytes;
pub use crate::terminal::screen::Screen;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_cell, screen_write_clearendofline, screen_write_cursormove, screen_write_fast_copy,
    screen_write_putc,
};
use bstr::BString;

use crate::terminal::colour::Colour;
pub use crate::terminal::grid::Cell;
use crate::terminal::grid::grid_default_cell;

use crate::terminal::style::{Align, DefaultType, List, RangeString, RangeType, Style};

use crate::terminal::utf8::Utf8Char;
pub use crate::terminal::utf8::Utf8DecodeStatus;
/// Cached text and mouse ranges for one rendered status line.
#[derive(Default)]
pub struct StyleLine {
    pub expanded: Option<BString>,
    pub ranges: StyleRanges,
}
/// Mouse-sensitive spans in the order produced while drawing a status line.
#[derive(Default)]
pub struct StyleRanges {
    ranges: Vec<StyleRange>,
}
impl StyleRanges {
    /// Removes ranges before rebuilding a status line.
    pub fn clear(&mut self) {
        self.ranges
            .clear();
    }

    /// Returns the first half-open range containing `column`.
    pub fn get_range(&self, column: u32) -> Option<&StyleRange> {
        self.ranges
            .iter()
            .find(|range| column >= range.start && column < range.end)
    }

    /// Visits ranges in their drawing order.
    pub fn iter(&self) -> impl Iterator<Item = &StyleRange> {
        self.ranges
            .iter()
    }

    fn push(&mut self, range: StyleRange) {
        self.ranges
            .push(range);
    }
}
/// One half-open mouse-sensitive span in a rendered status line.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct StyleRange {
    pub range_type: RangeType,
    pub range_argument: u32,
    pub range_string: RangeString,
    pub start: u32,
    pub end: u32,
}
struct FormatDrawRange {
    segment: DrawSegment,
    start: u32,
    end: u32,
    range_type: RangeType,
    range_argument: u32,
    range_string: RangeString,
}
type FormatDrawRanges = Vec<FormatDrawRange>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct DrawSegment(pub u32);
impl DrawSegment {
    pub const LEFT: Self = Self(0);
    pub const CENTRE: Self = Self(1);
    pub const RIGHT: Self = Self(2);
    pub const ABSOLUTE_CENTRE: Self = Self(3);
    pub const LIST: Self = Self(4);
    pub const LIST_LEFT: Self = Self(5);
    pub const LIST_RIGHT: Self = Self(6);
    pub const AFTER: Self = Self(7);
    pub const TOTAL: Self = Self(8);
}
fn format_is_type(range: &FormatDrawRange, style: &Style) -> bool {
    if range.range_type != style.range_type {
        return false;
    }
    match range.range_type {
        RangeType::None | RangeType::Left | RangeType::Right | RangeType::Control => {
            return true;
        }
        RangeType::Pane | RangeType::Window | RangeType::Session => {
            return range.range_argument == style.range_argument;
        }
        RangeType::User => {
            return range.range_string == style.range_string;
        }
    }
}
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
/// A three-column popup title may start left of its origin after right alignment.
fn format_cursor_column(origin: u32, offset: u32) -> Option<u32> {
    let column = origin.wrapping_add(offset);
    if column == u32::MAX { None } else { Some(column) }
}

unsafe fn format_draw_put(
    output: &mut ScreenWriter,
    output_x: u32,
    output_y: u32,
    source: &mut Screen,
    segment: DrawSegment,
    ranges: &mut FormatDrawRanges,
    offset: u32,
    start: u32,
    width: u32,
) {
    screen_write_cursormove(output, format_cursor_column(output_x, offset), Some(output_y), false);
    screen_write_fast_copy(output, source, start, 0, width, 1);
    format_update_ranges(ranges, segment, offset, start, width);
}
unsafe fn format_draw_put_list(
    output: &mut ScreenWriter,
    output_x: u32,
    output_y: u32,
    mut offset: u32,
    mut width: u32,
    list: &mut Screen,
    list_left: &mut Screen,
    list_right: &mut Screen,
    focus_start: i32,
    focus_end: i32,
    ranges: &mut FormatDrawRanges,
) {
    let mut start;
    if width >= list.cursor_x {
        format_draw_put(output, output_x, output_y, list, DrawSegment::LIST, ranges, offset, 0, width);
        return;
    }
    let focus_centre = u32::try_from(focus_start + (focus_end - focus_start) / 2).expect("nonnegative focus");
    if focus_centre < width / 2 {
        start = 0;
    } else {
        start = focus_centre - width / 2;
    }
    if start + width > list.cursor_x {
        start = list.cursor_x - width;
    }
    if start != 0 && width > list_left.cursor_x {
        screen_write_cursormove(output, format_cursor_column(output_x, offset), Some(output_y), false);
        screen_write_fast_copy(output, list_left, 0, 0, list_left.cursor_x, 1);
        offset += list_left.cursor_x;
        start += list_left.cursor_x;
        width -= list_left.cursor_x;
    }
    if start + width < list.cursor_x && width > list_right.cursor_x {
        let right_part = width - list_right.cursor_x;
        let column_offset = offset + right_part;
        screen_write_cursormove(output, format_cursor_column(output_x, column_offset), Some(output_y), false);
        screen_write_fast_copy(output, list_right, 0, 0, list_right.cursor_x, 1);
        width -= list_right.cursor_x;
    }
    format_draw_put(output, output_x, output_y, list, DrawSegment::LIST, ranges, offset, start, width);
}
unsafe fn format_draw_none(
    output: &mut ScreenWriter,
    available: u32,
    output_x: u32,
    output_y: u32,
    left: &mut Screen,
    centre: &mut Screen,
    right: &mut Screen,
    absolute_centre: &mut Screen,
    ranges: &mut FormatDrawRanges,
) {
    let mut width_left = left.cursor_x;
    let mut width_centre = centre.cursor_x;
    let mut width_right = right.cursor_x;
    let mut width_absolute_centre = absolute_centre.cursor_x;
    while width_left + width_centre + width_right > available {
        if width_centre > 0 {
            width_centre = width_centre - 1;
        } else if width_right > 0 {
            width_right = width_right - 1;
        } else {
            width_left = width_left - 1;
        }
    }
    format_draw_put(output, output_x, output_y, left, DrawSegment::LEFT, ranges, 0, 0, width_left);
    format_draw_put(
        output,
        output_x,
        output_y,
        right,
        DrawSegment::RIGHT,
        ranges,
        available - width_right,
        right.cursor_x - width_right,
        width_right,
    );
    format_draw_put(
        output,
        output_x,
        output_y,
        centre,
        DrawSegment::CENTRE,
        ranges,
        width_left + (available - width_right - width_left) / 2 - width_centre / 2,
        centre.cursor_x / 2 - width_centre / 2,
        width_centre,
    );
    if width_absolute_centre > available {
        width_absolute_centre = available;
    }
    format_draw_put(
        output,
        output_x,
        output_y,
        absolute_centre,
        DrawSegment::ABSOLUTE_CENTRE,
        ranges,
        (available - width_absolute_centre) / 2,
        0,
        width_absolute_centre,
    );
}
unsafe fn format_draw_left(
    output: &mut ScreenWriter,
    available: u32,
    output_x: u32,
    output_y: u32,
    left: &mut Screen,
    centre: &mut Screen,
    right: &mut Screen,
    absolute_centre: &mut Screen,
    list: &mut Screen,
    list_left: &mut Screen,
    list_right: &mut Screen,
    after: &mut Screen,
    mut focus_start: i32,
    mut focus_end: i32,
    ranges: &mut FormatDrawRanges,
) {
    let mut width_left = left.cursor_x;
    let mut width_centre = centre.cursor_x;
    let mut width_right = right.cursor_x;
    let mut width_absolute_centre = absolute_centre.cursor_x;
    let mut width_list = list.cursor_x;
    let mut width_after = after.cursor_x;
    while width_left + width_centre + width_right + width_list + width_after > available {
        if width_centre > 0 {
            width_centre = width_centre - 1;
        } else if width_list > 0 {
            width_list = width_list - 1;
        } else if width_right > 0 {
            width_right = width_right - 1;
        } else if width_after > 0 {
            width_after = width_after - 1;
        } else {
            width_left = width_left - 1;
        }
    }
    if width_list == 0 {
        let mut writer = ScreenWriter::start(left);
        screen_write_fast_copy(&mut writer, after, 0, 0, width_after, 1);
        writer.finish();
        format_draw_none(output, available, output_x, output_y, left, centre, right, absolute_centre, ranges);
        return;
    }
    format_draw_put(output, output_x, output_y, left, DrawSegment::LEFT, ranges, 0, 0, width_left);
    format_draw_put(
        output,
        output_x,
        output_y,
        right,
        DrawSegment::RIGHT,
        ranges,
        available - width_right,
        right.cursor_x - width_right,
        width_right,
    );
    format_draw_put(
        output,
        output_x,
        output_y,
        after,
        DrawSegment::AFTER,
        ranges,
        width_left + width_list,
        0,
        width_after,
    );
    let left_block = width_left + width_list + width_after;
    format_draw_put(
        output,
        output_x,
        output_y,
        centre,
        DrawSegment::CENTRE,
        ranges,
        left_block + (available - width_right - left_block) / 2 - width_centre / 2,
        centre.cursor_x / 2 - width_centre / 2,
        width_centre,
    );
    if focus_start == -1 || focus_end == -1 {
        focus_end = 0;
        focus_start = focus_end;
    }
    format_draw_put_list(
        output,
        output_x,
        output_y,
        width_left,
        width_list,
        list,
        list_left,
        list_right,
        focus_start,
        focus_end,
        ranges,
    );
    if width_absolute_centre > available {
        width_absolute_centre = available;
    }
    format_draw_put(
        output,
        output_x,
        output_y,
        absolute_centre,
        DrawSegment::ABSOLUTE_CENTRE,
        ranges,
        (available - width_absolute_centre) / 2,
        0,
        width_absolute_centre,
    );
}
unsafe fn format_draw_centre(
    output: &mut ScreenWriter,
    available: u32,
    output_x: u32,
    output_y: u32,
    left: &mut Screen,
    centre: &mut Screen,
    right: &mut Screen,
    absolute_centre: &mut Screen,
    list: &mut Screen,
    list_left: &mut Screen,
    list_right: &mut Screen,
    after: &mut Screen,
    mut focus_start: i32,
    mut focus_end: i32,
    ranges: &mut FormatDrawRanges,
) {
    let mut width_left = left.cursor_x;
    let mut width_centre = centre.cursor_x;
    let mut width_right = right.cursor_x;
    let mut width_absolute_centre = absolute_centre.cursor_x;
    let mut width_list = list.cursor_x;
    let mut width_after = after.cursor_x;
    while width_left + width_centre + width_right + width_list + width_after > available {
        if width_list > 0 {
            width_list = width_list - 1;
        } else if width_after > 0 {
            width_after = width_after - 1;
        } else if width_centre > 0 {
            width_centre = width_centre - 1;
        } else if width_right > 0 {
            width_right = width_right - 1;
        } else {
            width_left = width_left - 1;
        }
    }
    if width_list == 0 {
        let mut writer = ScreenWriter::start(centre);
        screen_write_fast_copy(&mut writer, after, 0, 0, width_after, 1);
        writer.finish();
        format_draw_none(output, available, output_x, output_y, left, centre, right, absolute_centre, ranges);
        return;
    }
    format_draw_put(output, output_x, output_y, left, DrawSegment::LEFT, ranges, 0, 0, width_left);
    format_draw_put(
        output,
        output_x,
        output_y,
        right,
        DrawSegment::RIGHT,
        ranges,
        available - width_right,
        right.cursor_x - width_right,
        width_right,
    );
    let middle = width_left + (available - width_right - width_left) / 2;
    // The centre block can start left of column 0. C stores that column as
    // u32; screen_write_cursormove then clamps the translated coordinate.
    let list_at = middle - width_list / 2;
    // A wide centre segment can start left of the box when the list takes the middle.
    let centre_at = list_at.wrapping_sub(width_centre);
    format_draw_put(output, output_x, output_y, centre, DrawSegment::CENTRE, ranges, centre_at, 0, width_centre);
    format_draw_put(
        output,
        output_x,
        output_y,
        after,
        DrawSegment::AFTER,
        ranges,
        list_at + width_list,
        0,
        width_after,
    );
    if focus_start == -1 || focus_end == -1 {
        focus_end = (list.cursor_x / 2) as i32;
        focus_start = focus_end;
    }
    format_draw_put_list(
        output,
        output_x,
        output_y,
        list_at,
        width_list,
        list,
        list_left,
        list_right,
        focus_start,
        focus_end,
        ranges,
    );
    if width_absolute_centre > available {
        width_absolute_centre = available;
    }
    format_draw_put(
        output,
        output_x,
        output_y,
        absolute_centre,
        DrawSegment::ABSOLUTE_CENTRE,
        ranges,
        (available - width_absolute_centre) / 2,
        0,
        width_absolute_centre,
    );
}
unsafe fn format_draw_right(
    output: &mut ScreenWriter,
    available: u32,
    output_x: u32,
    output_y: u32,
    left: &mut Screen,
    centre: &mut Screen,
    right: &mut Screen,
    absolute_centre: &mut Screen,
    list: &mut Screen,
    list_left: &mut Screen,
    list_right: &mut Screen,
    after: &mut Screen,
    mut focus_start: i32,
    mut focus_end: i32,
    ranges: &mut FormatDrawRanges,
) {
    let mut width_left = left.cursor_x;
    let mut width_centre = centre.cursor_x;
    let mut width_right = right.cursor_x;
    let mut width_absolute_centre = absolute_centre.cursor_x;
    let mut width_list = list.cursor_x;
    let mut width_after = after.cursor_x;
    while width_left + width_centre + width_right + width_list + width_after > available {
        if width_centre > 0 {
            width_centre = width_centre - 1;
        } else if width_list > 0 {
            width_list = width_list - 1;
        } else if width_right > 0 {
            width_right = width_right - 1;
        } else if width_after > 0 {
            width_after = width_after - 1;
        } else {
            width_left = width_left - 1;
        }
    }
    if width_list == 0 {
        let mut writer = ScreenWriter::start(right);
        screen_write_fast_copy(&mut writer, after, 0, 0, width_after, 1);
        writer.finish();
        format_draw_none(output, available, output_x, output_y, left, centre, right, absolute_centre, ranges);
        return;
    }
    format_draw_put(output, output_x, output_y, left, DrawSegment::LEFT, ranges, 0, 0, width_left);
    format_draw_put(
        output,
        output_x,
        output_y,
        after,
        DrawSegment::AFTER,
        ranges,
        available - width_after,
        after.cursor_x - width_after,
        width_after,
    );
    format_draw_put(
        output,
        output_x,
        output_y,
        right,
        DrawSegment::RIGHT,
        ranges,
        available - width_right - width_list - width_after,
        0,
        width_right,
    );
    let right_block = width_right + width_list + width_after;
    format_draw_put(
        output,
        output_x,
        output_y,
        centre,
        DrawSegment::CENTRE,
        ranges,
        width_left + (available - right_block - width_left) / 2 - width_centre / 2,
        centre.cursor_x / 2 - width_centre / 2,
        width_centre,
    );
    if focus_start == -1 || focus_end == -1 {
        focus_end = 0;
        focus_start = focus_end;
    }
    format_draw_put_list(
        output,
        output_x,
        output_y,
        available - width_list - width_after,
        width_list,
        list,
        list_left,
        list_right,
        focus_start,
        focus_end,
        ranges,
    );
    if width_absolute_centre > available {
        width_absolute_centre = available;
    }
    format_draw_put(
        output,
        output_x,
        output_y,
        absolute_centre,
        DrawSegment::ABSOLUTE_CENTRE,
        ranges,
        (available - width_absolute_centre) / 2,
        0,
        width_absolute_centre,
    );
}
unsafe fn format_draw_absolute_centre(
    output: &mut ScreenWriter,
    available: u32,
    output_x: u32,
    output_y: u32,
    left: &mut Screen,
    centre: &mut Screen,
    right: &mut Screen,
    absolute_centre: &mut Screen,
    list: &mut Screen,
    list_left: &mut Screen,
    list_right: &mut Screen,
    after: &mut Screen,
    mut focus_start: i32,
    mut focus_end: i32,
    ranges: &mut FormatDrawRanges,
) {
    let mut width_left = left.cursor_x;
    let mut width_centre = centre.cursor_x;
    let mut width_right = right.cursor_x;
    let mut width_absolute_centre = absolute_centre.cursor_x;
    let mut width_list = list.cursor_x;
    let mut width_after = after.cursor_x;
    while width_left + width_centre + width_right > available {
        if width_centre > 0 {
            width_centre = width_centre - 1;
        } else if width_right > 0 {
            width_right = width_right - 1;
        } else {
            width_left = width_left - 1;
        }
    }
    while width_list + width_after + width_absolute_centre > available {
        if width_list > 0 {
            width_list = width_list - 1;
        } else if width_after > 0 {
            width_after = width_after - 1;
        } else {
            width_absolute_centre = width_absolute_centre - 1;
        }
    }
    format_draw_put(output, output_x, output_y, left, DrawSegment::LEFT, ranges, 0, 0, width_left);
    format_draw_put(
        output,
        output_x,
        output_y,
        right,
        DrawSegment::RIGHT,
        ranges,
        available - width_right,
        right.cursor_x - width_right,
        width_right,
    );
    let middle = width_left + (available - width_right - width_left) / 2;
    // The centre block can start left of column 0. C stores that column as
    // u32; screen_write_cursormove then clamps the translated coordinate.
    // A wide centre segment can start left of the available space.
    let centre_at = middle.wrapping_sub(width_centre);
    format_draw_put(output, output_x, output_y, centre, DrawSegment::CENTRE, ranges, centre_at, 0, width_centre);
    if focus_start == -1 || focus_end == -1 {
        focus_end = (list.cursor_x / 2) as i32;
        focus_start = focus_end;
    }
    let mut absolute_centre_offset = (available - width_list - width_absolute_centre) / 2;
    format_draw_put(
        output,
        output_x,
        output_y,
        absolute_centre,
        DrawSegment::ABSOLUTE_CENTRE,
        ranges,
        absolute_centre_offset,
        0,
        width_absolute_centre,
    );
    absolute_centre_offset += width_absolute_centre;
    format_draw_put_list(
        output,
        output_x,
        output_y,
        absolute_centre_offset,
        width_list,
        list,
        list_left,
        list_right,
        focus_start,
        focus_end,
        ranges,
    );
    absolute_centre_offset += width_list;
    format_draw_put(
        output,
        output_x,
        output_y,
        after,
        DrawSegment::AFTER,
        ranges,
        absolute_centre_offset,
        0,
        width_after,
    );
}
fn format_leading_hashes(expanded: &[u8], start: usize) -> (usize, u32, u32) {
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
    if count % 2 == 0 {
        return (start + count as usize, count, count / 2);
    }
    (start + count as usize - 1, count, count / 2)
}
unsafe fn format_draw_many(writer: &mut ScreenWriter, style: &mut Style, character: u8, count: u32) {
    style
        .cell
        .character = Utf8Char::from_byte(character);
    for _ in 0..count {
        screen_write_cell(writer, &style.cell);
    }
}
pub unsafe fn format_draw(
    output: &mut ScreenWriter,
    base: &Cell,
    available: u32,
    expanded: &[u8],
    mut output_ranges: Option<&mut StyleRanges>,
    default_colours: bool,
) {
    const SEGMENT_NAMES: [&str; 8] =
        ["LEFT", "CENTRE", "RIGHT", "ABSOLUTE_CENTRE", "LIST", "LIST_LEFT", "LIST_RIGHT", "AFTER"];
    let expanded = c_string_bytes(expanded);
    let mut current = DrawSegment::LEFT;
    let mut last = DrawSegment::LEFT;
    let mut screens: [Screen; 8] = ::core::array::from_fn(|_| Screen::default());
    let hyperlinks = (&*output.screen)
        .hyperlinks
        .clone();
    // SAFETY: status lines are drawn on a role thread whose root is installed, and
    // `core` does not outlive this call.
    let core = crate::app::core::current_core().state();
    let output_x = (*output.screen).cursor_x;
    let output_y = (*output.screen).cursor_y;
    let mut width: [u32; 8] = [0; 8];
    let mut map = [
        DrawSegment::LEFT,
        DrawSegment::LEFT,
        DrawSegment::CENTRE,
        DrawSegment::RIGHT,
        DrawSegment::ABSOLUTE_CENTRE,
    ];
    let mut focus_start: i32 = -1;
    let mut focus_end: i32 = -1;
    let mut list_state: i32 = -1;
    let mut fill: Option<Colour> = None;
    let mut even = false;
    let mut list_align: Align = Align::Default;
    let mut current_default = *base;
    let mut base_default = *base;
    let mut style = Style::from(current_default);
    let mut current_range: Option<FormatDrawRange> = None;
    let mut ranges = FormatDrawRanges::new();
    crate::log_debug!("format_draw: {}", LogBytes(expanded));
    for screen in &mut screens {
        // A C string larger than u32::MAX truncates its grid width in tmux.
        screen.init(expanded.len() as u32, 1, 0);
    }
    let mut writers: Vec<_> = screens
        .iter_mut()
        .map(|screen| unsafe { ScreenWriter::start(screen) })
        .collect();
    for writer in &mut writers {
        screen_write_clearendofline(writer, current_default.background);
    }
    let mut index = 0;
    '_out: {
        while index < expanded.len() {
            let next = expanded
                .get(index + 1)
                .copied();
            if expanded[index] == b'#' && next != Some(b'[') && next.is_some() {
                let (_, hash_count, hash_width) = format_leading_hashes(expanded, index);
                even = hash_count % 2 == 0;
                if expanded.get(index + hash_count as usize) != Some(&b'[') {
                    index += hash_count as usize;
                    width[current.0 as usize] += hash_width;
                    format_draw_many(&mut writers[current.0 as usize], &mut style, b'#', hash_width);
                } else {
                    if even {
                        index += hash_count as usize + 1;
                    } else {
                        index += hash_count as usize - 1;
                    }
                    if style.ignore {
                        continue;
                    }
                    format_draw_many(&mut writers[current.0 as usize], &mut style, b'#', hash_count / 2);
                    width[current.0 as usize] += hash_count / 2;
                    if even {
                        style
                            .cell
                            .character = Utf8Char::from_byte(b'[');
                        screen_write_cell(&mut writers[current.0 as usize], &style.cell);
                        width[current.0 as usize] += 1;
                    }
                }
            } else if expanded[index] != b'#' || next != Some(b'[') || style.ignore {
                let mut more = style
                    .cell
                    .character
                    .open(expanded[index]);
                if more == Utf8DecodeStatus::UTF8_MORE {
                    loop {
                        index += 1;
                        if index == expanded.len() || more != Utf8DecodeStatus::UTF8_MORE {
                            break;
                        }
                        more = style
                            .cell
                            .character
                            .append(expanded[index]);
                    }
                    if more != Utf8DecodeStatus::UTF8_DONE {
                        index -= style
                            .cell
                            .character
                            .decoded_len();
                    }
                }
                if more != Utf8DecodeStatus::UTF8_DONE {
                    let Some(&byte) = expanded.get(index) else {
                        break;
                    };
                    if !(0x20..=0x7e).contains(&byte) {
                        index += 1;
                        continue;
                    }
                    style
                        .cell
                        .character = Utf8Char::from_byte(byte);
                    index += 1;
                }
                screen_write_cell(&mut writers[current.0 as usize], &style.cell);
                width[current.0 as usize] += u32::from(
                    style
                        .cell
                        .character
                        .width(),
                );
            } else {
                let Some(end) = format_skip_bytes(None, expanded, index + 2, b"]") else {
                    crate::log_debug!("format_draw: no terminating ] at '{}'", LogBytes(&expanded[index + 2..]),);
                    ranges.clear();
                    drop(current_range.take());
                    break '_out;
                };
                let style_bytes = &expanded[index + 2..end];
                let saved_style = style;
                if core
                    .with_style_hyperlinks(|links| style.parse(links, current_default, style_bytes))
                    .is_err()
                {
                    crate::log_debug!("format_draw: invalid style '{}'", LogBytes(style_bytes));
                    index = end + 1;
                } else {
                    crate::log_debug!(
                        "format_draw: style '{}' -> '{}'",
                        LogBytes(style_bytes),
                        LogBytes(&core.with_style_hyperlinks(|links| style.to_bytes(links))),
                    );
                    if default_colours {
                        style
                            .cell
                            .background = base_default.background;
                        style
                            .cell
                            .foreground = base_default.foreground;
                    }
                    style
                        .cell
                        .link = match (
                        core.with_style_hyperlinks(|links| style.hyperlink(links)),
                        hyperlinks.as_ref(),
                    ) {
                        (Some(target), Some(hyperlinks)) => hyperlinks.put(target.uri(), Some(target.uri())),
                        _ => None,
                    };
                    if style.fill != Colour::Default {
                        fill = Some(style.fill);
                    }
                    if style.default_type == DefaultType::Push {
                        current_default = saved_style.cell;
                        style.default_type = DefaultType::Base;
                    } else if style.default_type == DefaultType::Pop {
                        current_default = base_default;
                        style.default_type = DefaultType::Base;
                    } else if style.default_type == DefaultType::Set {
                        base_default = saved_style.cell;
                        current_default = saved_style.cell;
                        style.default_type = DefaultType::Base;
                    }
                    match style.list {
                        List::On => {
                            if list_state != 0 {
                                current_range = None;
                                list_state = 0;
                                list_align = style.align;
                            }
                            if focus_start != -1 && focus_end == -1 {
                                focus_end = writers[DrawSegment::LIST.0 as usize]
                                    .screen
                                    .cursor_x as i32;
                            }
                            current = DrawSegment::LIST;
                        }
                        List::Focus => {
                            if list_state == 0 && focus_start == -1 {
                                focus_start = writers[DrawSegment::LIST.0 as usize]
                                    .screen
                                    .cursor_x as i32;
                            }
                        }
                        List::Off => {
                            if list_state == 0 {
                                current_range = None;
                                if focus_start != -1 && focus_end == -1 {
                                    focus_end = writers[DrawSegment::LIST.0 as usize]
                                        .screen
                                        .cursor_x as i32;
                                }
                                map[list_align as usize] = DrawSegment::AFTER;
                                if list_align == Align::Left {
                                    map[Align::Default as usize] = DrawSegment::AFTER;
                                }
                                list_state = 1;
                            }
                            current = map[style.align as usize];
                        }
                        List::LeftMarker => {
                            if list_state == 0
                                && writers[DrawSegment::LIST_LEFT.0 as usize]
                                    .screen
                                    .cursor_x
                                    == 0
                            {
                                current_range = None;
                                if focus_start != -1 && focus_end == -1 {
                                    focus_end = -1;
                                    focus_start = focus_end;
                                }
                                current = DrawSegment::LIST_LEFT;
                            }
                        }
                        List::RightMarker => {
                            if list_state == 0
                                && writers[DrawSegment::LIST_RIGHT.0 as usize]
                                    .screen
                                    .cursor_x
                                    == 0
                            {
                                current_range = None;
                                if focus_start != -1 && focus_end == -1 {
                                    focus_end = -1;
                                    focus_start = focus_end;
                                }
                                current = DrawSegment::LIST_RIGHT;
                            }
                        }
                    }
                    if current != last {
                        crate::log_debug!(
                            "format_draw: change {} -> {}",
                            SEGMENT_NAMES[last.0 as usize],
                            SEGMENT_NAMES[current.0 as usize],
                        );
                        last = current;
                    }
                    if output_ranges.is_some() {
                        let range_changed = current_range
                            .as_ref()
                            .is_some_and(|range| !format_is_type(range, &style));
                        if range_changed {
                            let mut range = current_range
                                .take()
                                .expect("changed range is present");
                            if writers[current.0 as usize]
                                .screen
                                .cursor_x
                                != range.start
                            {
                                range.end = writers[current.0 as usize]
                                    .screen
                                    .cursor_x;
                                ranges.push(range);
                            }
                        }
                        if current_range.is_none() && style.range_type != RangeType::None {
                            current_range = Some(FormatDrawRange {
                                segment: current,
                                start: writers[current.0 as usize]
                                    .screen
                                    .cursor_x,
                                end: 0,
                                range_type: style.range_type,
                                range_argument: style.range_argument,
                                range_string: style.range_string,
                            });
                        }
                    }
                    index = end + 1;
                }
            }
        }
        drop(current_range.take());
        for (i, writer) in writers
            .iter_mut()
            .enumerate()
        {
            writer.finish();
            crate::log_debug!("format_draw: width {} is {}", SEGMENT_NAMES[i], width[i]);
        }
        drop(writers);
        if focus_start != -1 && focus_end != -1 {
            crate::log_debug!("format_draw: focus {focus_start}-{focus_end}");
        }
        for range in &ranges {
            crate::log_debug!(
                "format_draw: range {}|{} is {} {}-{}",
                range.range_type as i32,
                range.range_argument,
                SEGMENT_NAMES[range
                    .segment
                    .0 as usize],
                range.start,
                range.end,
            );
        }
        if let Some(fill) = fill {
            let mut cell = grid_default_cell;
            cell.background = fill;
            for _ in 0..available {
                screen_write_putc(output, &cell, b' ');
            }
        }
        let [left, centre, right, absolute_centre, list, list_left, list_right, after] = &mut screens;
        match list_align {
            Align::Default => {
                format_draw_none(
                    output,
                    available,
                    output_x,
                    output_y,
                    left,
                    centre,
                    right,
                    absolute_centre,
                    &mut ranges,
                );
            }
            Align::Left => {
                format_draw_left(
                    output,
                    available,
                    output_x,
                    output_y,
                    left,
                    centre,
                    right,
                    absolute_centre,
                    list,
                    list_left,
                    list_right,
                    after,
                    focus_start,
                    focus_end,
                    &mut ranges,
                );
            }
            Align::Centre => {
                format_draw_centre(
                    output,
                    available,
                    output_x,
                    output_y,
                    left,
                    centre,
                    right,
                    absolute_centre,
                    list,
                    list_left,
                    list_right,
                    after,
                    focus_start,
                    focus_end,
                    &mut ranges,
                );
            }
            Align::Right => {
                format_draw_right(
                    output,
                    available,
                    output_x,
                    output_y,
                    left,
                    centre,
                    right,
                    absolute_centre,
                    list,
                    list_left,
                    list_right,
                    after,
                    focus_start,
                    focus_end,
                    &mut ranges,
                );
            }
            Align::AbsoluteCentre => {
                format_draw_absolute_centre(
                    output,
                    available,
                    output_x,
                    output_y,
                    left,
                    centre,
                    right,
                    absolute_centre,
                    list,
                    list_left,
                    list_right,
                    after,
                    focus_start,
                    focus_end,
                    &mut ranges,
                );
            }
        }
        if let Some(output_ranges) = output_ranges.as_deref_mut() {
            for range in ranges.drain(..) {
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
                        crate::log_debug!("format_draw: range left at {}-{}", range.start, range.end);
                    }
                    RangeType::Right => {
                        crate::log_debug!("format_draw: range right at {}-{}", range.start, range.end);
                    }
                    RangeType::Pane => {
                        crate::log_debug!(
                            "format_draw: range pane|%{} at {}-{}",
                            range.range_argument,
                            range.start,
                            range.end,
                        );
                    }
                    RangeType::Window => {
                        crate::log_debug!(
                            "format_draw: range window|{} at {}-{}",
                            range.range_argument,
                            range.start,
                            range.end,
                        );
                    }
                    RangeType::Session => {
                        crate::log_debug!(
                            "format_draw: range session|${} at {}-{}",
                            range.range_argument,
                            range.start,
                            range.end,
                        );
                    }
                    RangeType::User => {
                        crate::log_debug!(
                            "format_draw: range user|{} at {}-{}",
                            range.range_argument,
                            range.start,
                            range.end,
                        );
                    }
                    RangeType::Control => {
                        crate::log_debug!(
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
    for screen in &mut screens {
        screen.free();
    }
    screen_write_cursormove(output, Some(output_x), Some(output_y), false);
}
pub fn format_width(expanded: &[u8]) -> u32 {
    let expanded = c_string_bytes(expanded);
    let mut index = 0;
    let mut width = 0;
    let mut character = Utf8Char::EMPTY;
    while index < expanded.len() {
        if expanded[index] == b'#' {
            let (after_hashes, _, leading_width) = format_leading_hashes(expanded, index);
            width += leading_width;
            index = after_hashes;
            if expanded.get(index) == Some(&b'#') {
                let Some(end) = format_skip_bytes(None, expanded, index + 2, b"]") else {
                    return 0;
                };
                index = end + 1;
            }
            continue;
        }

        let mut state = character.open(expanded[index]);
        if state == Utf8DecodeStatus::UTF8_MORE {
            loop {
                index += 1;
                if index == expanded.len() || state != Utf8DecodeStatus::UTF8_MORE {
                    break;
                }
                state = character.append(expanded[index]);
            }
            if state == Utf8DecodeStatus::UTF8_DONE {
                width += u32::from(character.width());
            }
        } else {
            if expanded[index].is_ascii_graphic() || expanded[index] == b' ' {
                width += 1;
            }
            index += 1;
        }
    }
    width
}
pub fn format_trim_left(expanded: &[u8], limit: u32) -> BString {
    let expanded = c_string_bytes(expanded);
    let mut output = Vec::with_capacity(expanded.len());
    let mut index = 0;
    let mut width = 0;
    let mut character = Utf8Char::EMPTY;
    while index < expanded.len() && width < limit {
        if expanded[index] == b'#' {
            let (after_hashes, hash_count, leading_width) = format_leading_hashes(expanded, index);
            let copy_width = leading_width.min(limit - width);
            if copy_width != 0 {
                let bytes = if hash_count == 1 { 1 } else { 2 * copy_width };
                output.extend(std::iter::repeat_n(b'#', bytes as usize));
                width += copy_width;
            }
            index = after_hashes;
            if expanded.get(index) != Some(&b'#') {
                continue;
            }
            let Some(end) = format_skip_bytes(None, expanded, index + 2, b"]") else {
                break;
            };
            output.extend_from_slice(&expanded[index..=end]);
            index = end + 1;
            continue;
        }

        let mut state = character.open(expanded[index]);
        if state == Utf8DecodeStatus::UTF8_MORE {
            loop {
                index += 1;
                if index == expanded.len() || state != Utf8DecodeStatus::UTF8_MORE {
                    break;
                }
                state = character.append(expanded[index]);
            }
            if state == Utf8DecodeStatus::UTF8_DONE {
                if width + u32::from(character.width()) <= limit {
                    output.extend_from_slice(character.as_bytes());
                }
                width += u32::from(character.width());
            } else {
                index = index - character.decoded_len() + 1;
            }
        } else {
            let byte = expanded[index];
            if byte.is_ascii_graphic() || byte == b' ' {
                if width < limit {
                    output.push(byte);
                }
                width += 1;
            }
            index += 1;
        }
    }
    BString::from(output)
}
pub fn format_trim_right(expanded: &[u8], limit: u32) -> BString {
    let expanded = c_string_bytes(expanded);
    let total_width = format_width(expanded);
    if total_width <= limit {
        return BString::from(expanded);
    }

    let skip = total_width - limit;
    let mut output = Vec::with_capacity(expanded.len());
    let mut index = 0;
    let mut width = 0;
    let mut character = Utf8Char::EMPTY;
    while index < expanded.len() {
        if expanded[index] == b'#' {
            let (after_hashes, hash_count, leading_width) = format_leading_hashes(expanded, index);
            let copy_width = if width <= skip && skip - width >= leading_width {
                0
            } else if width <= skip {
                leading_width - (skip - width)
            } else {
                leading_width
            };
            if copy_width != 0 {
                let bytes = if hash_count == 1 { 1 } else { 2 * copy_width };
                output.extend(std::iter::repeat_n(b'#', bytes as usize));
            }
            width += leading_width;
            index = after_hashes;
            if expanded.get(index) != Some(&b'#') {
                continue;
            }
            let Some(end) = format_skip_bytes(None, expanded, index + 2, b"]") else {
                break;
            };
            output.extend_from_slice(&expanded[index..=end]);
            index = end + 1;
            continue;
        }

        let mut state = character.open(expanded[index]);
        if state == Utf8DecodeStatus::UTF8_MORE {
            loop {
                index += 1;
                if index == expanded.len() || state != Utf8DecodeStatus::UTF8_MORE {
                    break;
                }
                state = character.append(expanded[index]);
            }
            if state == Utf8DecodeStatus::UTF8_DONE {
                if width >= skip {
                    output.extend_from_slice(character.as_bytes());
                }
                width += u32::from(character.width());
            } else {
                index = index - character.decoded_len() + 1;
            }
        } else {
            let byte = expanded[index];
            if byte.is_ascii_graphic() || byte == b' ' {
                if width >= skip {
                    output.push(byte);
                }
                width += 1;
            }
            index += 1;
        }
    }
    BString::from(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style_range_at(range_type: RangeType, range_argument: u32, start: u32, end: u32) -> StyleRange {
        StyleRange {
            range_type,
            range_argument,
            range_string: RangeString::default(),
            start,
            end,
        }
    }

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

    #[test]
    fn style_ranges_are_half_open_and_keep_drawing_order() {
        let mut ranges = StyleRanges::default();
        assert!(
            ranges
                .get_range(0)
                .is_none()
        );

        ranges.push(style_range_at(RangeType::Window, 1, 2, 6));
        ranges.push(style_range_at(RangeType::Pane, 2, 4, 8));

        assert!(
            ranges
                .get_range(1)
                .is_none()
        );
        assert_eq!(
            ranges
                .get_range(2)
                .map(|range| range.range_argument),
            Some(1)
        );
        assert_eq!(
            ranges
                .get_range(5)
                .map(|range| range.range_argument),
            Some(1)
        );
        assert_eq!(
            ranges
                .get_range(6)
                .map(|range| range.range_argument),
            Some(2)
        );
        assert!(
            ranges
                .get_range(8)
                .is_none()
        );

        let copied = ranges
            .get_range(4)
            .copied()
            .expect("overlapping range");
        ranges.clear();
        assert_eq!(copied.range_argument, 1);
        assert!(
            ranges
                .get_range(4)
                .is_none()
        );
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

    #[test]
    fn width_and_trimming_preserve_style_markers() {
        let text = b"#[bold]abcdef";
        assert_eq!(format_width(text), 6);
        assert_eq!(format_trim_left(text, 3), b"#[bold]abc");
        assert_eq!(format_trim_right(text, 3), b"#[bold]def");
        assert_eq!(format_width(b"##[x]"), 4);
    }
}
