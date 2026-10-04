use crate::app::log::LogBytes;
use crate::format::format_skip_bytes;
use crate::geometry::Point;
use crate::platform::bytes::c_string_bytes;
pub use crate::terminal::screen::Screen;
pub use crate::terminal::screen_write::ScreenWriter;
use bstr::BString;

use crate::terminal::colour::Colour;
pub use crate::terminal::grid::Cell;
use crate::terminal::grid::GRID_DEFAULT_CELL;

use crate::terminal::style::{Align, DefaultType, List, RangeString, RangeType, Style};

pub use crate::terminal::utf8::Utf8DecodeStatus;
use crate::terminal::utf8::{Utf8Char, Utf8State};
/// Cached text and mouse ranges for one rendered status line.
#[derive(Default)]
pub struct StyleLine {
    expanded: Option<BString>,
    ranges: StyleRanges,
}

impl StyleLine {
    pub(crate) fn new(expanded: BString, ranges: StyleRanges) -> Self {
        Self {
            expanded: Some(expanded),
            ranges,
        }
    }

    pub(crate) fn expanded(&self) -> Option<&BString> {
        self.expanded
            .as_ref()
    }

    pub(crate) fn ranges(&self) -> &StyleRanges {
        &self.ranges
    }

    pub(crate) fn ranges_mut(&mut self) -> &mut StyleRanges {
        &mut self.ranges
    }

    /// Commits the format only after its new ranges have been drawn.
    pub(crate) fn cache_expanded(&mut self, expanded: Option<BString>) {
        self.expanded = expanded;
    }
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
impl FormatDrawRange {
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
type FormatDrawRanges = Vec<FormatDrawRange>;
#[derive(PartialEq, Eq)]
enum ListState {
    NotStarted,
    Active,
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawSegment(u32);
impl DrawSegment {
    pub const LEFT: Self = Self(0);
    pub const CENTRE: Self = Self(1);
    pub const RIGHT: Self = Self(2);
    pub const ABSOLUTE_CENTRE: Self = Self(3);
    pub const LIST: Self = Self(4);
    pub const LIST_LEFT: Self = Self(5);
    pub const LIST_RIGHT: Self = Self(6);
    pub const AFTER: Self = Self(7);

    /// The segment's slot in the drawing screens, widths and log names.
    const fn index(self) -> usize {
        self.0 as usize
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

/// Composes segments while translating their mouse ranges into the same output coordinates.
struct FormatDrawOutput<'draw, 'screen> {
    writer: &'draw mut ScreenWriter<'screen>,
    origin: Point,
    available: u32,
    ranges: &'draw mut FormatDrawRanges,
}

impl FormatDrawOutput<'_, '_> {
    fn put(&mut self, source: &mut Screen, segment: DrawSegment, offset: u32, start: u32, width: u32) {
        let origin = self.origin;
        self.writer
            .cursor_move(format_cursor_column(origin.x, offset), Some(origin.y), false);
        self.writer
            .fast_copy(source, start, 0, width, 1);
        format_update_ranges(self.ranges, segment, offset, start, width);
    }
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
            let mut writer = ScreenWriter::start(
                self.writer
                    .core(),
                &mut *left,
            );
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
            let mut writer = ScreenWriter::start(
                self.writer
                    .core(),
                &mut *centre,
            );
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
            let mut writer = ScreenWriter::start(
                self.writer
                    .core(),
                &mut *right,
            );
            writer.fast_copy(after, 0, 0, width_after, 1);
            writer.finish();
            drop(writer);
            self.without_list(screens);
            return;
        }
        self.put(left, DrawSegment::LEFT, 0, 0, width_left);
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
    if count.is_multiple_of(2) {
        return (start + count as usize, count, count / 2);
    }
    (start + count as usize - 1, count, count / 2)
}
fn draw_repeated_character(writer: &mut ScreenWriter, style: &mut Style, character: u8, count: u32) {
    style
        .cell
        .character = Utf8Char::from_byte(character);
    for _ in 0..count {
        writer.write_cell(&style.cell);
    }
}
pub fn format_draw(
    output: &mut ScreenWriter,
    base: &Cell,
    available: u32,
    expanded: &[u8],
    output_ranges: Option<&mut StyleRanges>,
    default_colours: bool,
) {
    const SEGMENT_NAMES: [&str; 8] =
        ["LEFT", "CENTRE", "RIGHT", "ABSOLUTE_CENTRE", "LIST", "LIST_LEFT", "LIST_RIGHT", "AFTER"];
    let expanded = c_string_bytes(expanded);
    let mut current = DrawSegment::LEFT;
    let mut last = DrawSegment::LEFT;
    let mut screens: [Screen; 8] = std::array::from_fn(|_| Screen::default());
    let hyperlinks = output
        .screen()
        .hyperlinks()
        .cloned();
    let core = output.core();
    let origin = output
        .screen()
        .cursor();
    let mut width: [u32; 8] = [0; 8];
    let mut map = [
        DrawSegment::LEFT,
        DrawSegment::LEFT,
        DrawSegment::CENTRE,
        DrawSegment::RIGHT,
        DrawSegment::ABSOLUTE_CENTRE,
    ];
    let mut focus_start: Option<u32> = None;
    let mut focus_end: Option<u32> = None;
    let mut list_state = ListState::NotStarted;
    let mut fill: Option<Colour> = None;
    let mut list_align: Align = Align::Default;
    let mut current_default = *base;
    let mut base_default = *base;
    let mut style = Style::from(current_default);
    let mut current_range: Option<FormatDrawRange> = None;
    let mut ranges = FormatDrawRanges::new();
    crate::log_debug!("format_draw: {}", LogBytes(expanded));
    for screen in &mut screens {
        // A C string larger than u32::MAX truncates its grid width in tmux.
        screen.init(core, expanded.len() as u32, 1, 0);
    }
    let mut index = 0;
    '_out: {
        let mut writers: Vec<_> = screens
            .iter_mut()
            .map(|screen| ScreenWriter::start(core, screen))
            .collect();
        for writer in &mut writers {
            writer.clear_end_of_line(current_default.background);
        }
        while index < expanded.len() {
            let next = expanded
                .get(index + 1)
                .copied();
            if expanded[index] == b'#' && next != Some(b'[') && next.is_some() {
                let (_, hash_count, hash_width) = format_leading_hashes(expanded, index);
                let even = hash_count % 2 == 0;
                if expanded.get(index + hash_count as usize) != Some(&b'[') {
                    index += hash_count as usize;
                    width[current.index()] += hash_width;
                    draw_repeated_character(&mut writers[current.index()], &mut style, b'#', hash_width);
                } else {
                    if even {
                        index += hash_count as usize + 1;
                    } else {
                        index += hash_count as usize - 1;
                    }
                    if style.ignore {
                        continue;
                    }
                    draw_repeated_character(&mut writers[current.index()], &mut style, b'#', hash_count / 2);
                    width[current.index()] += hash_count / 2;
                    if even {
                        style
                            .cell
                            .character = Utf8Char::from_byte(b'[');
                        writers[current.index()].write_cell(&style.cell);
                        width[current.index()] += 1;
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
                            .append(core.utf8(), expanded[index]);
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
                writers[current.index()].write_cell(&style.cell);
                width[current.index()] += u32::from(
                    style
                        .cell
                        .character
                        .width(),
                );
            } else {
                let Some(end) = format_skip_bytes(None, expanded, index + 2, b"]") else {
                    crate::log_debug!("format_draw: no terminating ] at '{}'", LogBytes(&expanded[index + 2..]),);
                    ranges.clear();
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
                    if focus_start.is_some()
                        && focus_end.is_none()
                        && (style.list == List::On || style.list == List::Off && list_state == ListState::Active)
                    {
                        focus_end = Some(
                            writers[DrawSegment::LIST.index()]
                                .screen()
                                .cursor_x(),
                        );
                    }
                    match style.list {
                        List::On => {
                            if list_state != ListState::Active {
                                current_range = None;
                                list_state = ListState::Active;
                                list_align = style.align;
                            }
                            current = DrawSegment::LIST;
                        }
                        List::Focus => {
                            if list_state == ListState::Active && focus_start.is_none() {
                                focus_start = Some(
                                    writers[DrawSegment::LIST.index()]
                                        .screen()
                                        .cursor_x(),
                                );
                            }
                        }
                        List::Off => {
                            if list_state == ListState::Active {
                                current_range = None;
                                map[list_align as usize] = DrawSegment::AFTER;
                                if list_align == Align::Left {
                                    map[Align::Default as usize] = DrawSegment::AFTER;
                                }
                                list_state = ListState::Finished;
                            }
                            current = map[style.align as usize];
                        }
                        List::LeftMarker | List::RightMarker => {
                            let marker = if style.list == List::LeftMarker {
                                DrawSegment::LIST_LEFT
                            } else {
                                DrawSegment::LIST_RIGHT
                            };
                            if list_state == ListState::Active
                                && writers[marker.index()]
                                    .screen()
                                    .cursor_x()
                                    == 0
                            {
                                current_range = None;
                                if focus_end.is_none() {
                                    focus_start = None;
                                }
                                current = marker;
                            }
                        }
                    }
                    if current != last {
                        crate::log_debug!(
                            "format_draw: change {} -> {}",
                            SEGMENT_NAMES[last.index()],
                            SEGMENT_NAMES[current.index()],
                        );
                        last = current;
                    }
                    if output_ranges.is_some() {
                        let range_changed = current_range
                            .as_ref()
                            .is_some_and(|range| !range.matches_style(&style));
                        if range_changed {
                            let mut range = current_range
                                .take()
                                .expect("changed range is present");
                            if writers[current.index()]
                                .screen()
                                .cursor_x()
                                != range.start
                            {
                                range.end = writers[current.index()]
                                    .screen()
                                    .cursor_x();
                                ranges.push(range);
                            }
                        }
                        if current_range.is_none() && style.range_type != RangeType::None {
                            current_range = Some(FormatDrawRange {
                                segment: current,
                                start: writers[current.index()]
                                    .screen()
                                    .cursor_x(),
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
        for (i, writer) in writers
            .iter_mut()
            .enumerate()
        {
            writer.finish();
            crate::log_debug!("format_draw: width {} is {}", SEGMENT_NAMES[i], width[i]);
        }
        drop(writers);
        let focus = focus_start.zip(focus_end);
        if let Some((focus_start, focus_end)) = focus {
            crate::log_debug!("format_draw: focus {focus_start}-{focus_end}");
        }
        for range in &ranges {
            crate::log_debug!(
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
        if let Some(fill) = fill {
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
            ranges: &mut ranges,
        };
        match list_align {
            Align::Default => destination.without_list(&mut screens),
            Align::Left => destination.left(&mut screens, focus),
            Align::Centre => destination.centre(&mut screens, focus),
            Align::Right => destination.right(&mut screens, focus),
            Align::AbsoluteCentre => destination.absolute_centre(&mut screens, focus),
        }
        if let Some(output_ranges) = output_ranges {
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
    output.cursor_move(Some(origin.x), Some(origin.y), false);
}
pub(crate) fn format_width(utf8: &Utf8State, expanded: &[u8]) -> u32 {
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

        if let Some((state, consumed)) = decode_utf8(utf8, &expanded[index..], &mut character) {
            index += consumed;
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
pub(crate) fn format_trim_left(utf8: &Utf8State, expanded: &[u8], limit: u32) -> BString {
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

        if let Some((state, consumed)) = decode_utf8(utf8, &expanded[index..], &mut character) {
            index += consumed;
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
                output.push(byte);
                width += 1;
            }
            index += 1;
        }
    }
    BString::from(output)
}
pub(crate) fn format_trim_right(utf8: &Utf8State, expanded: &[u8], limit: u32) -> BString {
    let expanded = c_string_bytes(expanded);
    let total_width = format_width(utf8, expanded);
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

        if let Some((state, consumed)) = decode_utf8(utf8, &expanded[index..], &mut character) {
            index += consumed;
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

// Keep multibyte consumption identical across width and both trimming directions.
fn decode_utf8(utf8: &Utf8State, text: &[u8], character: &mut Utf8Char) -> Option<(Utf8DecodeStatus, usize)> {
    let mut state = character.open(text[0]);
    if state != Utf8DecodeStatus::UTF8_MORE {
        return None;
    }
    let mut consumed = 1;
    while consumed < text.len() && state == Utf8DecodeStatus::UTF8_MORE {
        state = character.append(utf8, text[consumed]);
        consumed += 1;
    }
    Some((state, consumed))
}

#[cfg(test)]
mod tests {
    use super::*;

    mod segment_slots {
        use super::*;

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
    }

    mod range_identity {
        use super::*;

        /// Given ranges of each kind, when compared to a style, then only that kind's identity fields matter.
        #[test]
        fn range_kinds_choose_their_identity_fields() {
            // Given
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

                // When / Then
                assert!(range.matches_style(&style), "equal identity for {kind:?}");
                style.range_argument = 1;
                assert_eq!(
                    range.matches_style(&style),
                    !matches!(kind, RangeType::Pane | RangeType::Window | RangeType::Session),
                    "argument for {kind:?}",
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
    }

    mod translated_columns {
        use super::*;

        /// Given a centre offset left of zero, when translated, then C's sentinel and origin addition remain.
        #[test]
        fn negative_offsets_translate_before_cursor_clamping() {
            // Given / When / Then
            assert_eq!(format_cursor_column(0, u32::MAX), None);
            assert_eq!(format_cursor_column(2, u32::MAX), Some(1));
            assert_eq!(format_cursor_column(2, u32::MAX - 1), Some(0));
            assert_eq!(format_cursor_column(2, 3), Some(5));
        }
    }

    mod screen_drawing {
        use super::*;
        use crate::geometry::Point;
        use crate::terminal::screen_write::test_support::ScreenOptions;

        /// Given escaped hash runs, when drawn, then repetition and an escaped style opener emit literal cells.
        #[test]
        fn hash_runs_draw_repeated_cells_and_literal_style_openers() {
            // Given
            let options = ScreenOptions::install();
            let core = options.core();
            for (input, expected) in [(b"####tail".as_slice(), b"##tail".as_slice()), (b"##[x]", b"#[x]")] {
                let mut screen = Screen::default();
                screen.init(core, 12, 1, 0);

                // When
                let mut writer = ScreenWriter::start(core, &mut screen);
                format_draw(&mut writer, &GRID_DEFAULT_CELL, 12, input, None, false);
                writer.finish();
                drop(writer);

                // Then
                let line = screen
                    .grid()
                    .line_text(0)
                    .unwrap();
                assert_eq!(line.as_bytes(), expected, "input {input:?}");
            }
        }

        /// Given a list in each alignment, when composed, then all surrounding segments retain their columns.
        #[test]
        fn list_alignments_preserve_segment_positions() {
            // Given
            let options = ScreenOptions::install();
            let core = options.core();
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
                screen.init(core, 12, 1, 0);

                // When
                {
                    let mut writer = ScreenWriter::start(core, &mut screen);
                    format_draw(&mut writer, &GRID_DEFAULT_CELL, 12, format, None, false);
                    writer.finish();
                }

                // Then
                lines.push(
                    screen
                        .grid()
                        .line_text(0)
                        .unwrap()
                        .into_bytes(),
                );
                assert_eq!(screen.cursor(), Point::default(), "{format:?}");
            }
            assert_eq!(lines, cases.map(|(_, expected)| expected));
        }

        /// Given a clipped list and markers, when focused or unfocused, then the selected columns stay visible.
        #[test]
        fn clipped_lists_keep_focus_and_markers() {
            // Given
            let options = ScreenOptions::install();
            let core = options.core();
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
                    screen.init(core, 6, 1, 0);

                    // When
                    {
                        let mut writer = ScreenWriter::start(core, &mut screen);
                        format_draw(&mut writer, &GRID_DEFAULT_CELL, 6, format.as_bytes(), None, false);
                        writer.finish();
                    }

                    // Then
                    assert_eq!(
                        screen
                            .grid()
                            .line_text(0)
                            .unwrap()
                            .as_bytes(),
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
            let options = ScreenOptions::install();
            let core = options.core();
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
                screen.init(core, width, 1, 0);

                // When
                {
                    let mut writer = ScreenWriter::start(core, &mut screen);
                    format_draw(&mut writer, &GRID_DEFAULT_CELL, width, &format, None, false);
                    writer.finish();
                }

                // Then
                let line = screen
                    .grid()
                    .line_text(0)
                    .unwrap();
                assert_eq!(line.as_bytes(), expected, "list {list:?}, width {width}");
            }
        }

        /// Given an open focus, when a marker or list-off is encountered, then the focus is discarded or closed.
        #[test]
        fn markers_discard_open_focus_but_list_off_closes_it() {
            // Given
            let options = ScreenOptions::install();
            let core = options.core();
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
                screen.init(core, 6, 1, 0);

                // When
                {
                    let mut writer = ScreenWriter::start(core, &mut screen);
                    format_draw(&mut writer, &GRID_DEFAULT_CELL, 6, &format, None, false);
                    writer.finish();
                }

                // Then
                let line = screen
                    .grid()
                    .line_text(0)
                    .unwrap();
                assert_eq!(line.as_bytes(), expected, "list {list:?}");
            }
        }

        /// Given a closed focus and a reopened list, when focused again, then the first focus remains selected.
        #[test]
        fn reopened_lists_keep_the_first_completed_focus() {
            // Given
            let options = ScreenOptions::install();
            let core = options.core();
            let mut screen = Screen::default();
            screen.init(core, 6, 1, 0);
            let format = b"#[list=focus]#[align=left,list=on]#[list=focus]01#[nolist]#[list=on]234567#[list=focus]89#[list=on]#[list=left-marker]<#[list=right-marker]>#[nolist]";

            // When
            {
                let mut writer = ScreenWriter::start(core, &mut screen);
                format_draw(&mut writer, &GRID_DEFAULT_CELL, 6, format, None, false);
                writer.finish();
            }

            // Then
            let line = screen
                .grid()
                .line_text(0)
                .unwrap();
            assert_eq!(line.as_bytes(), b"01234>");
        }

        /// Given hash escapes and an unterminated style, when drawn, then composition is skipped without ranges.
        #[test]
        fn unterminated_styles_skip_composition() {
            // Given
            let options = ScreenOptions::install();
            let core = options.core();
            let mut screen = Screen::default();
            screen.init(core, 16, 1, 0);
            let mut ranges = StyleRanges::default();

            // When
            {
                let mut writer = ScreenWriter::start(core, &mut screen);
                format_draw(
                    &mut writer,
                    &GRID_DEFAULT_CELL,
                    16,
                    b"##[x]##tail#[broken",
                    Some(&mut ranges),
                    false,
                );
                writer.finish();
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
            assert_eq!(format_width(core.utf8(), b"##[x]##tail"), 9);
        }

        /// Given aligned linked text at a nonzero origin, when drawn, then cells, ranges and cursor agree.
        #[test]
        fn alignment_preserves_origin_ranges_and_hyperlinks() {
            // Given
            let options = ScreenOptions::install();
            let core = options.core();
            let mut screen = Screen::default();
            screen.init(core, 18, 3, 0);
            let origin = Point {
                x: 2,
                y: 1,
            };
            screen.set_cursor(origin);
            let base = GRID_DEFAULT_CELL;
            let mut ranges = StyleRanges::default();

            // When
            let mut writer = ScreenWriter::start(core, &mut screen);
            format_draw(
                &mut writer,
                &base,
                12,
                b"#[range=window|3,link=https://example.invalid/]ab#[norange]#[align=centre]cd#[align=right]ef",
                Some(&mut ranges),
                false,
            );
            writer.finish();
            drop(writer);

            // Then
            assert_eq!(screen.cursor(), origin, "drawing moved the caller's cursor");
            assert_eq!(
                screen
                    .grid()
                    .line_text(1)
                    .unwrap()
                    .as_bytes(),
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
                    .as_deref(),
                Some(c"https://example.invalid/")
            );
        }
    }

    mod cached_line {
        use super::*;

        /// Given cached text and mouse spans, when the line is discarded, then neither cache survives.
        #[test]
        fn replacing_a_line_clears_text_and_mouse_ranges() {
            // Given
            let mut line = StyleLine {
                expanded: Some(BString::from(b"text-\xff")),
                ..StyleLine::default()
            };
            line.ranges
                .push(style_range_at(RangeType::Window, 1, 2, 6));

            // When
            line = StyleLine::default();

            // Then
            assert_eq!(line.expanded, None);
            assert!(
                line.ranges
                    .get_range(2)
                    .is_none()
            );
        }
    }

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
    fn wide_characters_count_and_trim_by_columns() {
        let ctype = crate::terminal::utf8::tests::utf8_fixture();
        let text = "a世😀".as_bytes();
        assert_eq!(format_width(ctype.utf8(), text), 5);
        assert_eq!(format_trim_left(ctype.utf8(), text, 3), "a世".as_bytes());
        assert_eq!(format_trim_right(ctype.utf8(), text, 2), "😀".as_bytes());
    }

    #[test]
    fn width_and_trimming_preserve_style_markers() {
        let utf8 = Utf8State::default();
        let text = b"#[bold]abcdef";
        assert_eq!(format_width(&utf8, text), 6);
        assert_eq!(format_trim_left(&utf8, text, 3), b"#[bold]abc");
        assert_eq!(format_trim_right(&utf8, text, 3), b"#[bold]def");
        assert_eq!(format_width(&utf8, b"##[x]"), 4);
    }
}
