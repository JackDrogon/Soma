use crate::app::log::{LogBytes, log_debug};
use crate::format::format_skip;
use crate::platform::libc_bindings::{free, memcpy, memset, strlen};
use crate::platform::xmalloc::{xcalloc, xstrdup};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::{screen_free, screen_init};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_cell, screen_write_clearendofline, screen_write_cursormove, screen_write_fast_copy,
    screen_write_putc,
};
use std::ptr;

use crate::terminal::colour::Colour;
pub use crate::terminal::grid::Cell;
use crate::terminal::grid::grid_default_cell;
pub use crate::terminal::hyperlinks::Hyperlinks;
use crate::terminal::hyperlinks::hyperlinks_put;

use crate::terminal::style::{Align, DefaultType, List, RangeString, RangeType, Style};
use crate::terminal::style::{style_link, style_parse, style_tostring};

pub use crate::terminal::utf8::utf8_state;
use crate::terminal::utf8::{Utf8Char, utf8_append, utf8_open, utf8_set};

use crate::platform::libc_bindings::{size_t, u_char, u_int};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct style_line_entry {
    pub expanded: *mut ::core::ffi::c_char,
    pub ranges: style_ranges,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct style_ranges {
    pub tqh_first: *mut style_range,
    pub tqh_last: *mut *mut style_range,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct style_range {
    pub r#type: RangeType,
    pub argument: u32,
    pub string: RangeString,
    pub start: u32,
    pub end: u32,
    pub entry: StyleRangeLink,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct StyleRangeLink {
    pub tqe_next: *mut style_range,
    pub tqe_prev: *mut *mut style_range,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct format_range {
    pub index: u32,
    pub s: *mut Screen,
    pub start: u32,
    pub end: u32,
    pub r#type: RangeType,
    pub argument: u32,
    pub string: RangeString,
    pub entry: FormatRangeLink,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct FormatRangeLink {
    pub tqe_next: *mut format_range,
    pub tqe_prev: *mut *mut format_range,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct format_ranges {
    pub tqh_first: *mut format_range,
    pub tqh_last: *mut *mut format_range,
}
#[derive(Clone, Copy, PartialEq, Eq)]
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
unsafe fn format_is_type(mut fr: *mut format_range, mut sy: *mut Style) -> i32 {
    if (*fr).r#type != (*sy).range_type {
        return 0;
    }
    match (*fr).r#type {
        RangeType::None | RangeType::Left | RangeType::Right | RangeType::Control => {
            return 1;
        }
        RangeType::Pane | RangeType::Window | RangeType::Session => {
            return i32::from((*fr).argument == (*sy).range_argument);
        }
        RangeType::User => {
            return i32::from((*fr).string == (*sy).range_string);
        }
    }
}
unsafe fn format_free_range(mut frs: *mut format_ranges, mut fr: *mut format_range) {
    if !(*fr)
        .entry
        .tqe_next
        .is_null()
    {
        (*(*fr)
            .entry
            .tqe_next)
            .entry
            .tqe_prev = (*fr)
            .entry
            .tqe_prev;
    } else {
        (*frs).tqh_last = (*fr)
            .entry
            .tqe_prev;
    }
    *(*fr)
        .entry
        .tqe_prev = (*fr)
        .entry
        .tqe_next;
    free(fr as *mut ::core::ffi::c_void);
}
unsafe fn format_update_ranges(
    mut frs: *mut format_ranges,
    mut s: *mut Screen,
    mut offset: u32,
    mut start: u32,
    mut width: u32,
) {
    let mut fr: *mut format_range = ptr::null_mut();
    let mut fr1: *mut format_range = ptr::null_mut();
    if frs.is_null() {
        return;
    }
    fr = (*frs).tqh_first;
    while !fr.is_null() && {
        fr1 = (*fr)
            .entry
            .tqe_next;
        true
    } {
        if (*fr).s == s {
            if (*fr).end <= start || (*fr).start >= start + width {
                format_free_range(frs, fr);
            } else {
                if (*fr).start < start {
                    (*fr).start = start;
                }
                if (*fr).end > start + width {
                    (*fr).end = start + width;
                }
                if (*fr).start == (*fr).end {
                    format_free_range(frs, fr);
                } else {
                    (*fr).start = (*fr).start - start;
                    (*fr).end = (*fr).end - start;
                    (*fr).start += offset;
                    (*fr).end += offset;
                }
            }
        }
        fr = fr1;
    }
}
/// A three-column popup title may start left of its origin after right alignment.
fn format_cursor_column(origin: u32, offset: u32) -> Option<u32> {
    let column = origin.wrapping_add(offset);
    if column == u32::MAX { None } else { Some(column) }
}

unsafe fn format_draw_put(
    mut octx: *mut ScreenWriter,
    mut ocx: u32,
    mut ocy: u32,
    mut s: *mut Screen,
    mut frs: *mut format_ranges,
    mut offset: u32,
    mut start: u32,
    mut width: u32,
) {
    screen_write_cursormove(octx, format_cursor_column(ocx, offset), Some(ocy), false);
    screen_write_fast_copy(octx, s, start, 0, width, 1);
    format_update_ranges(frs, s, offset, start, width);
}
unsafe fn format_draw_put_list(
    mut octx: *mut ScreenWriter,
    mut ocx: u32,
    mut ocy: u32,
    mut offset: u32,
    mut width: u32,
    mut list: *mut Screen,
    mut list_left: *mut Screen,
    mut list_right: *mut Screen,
    mut focus_start: i32,
    mut focus_end: i32,
    mut frs: *mut format_ranges,
) {
    let mut start: u32 = 0;
    let mut focus_centre: u32 = 0;
    if width >= (*list).cursor_x {
        format_draw_put(octx, ocx, ocy, list, frs, offset, 0, width);
        return;
    }
    focus_centre = u32::try_from(focus_start + (focus_end - focus_start) / 2).expect("nonnegative focus");
    if focus_centre < width / 2 {
        start = 0;
    } else {
        start = focus_centre - width / 2;
    }
    if start + width > (*list).cursor_x {
        start = (*list).cursor_x - width;
    }
    if start != 0 && width > (*list_left).cursor_x {
        screen_write_cursormove(octx, format_cursor_column(ocx, offset), Some(ocy), false);
        screen_write_fast_copy(octx, list_left, 0, 0, (*list_left).cursor_x, 1);
        offset += (*list_left).cursor_x;
        start = start + (*list_left).cursor_x;
        width = width - (*list_left).cursor_x;
    }
    if start + width < (*list).cursor_x && width > (*list_right).cursor_x {
        let right_part = width - (*list_right).cursor_x;
        let column_offset = offset + right_part;
        screen_write_cursormove(octx, format_cursor_column(ocx, column_offset), Some(ocy), false);
        screen_write_fast_copy(octx, list_right, 0, 0, (*list_right).cursor_x, 1);
        width = width - (*list_right).cursor_x;
    }
    format_draw_put(octx, ocx, ocy, list, frs, offset, start, width);
}
unsafe fn format_draw_none(
    mut octx: *mut ScreenWriter,
    mut available: u32,
    mut ocx: u32,
    mut ocy: u32,
    mut left: *mut Screen,
    mut centre: *mut Screen,
    mut right: *mut Screen,
    mut abs_centre: *mut Screen,
    mut frs: *mut format_ranges,
) {
    let mut width_left: u32 = 0;
    let mut width_centre: u32 = 0;
    let mut width_right: u32 = 0;
    let mut width_abs_centre: u32 = 0;
    width_left = (*left).cursor_x;
    width_centre = (*centre).cursor_x;
    width_right = (*right).cursor_x;
    width_abs_centre = (*abs_centre).cursor_x;
    while width_left + width_centre + width_right > available {
        if width_centre > 0 {
            width_centre = width_centre - 1;
        } else if width_right > 0 {
            width_right = width_right - 1;
        } else {
            width_left = width_left - 1;
        }
    }
    format_draw_put(octx, ocx, ocy, left, frs, 0, 0, width_left);
    format_draw_put(
        octx,
        ocx,
        ocy,
        right,
        frs,
        available - width_right,
        (*right).cursor_x - width_right,
        width_right,
    );
    format_draw_put(
        octx,
        ocx,
        ocy,
        centre,
        frs,
        width_left + (available - width_right - width_left) / 2 - width_centre / 2,
        (*centre).cursor_x / 2 - width_centre / 2,
        width_centre,
    );
    if width_abs_centre > available {
        width_abs_centre = available;
    }
    format_draw_put(octx, ocx, ocy, abs_centre, frs, (available - width_abs_centre) / 2, 0, width_abs_centre);
}
unsafe fn format_draw_left(
    mut octx: *mut ScreenWriter,
    mut available: u32,
    mut ocx: u32,
    mut ocy: u32,
    mut left: *mut Screen,
    mut centre: *mut Screen,
    mut right: *mut Screen,
    mut abs_centre: *mut Screen,
    mut list: *mut Screen,
    mut list_left: *mut Screen,
    mut list_right: *mut Screen,
    mut after: *mut Screen,
    mut focus_start: i32,
    mut focus_end: i32,
    mut frs: *mut format_ranges,
) {
    let mut width_left: u32 = 0;
    let mut width_centre: u32 = 0;
    let mut width_right: u32 = 0;
    let mut width_list: u32 = 0;
    let mut width_after: u32 = 0;
    let mut width_abs_centre: u32 = 0;
    let mut ctx = ScreenWriter::default();
    width_left = (*left).cursor_x;
    width_centre = (*centre).cursor_x;
    width_right = (*right).cursor_x;
    width_abs_centre = (*abs_centre).cursor_x;
    width_list = (*list).cursor_x;
    width_after = (*after).cursor_x;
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
        ctx = ScreenWriter::start(left);
        screen_write_fast_copy(&raw mut ctx, after, 0, 0, width_after, 1);
        ctx.finish();
        format_draw_none(octx, available, ocx, ocy, left, centre, right, abs_centre, frs);
        return;
    }
    format_draw_put(octx, ocx, ocy, left, frs, 0, 0, width_left);
    format_draw_put(
        octx,
        ocx,
        ocy,
        right,
        frs,
        available - width_right,
        (*right).cursor_x - width_right,
        width_right,
    );
    format_draw_put(octx, ocx, ocy, after, frs, width_left + width_list, 0, width_after);
    let left_block = width_left + width_list + width_after;
    format_draw_put(
        octx,
        ocx,
        ocy,
        centre,
        frs,
        left_block + (available - width_right - left_block) / 2 - width_centre / 2,
        (*centre).cursor_x / 2 - width_centre / 2,
        width_centre,
    );
    if focus_start == -1 || focus_end == -1 {
        focus_end = 0;
        focus_start = focus_end;
    }
    format_draw_put_list(
        octx,
        ocx,
        ocy,
        width_left,
        width_list,
        list,
        list_left,
        list_right,
        focus_start,
        focus_end,
        frs,
    );
    if width_abs_centre > available {
        width_abs_centre = available;
    }
    format_draw_put(octx, ocx, ocy, abs_centre, frs, (available - width_abs_centre) / 2, 0, width_abs_centre);
}
unsafe fn format_draw_centre(
    mut octx: *mut ScreenWriter,
    mut available: u32,
    mut ocx: u32,
    mut ocy: u32,
    mut left: *mut Screen,
    mut centre: *mut Screen,
    mut right: *mut Screen,
    mut abs_centre: *mut Screen,
    mut list: *mut Screen,
    mut list_left: *mut Screen,
    mut list_right: *mut Screen,
    mut after: *mut Screen,
    mut focus_start: i32,
    mut focus_end: i32,
    mut frs: *mut format_ranges,
) {
    let mut width_left: u32 = 0;
    let mut width_centre: u32 = 0;
    let mut width_right: u32 = 0;
    let mut middle: u32 = 0;
    let mut width_list: u32 = 0;
    let mut width_after: u32 = 0;
    let mut width_abs_centre: u32 = 0;
    let mut ctx = ScreenWriter::default();
    width_left = (*left).cursor_x;
    width_centre = (*centre).cursor_x;
    width_right = (*right).cursor_x;
    width_abs_centre = (*abs_centre).cursor_x;
    width_list = (*list).cursor_x;
    width_after = (*after).cursor_x;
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
        ctx = ScreenWriter::start(centre);
        screen_write_fast_copy(&raw mut ctx, after, 0, 0, width_after, 1);
        ctx.finish();
        format_draw_none(octx, available, ocx, ocy, left, centre, right, abs_centre, frs);
        return;
    }
    format_draw_put(octx, ocx, ocy, left, frs, 0, 0, width_left);
    format_draw_put(
        octx,
        ocx,
        ocy,
        right,
        frs,
        available - width_right,
        (*right).cursor_x - width_right,
        width_right,
    );
    middle = width_left + (available - width_right - width_left) / 2;
    // The centre block can start left of column 0. C stores that column as
    // u32; screen_write_cursormove then clamps the translated coordinate.
    let list_at = middle - width_list / 2;
    // A wide centre segment can start left of the box when the list takes the middle.
    let centre_at = list_at.wrapping_sub(width_centre);
    format_draw_put(octx, ocx, ocy, centre, frs, centre_at, 0, width_centre);
    format_draw_put(octx, ocx, ocy, after, frs, list_at + width_list, 0, width_after);
    if focus_start == -1 || focus_end == -1 {
        focus_end = ((*list).cursor_x / 2) as i32;
        focus_start = focus_end;
    }
    format_draw_put_list(
        octx,
        ocx,
        ocy,
        list_at,
        width_list,
        list,
        list_left,
        list_right,
        focus_start,
        focus_end,
        frs,
    );
    if width_abs_centre > available {
        width_abs_centre = available;
    }
    format_draw_put(octx, ocx, ocy, abs_centre, frs, (available - width_abs_centre) / 2, 0, width_abs_centre);
}
unsafe fn format_draw_right(
    mut octx: *mut ScreenWriter,
    mut available: u32,
    mut ocx: u32,
    mut ocy: u32,
    mut left: *mut Screen,
    mut centre: *mut Screen,
    mut right: *mut Screen,
    mut abs_centre: *mut Screen,
    mut list: *mut Screen,
    mut list_left: *mut Screen,
    mut list_right: *mut Screen,
    mut after: *mut Screen,
    mut focus_start: i32,
    mut focus_end: i32,
    mut frs: *mut format_ranges,
) {
    let mut width_left: u32 = 0;
    let mut width_centre: u32 = 0;
    let mut width_right: u32 = 0;
    let mut width_list: u32 = 0;
    let mut width_after: u32 = 0;
    let mut width_abs_centre: u32 = 0;
    let mut ctx = ScreenWriter::default();
    width_left = (*left).cursor_x;
    width_centre = (*centre).cursor_x;
    width_right = (*right).cursor_x;
    width_abs_centre = (*abs_centre).cursor_x;
    width_list = (*list).cursor_x;
    width_after = (*after).cursor_x;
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
        ctx = ScreenWriter::start(right);
        screen_write_fast_copy(&raw mut ctx, after, 0, 0, width_after, 1);
        ctx.finish();
        format_draw_none(octx, available, ocx, ocy, left, centre, right, abs_centre, frs);
        return;
    }
    format_draw_put(octx, ocx, ocy, left, frs, 0, 0, width_left);
    format_draw_put(
        octx,
        ocx,
        ocy,
        after,
        frs,
        available - width_after,
        (*after).cursor_x - width_after,
        width_after,
    );
    format_draw_put(
        octx,
        ocx,
        ocy,
        right,
        frs,
        available - width_right - width_list - width_after,
        0,
        width_right,
    );
    let right_block = width_right + width_list + width_after;
    format_draw_put(
        octx,
        ocx,
        ocy,
        centre,
        frs,
        width_left + (available - right_block - width_left) / 2 - width_centre / 2,
        (*centre).cursor_x / 2 - width_centre / 2,
        width_centre,
    );
    if focus_start == -1 || focus_end == -1 {
        focus_end = 0;
        focus_start = focus_end;
    }
    format_draw_put_list(
        octx,
        ocx,
        ocy,
        available - width_list - width_after,
        width_list,
        list,
        list_left,
        list_right,
        focus_start,
        focus_end,
        frs,
    );
    if width_abs_centre > available {
        width_abs_centre = available;
    }
    format_draw_put(octx, ocx, ocy, abs_centre, frs, (available - width_abs_centre) / 2, 0, width_abs_centre);
}
unsafe fn format_draw_absolute_centre(
    mut octx: *mut ScreenWriter,
    mut available: u32,
    mut ocx: u32,
    mut ocy: u32,
    mut left: *mut Screen,
    mut centre: *mut Screen,
    mut right: *mut Screen,
    mut abs_centre: *mut Screen,
    mut list: *mut Screen,
    mut list_left: *mut Screen,
    mut list_right: *mut Screen,
    mut after: *mut Screen,
    mut focus_start: i32,
    mut focus_end: i32,
    mut frs: *mut format_ranges,
) {
    let mut width_left: u32 = 0;
    let mut width_centre: u32 = 0;
    let mut width_right: u32 = 0;
    let mut width_abs_centre: u32 = 0;
    let mut width_list: u32 = 0;
    let mut width_after: u32 = 0;
    let mut middle: u32 = 0;
    let mut abs_centre_offset: u32 = 0;
    width_left = (*left).cursor_x;
    width_centre = (*centre).cursor_x;
    width_right = (*right).cursor_x;
    width_abs_centre = (*abs_centre).cursor_x;
    width_list = (*list).cursor_x;
    width_after = (*after).cursor_x;
    while width_left + width_centre + width_right > available {
        if width_centre > 0 {
            width_centre = width_centre - 1;
        } else if width_right > 0 {
            width_right = width_right - 1;
        } else {
            width_left = width_left - 1;
        }
    }
    while width_list + width_after + width_abs_centre > available {
        if width_list > 0 {
            width_list = width_list - 1;
        } else if width_after > 0 {
            width_after = width_after - 1;
        } else {
            width_abs_centre = width_abs_centre - 1;
        }
    }
    format_draw_put(octx, ocx, ocy, left, frs, 0, 0, width_left);
    format_draw_put(
        octx,
        ocx,
        ocy,
        right,
        frs,
        available - width_right,
        (*right).cursor_x - width_right,
        width_right,
    );
    middle = width_left + (available - width_right - width_left) / 2;
    // The centre block can start left of column 0. C stores that column as
    // u32; screen_write_cursormove then clamps the translated coordinate.
    // A wide centre segment can start left of the available space.
    let centre_at = middle.wrapping_sub(width_centre);
    format_draw_put(octx, ocx, ocy, centre, frs, centre_at, 0, width_centre);
    if focus_start == -1 || focus_end == -1 {
        focus_end = ((*list).cursor_x / 2) as i32;
        focus_start = focus_end;
    }
    abs_centre_offset = (available - width_list - width_abs_centre) / 2;
    format_draw_put(octx, ocx, ocy, abs_centre, frs, abs_centre_offset, 0, width_abs_centre);
    abs_centre_offset = abs_centre_offset + width_abs_centre;
    format_draw_put_list(
        octx,
        ocx,
        ocy,
        abs_centre_offset,
        width_list,
        list,
        list_left,
        list_right,
        focus_start,
        focus_end,
        frs,
    );
    abs_centre_offset = abs_centre_offset + width_list;
    format_draw_put(octx, ocx, ocy, after, frs, abs_centre_offset, 0, width_after);
}
unsafe fn format_leading_hashes(
    mut cp: *const ::core::ffi::c_char,
    mut n: *mut u32,
    mut width: *mut u32,
) -> *const ::core::ffi::c_char {
    *n = 0;
    while *cp.offset(*n as isize) as i32 == '#' as i32 {
        *n = *n + 1;
    }
    if *n == 0 {
        *width = 0;
        return cp;
    }
    if *cp.offset(*n as isize) as i32 != '[' as i32 {
        if *n % 2 == 0 {
            *width = *n / 2;
        } else {
            *width = *n / 2 + 1;
        }
        return cp.offset(*n as isize);
    }
    *width = *n / 2;
    if *n % 2 == 0 {
        return cp.offset(*n as isize);
    }
    return cp
        .offset(*n as isize)
        .offset(-1);
}
unsafe fn format_draw_many(
    mut ctx: *mut ScreenWriter,
    mut sy: *mut Style,
    mut ch: ::core::ffi::c_char,
    mut n: u32,
) {
    utf8_set(
        &raw mut (*sy)
            .cell
            .character,
        ch as u8,
    );
    for _ in 0..n {
        screen_write_cell(ctx, &raw mut (*sy).cell);
    }
}
pub unsafe fn format_draw(
    octx: *mut ScreenWriter,
    mut base: *const Cell,
    available: u32,
    expanded: *const ::core::ffi::c_char,
    srs: *mut style_ranges,
    default_colours: i32,
) {
    let mut current: DrawSegment = DrawSegment::LEFT;
    let mut last: DrawSegment = DrawSegment::LEFT;
    let mut names: [*const ::core::ffi::c_char; 8] = [
        b"LEFT\0".as_ptr() as *const ::core::ffi::c_char,
        b"CENTRE\0".as_ptr() as *const ::core::ffi::c_char,
        b"RIGHT\0".as_ptr() as *const ::core::ffi::c_char,
        b"ABSOLUTE_CENTRE\0".as_ptr() as *const ::core::ffi::c_char,
        b"LIST\0".as_ptr() as *const ::core::ffi::c_char,
        b"LIST_LEFT\0".as_ptr() as *const ::core::ffi::c_char,
        b"LIST_RIGHT\0".as_ptr() as *const ::core::ffi::c_char,
        b"AFTER\0".as_ptr() as *const ::core::ffi::c_char,
    ];
    let size: usize = strlen(expanded);
    let mut os: *mut Screen = (*octx).screen;
    let mut s: [Screen; 8] = ::core::array::from_fn(|_| Screen::default());
    let mut hl: *mut Hyperlinks = (*os).hyperlinks_ptr();
    let mut ctx: [ScreenWriter; 8] = [ScreenWriter::default(); 8];
    let mut ocx: u32 = (*os).cursor_x;
    let mut ocy: u32 = (*os).cursor_y;
    let mut n: u32 = 0;
    let mut width: [u32; 8] = [0; 8];
    let mut map: [u32; 5] = [
        DrawSegment::LEFT.0,
        DrawSegment::LEFT.0,
        DrawSegment::CENTRE.0,
        DrawSegment::RIGHT.0,
        DrawSegment::ABSOLUTE_CENTRE.0,
    ];
    let mut focus_start: i32 = -1;
    let mut focus_end: i32 = -1;
    let mut list_state: i32 = -1;
    let mut fill: Option<Colour> = None;
    let mut even = false;
    let mut list_align: Align = Align::Default;
    let mut gc: Cell = Cell::default();
    let mut current_default: Cell = Cell::default();
    let mut base_default: Cell = Cell::default();
    let mut sy: Style = Style::default();
    let mut saved_sy: Style = Style::default();
    let mut ud: *mut Utf8Char = &raw mut sy
        .cell
        .character;
    let mut cp: *const ::core::ffi::c_char = ptr::null();
    let mut end: *const ::core::ffi::c_char = ptr::null();
    let mut more: utf8_state = utf8_state::UTF8_MORE;
    let mut fr: *mut format_range = ptr::null_mut();
    let mut fr1: *mut format_range = ptr::null_mut();
    let mut frs: format_ranges = format_ranges {
        tqh_first: ptr::null_mut(),
        tqh_last: ptr::null_mut(),
    };
    let mut sr: *mut style_range = ptr::null_mut();
    memcpy(
        &raw mut base_default as *mut ::core::ffi::c_void,
        base as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    memcpy(
        &raw mut current_default as *mut ::core::ffi::c_void,
        base as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    base = &raw mut base_default;
    sy = Style::from(current_default);
    frs.tqh_first = ptr::null_mut();
    frs.tqh_last = &raw mut frs.tqh_first;
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
        expanded,
    );
    for (screen, writer) in s
        .iter_mut()
        .zip(ctx.iter_mut())
    {
        // A C string larger than u32::MAX truncates its grid width in tmux.
        screen_init(screen, size as u32, 1, 0);
        *writer = ScreenWriter::start(screen);
        screen_write_clearendofline(writer, current_default.background);
    }
    cp = expanded;
    '_out: {
        while *cp != 0 {
            if *cp == b'#' as i8 && *cp.offset(1) != b'[' as i8 && *cp.offset(1) != 0 {
                n = 1;
                while *cp.offset(n as isize) == b'#' as i8 {
                    n = n + 1;
                }
                even = n % 2 == 0;
                if *cp.offset(n as isize) != b'[' as i8 {
                    cp = cp.offset(n as isize);
                    if even {
                        n = n / 2;
                    } else {
                        n = n / 2 + 1;
                    }
                    width[current.0 as usize] = width[current.0 as usize] + n;
                    format_draw_many(
                        (&raw mut ctx as *mut ScreenWriter).offset(current.0 as isize),
                        &raw mut sy,
                        '#' as ::core::ffi::c_char,
                        n,
                    );
                } else {
                    if even {
                        cp = cp.offset((n + 1) as isize);
                    } else {
                        cp = cp.offset((n - 1) as isize);
                    }
                    if sy.ignore {
                        continue;
                    }
                    format_draw_many(
                        (&raw mut ctx as *mut ScreenWriter).offset(current.0 as isize),
                        &raw mut sy,
                        '#' as ::core::ffi::c_char,
                        n / 2,
                    );
                    width[current.0 as usize] = width[current.0 as usize] + n / 2;
                    if even {
                        utf8_set(ud, b'[');
                        screen_write_cell(
                            (&raw mut ctx as *mut ScreenWriter).offset(current.0 as isize),
                            &raw mut sy.cell,
                        );
                        width[current.0 as usize] = width[current.0 as usize] + 1;
                    }
                }
            } else if *cp != b'#' as i8 || *cp.offset(1) != b'[' as i8 || sy.ignore {
                more = utf8_open(ud, *cp as u8);
                if more.0 == utf8_state::UTF8_MORE.0 {
                    loop {
                        cp = cp.offset(1);
                        if !(*cp != 0 && more.0 == utf8_state::UTF8_MORE.0) {
                            break;
                        }
                        more = utf8_append(ud, *cp as u8);
                    }
                    if more.0 != utf8_state::UTF8_DONE.0 {
                        cp = cp.offset(-((*ud).decoded_len() as isize));
                    }
                }
                if more.0 != utf8_state::UTF8_DONE.0 {
                    if (*cp as i32) < 0x20 || *cp as i32 > 0x7e {
                        cp = cp.offset(1);
                        continue;
                    } else {
                        utf8_set(ud, *cp as u8);
                        cp = cp.offset(1);
                    }
                }
                screen_write_cell(
                    (&raw mut ctx as *mut ScreenWriter).offset(current.0 as isize),
                    &raw mut sy.cell,
                );
                width[current.0 as usize] += u32::from((*ud).width());
            } else {
                end = format_skip(cp.offset(2), b"]\0".as_ptr() as *const ::core::ffi::c_char);
                if end.is_null() {
                    log_debug(
                        b"%s: no terminating ] at '%s'\0".as_ptr() as *const ::core::ffi::c_char,
                        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                        cp.offset(2),
                    );
                    fr = frs.tqh_first;
                    while !fr.is_null() && {
                        fr1 = (*fr)
                            .entry
                            .tqe_next;
                        true
                    } {
                        format_free_range(&raw mut frs, fr);
                        fr = fr1;
                    }
                    break '_out;
                } else {
                    let style_start = cp.add(2);
                    let style_bytes =
                        std::slice::from_raw_parts(style_start.cast(), end.offset_from(style_start) as usize);
                    saved_sy = sy;
                    if style_parse(&mut sy, current_default, style_bytes).is_err() {
                        crate::log_debug!("format_draw: invalid style '{}'", LogBytes(style_bytes));
                        cp = end.offset(1);
                    } else {
                        crate::log_debug!(
                            "format_draw: style '{}' -> '{}'",
                            LogBytes(style_bytes),
                            LogBytes(&style_tostring(&sy)),
                        );
                        if default_colours != 0 {
                            sy.cell
                                .background = (*base).background;
                            sy.cell
                                .foreground = (*base).foreground;
                        }
                        sy.cell
                            .link = match style_link(&sy) {
                            Some(uri) if !hl.is_null() => hyperlinks_put(hl, uri.as_ptr(), uri.as_ptr()),
                            _ => None,
                        };
                        if sy.fill != Colour::Default {
                            fill = Some(sy.fill);
                        }
                        if sy.default_type == DefaultType::Push {
                            memcpy(
                                &raw mut current_default as *mut ::core::ffi::c_void,
                                &raw mut saved_sy.cell as *const ::core::ffi::c_void,
                                size_of::<Cell>(),
                            );
                            sy.default_type = DefaultType::Base;
                        } else if sy.default_type == DefaultType::Pop {
                            memcpy(
                                &raw mut current_default as *mut ::core::ffi::c_void,
                                base as *const ::core::ffi::c_void,
                                size_of::<Cell>(),
                            );
                            sy.default_type = DefaultType::Base;
                        } else if sy.default_type == DefaultType::Set {
                            memcpy(
                                &raw mut base_default as *mut ::core::ffi::c_void,
                                &raw mut saved_sy.cell as *const ::core::ffi::c_void,
                                size_of::<Cell>(),
                            );
                            memcpy(
                                &raw mut current_default as *mut ::core::ffi::c_void,
                                &raw mut saved_sy.cell as *const ::core::ffi::c_void,
                                size_of::<Cell>(),
                            );
                            sy.default_type = DefaultType::Base;
                        }
                        match sy.list {
                            List::On => {
                                if list_state != 0 {
                                    if !fr.is_null() {
                                        free(fr as *mut ::core::ffi::c_void);
                                        fr = ptr::null_mut();
                                    }
                                    list_state = 0;
                                    list_align = sy.align;
                                }
                                if focus_start != -1 && focus_end == -1 {
                                    focus_end = s[DrawSegment::LIST.0 as usize].cursor_x as i32;
                                }
                                current = DrawSegment::LIST;
                            }
                            List::Focus => {
                                if list_state == 0 {
                                    if focus_start == -1 {
                                        focus_start = s[DrawSegment::LIST.0 as usize].cursor_x as i32;
                                    }
                                }
                            }
                            List::Off => {
                                if list_state == 0 {
                                    if !fr.is_null() {
                                        free(fr as *mut ::core::ffi::c_void);
                                        fr = ptr::null_mut();
                                    }
                                    if focus_start != -1 && focus_end == -1 {
                                        focus_end = s[DrawSegment::LIST.0 as usize].cursor_x as i32;
                                    }
                                    map[list_align as usize] = DrawSegment::AFTER.0;
                                    if list_align == Align::Left {
                                        map[Align::Default as usize] = DrawSegment::AFTER.0;
                                    }
                                    list_state = 1;
                                }
                                current = DrawSegment(map[sy.align as usize]);
                            }
                            List::LeftMarker => {
                                if list_state == 0 {
                                    if s[DrawSegment::LIST_LEFT.0 as usize].cursor_x == 0 {
                                        if !fr.is_null() {
                                            free(fr as *mut ::core::ffi::c_void);
                                            fr = ptr::null_mut();
                                        }
                                        if focus_start != -1 && focus_end == -1 {
                                            focus_end = -1;
                                            focus_start = focus_end;
                                        }
                                        current = DrawSegment::LIST_LEFT;
                                    }
                                }
                            }
                            List::RightMarker => {
                                if list_state == 0 {
                                    if s[DrawSegment::LIST_RIGHT.0 as usize].cursor_x == 0 {
                                        if !fr.is_null() {
                                            free(fr as *mut ::core::ffi::c_void);
                                            fr = ptr::null_mut();
                                        }
                                        if focus_start != -1 && focus_end == -1 {
                                            focus_end = -1;
                                            focus_start = focus_end;
                                        }
                                        current = DrawSegment::LIST_RIGHT;
                                    }
                                }
                            }
                        }
                        if current.0 != last.0 {
                            log_debug(
                                b"%s: change %s -> %s\0".as_ptr() as *const ::core::ffi::c_char,
                                b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                                names[last.0 as usize],
                                names[current.0 as usize],
                            );
                            last = current;
                        }
                        if !srs.is_null() {
                            if !fr.is_null() && format_is_type(fr, &raw mut sy) == 0 {
                                if s[current.0 as usize].cursor_x != (*fr).start {
                                    (*fr).end = s[current.0 as usize].cursor_x;
                                    (*fr)
                                        .entry
                                        .tqe_next = ptr::null_mut();
                                    (*fr)
                                        .entry
                                        .tqe_prev = frs.tqh_last;
                                    *frs.tqh_last = fr;
                                    frs.tqh_last = &raw mut (*fr)
                                        .entry
                                        .tqe_next;
                                } else {
                                    free(fr as *mut ::core::ffi::c_void);
                                }
                                fr = ptr::null_mut();
                            }
                            if fr.is_null() && sy.range_type != RangeType::None {
                                fr = xcalloc(1, size_of::<format_range>()) as *mut format_range;
                                (*fr).index = current.0;
                                (*fr).s = (&raw mut s as *mut Screen).offset(current.0 as isize);
                                (*fr).start = s[current.0 as usize].cursor_x;
                                (*fr).r#type = sy.range_type;
                                (*fr).argument = sy.range_argument;
                                (*fr).string = sy.range_string;
                            }
                        }
                        cp = end.offset(1);
                    }
                }
            }
        }
        free(fr as *mut ::core::ffi::c_void);
        for (i, writer) in ctx
            .iter_mut()
            .enumerate()
        {
            writer.finish();
            log_debug(
                b"%s: width %s is %u\0".as_ptr() as *const ::core::ffi::c_char,
                b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                names[i],
                width[i],
            );
        }
        if focus_start != -1 && focus_end != -1 {
            log_debug(
                b"%s: focus %d-%d\0".as_ptr() as *const ::core::ffi::c_char,
                b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                focus_start,
                focus_end,
            );
        }
        fr = frs.tqh_first;
        while !fr.is_null() {
            log_debug(
                b"%s: range %d|%u is %s %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                (*fr).r#type as i32,
                (*fr).argument,
                names[(*fr).index as usize],
                (*fr).start,
                (*fr).end,
            );
            fr = (*fr)
                .entry
                .tqe_next;
        }
        if let Some(fill) = fill {
            memcpy(
                &raw mut gc as *mut ::core::ffi::c_void,
                &raw const grid_default_cell as *const ::core::ffi::c_void,
                size_of::<Cell>(),
            );
            gc.background = fill;
            for _ in 0..available {
                screen_write_putc(octx, &raw mut gc, b' ');
            }
        }
        let left = &raw mut s[DrawSegment::LEFT.0 as usize];
        let centre = &raw mut s[DrawSegment::CENTRE.0 as usize];
        let right = &raw mut s[DrawSegment::RIGHT.0 as usize];
        let abs_centre = &raw mut s[DrawSegment::ABSOLUTE_CENTRE.0 as usize];
        let list = &raw mut s[DrawSegment::LIST.0 as usize];
        let list_left = &raw mut s[DrawSegment::LIST_LEFT.0 as usize];
        let list_right = &raw mut s[DrawSegment::LIST_RIGHT.0 as usize];
        let after = &raw mut s[DrawSegment::AFTER.0 as usize];
        match list_align {
            Align::Default => {
                format_draw_none(octx, available, ocx, ocy, left, centre, right, abs_centre, &raw mut frs);
            }
            Align::Left => {
                format_draw_left(
                    octx,
                    available,
                    ocx,
                    ocy,
                    left,
                    centre,
                    right,
                    abs_centre,
                    list,
                    list_left,
                    list_right,
                    after,
                    focus_start,
                    focus_end,
                    &raw mut frs,
                );
            }
            Align::Centre => {
                format_draw_centre(
                    octx,
                    available,
                    ocx,
                    ocy,
                    left,
                    centre,
                    right,
                    abs_centre,
                    list,
                    list_left,
                    list_right,
                    after,
                    focus_start,
                    focus_end,
                    &raw mut frs,
                );
            }
            Align::Right => {
                format_draw_right(
                    octx,
                    available,
                    ocx,
                    ocy,
                    left,
                    centre,
                    right,
                    abs_centre,
                    list,
                    list_left,
                    list_right,
                    after,
                    focus_start,
                    focus_end,
                    &raw mut frs,
                );
            }
            Align::AbsoluteCentre => {
                format_draw_absolute_centre(
                    octx,
                    available,
                    ocx,
                    ocy,
                    left,
                    centre,
                    right,
                    abs_centre,
                    list,
                    list_left,
                    list_right,
                    after,
                    focus_start,
                    focus_end,
                    &raw mut frs,
                );
            }
        }
        fr = frs.tqh_first;
        while !fr.is_null() && {
            fr1 = (*fr)
                .entry
                .tqe_next;
            true
        } {
            sr = xcalloc(1, size_of::<style_range>()) as *mut style_range;
            (*sr).r#type = (*fr).r#type;
            (*sr).argument = (*fr).argument;
            (*sr).string = (*fr).string;
            (*sr).start = (*fr).start;
            (*sr).end = (*fr).end;
            (*sr)
                .entry
                .tqe_next = ptr::null_mut();
            (*sr)
                .entry
                .tqe_prev = (*srs).tqh_last;
            *(*srs).tqh_last = sr;
            (*srs).tqh_last = &raw mut (*sr)
                .entry
                .tqe_next;
            match (*sr).r#type {
                RangeType::Left => {
                    log_debug(
                        b"%s: range left at %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                        (*sr).start,
                        (*sr).end,
                    );
                }
                RangeType::Right => {
                    log_debug(
                        b"%s: range right at %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                        (*sr).start,
                        (*sr).end,
                    );
                }
                RangeType::Pane => {
                    log_debug(
                        b"%s: range pane|%%%u at %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                        (*sr).argument,
                        (*sr).start,
                        (*sr).end,
                    );
                }
                RangeType::Window => {
                    log_debug(
                        b"%s: range window|%u at %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                        (*sr).argument,
                        (*sr).start,
                        (*sr).end,
                    );
                }
                RangeType::Session => {
                    log_debug(
                        b"%s: range session|$%u at %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                        (*sr).argument,
                        (*sr).start,
                        (*sr).end,
                    );
                }
                RangeType::User => {
                    log_debug(
                        b"%s: range user|%u at %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                        (*sr).argument,
                        (*sr).start,
                        (*sr).end,
                    );
                }
                RangeType::Control => {
                    log_debug(
                        b"%s: range control|%u at %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                        (*sr).argument,
                        (*sr).start,
                        (*sr).end,
                    );
                }
                RangeType::None => {}
            }
            format_free_range(&raw mut frs, fr);
            fr = fr1;
        }
    }
    for screen in &mut s {
        screen_free(screen);
    }
    screen_write_cursormove(octx, Some(ocx), Some(ocy), false);
}
pub unsafe fn format_width(mut expanded: *const ::core::ffi::c_char) -> u32 {
    let mut cp: *const ::core::ffi::c_char = ptr::null();
    let mut end: *const ::core::ffi::c_char = ptr::null();
    let mut n: u32 = 0;
    let mut leading_width: u32 = 0;
    let mut width: u32 = 0;
    let mut ud: Utf8Char = Utf8Char::EMPTY;
    let mut more: utf8_state = utf8_state::UTF8_MORE;
    cp = expanded;
    while *cp != 0 {
        if *cp == b'#' as i8 {
            end = format_leading_hashes(cp, &raw mut n, &raw mut leading_width);
            width = width + leading_width;
            cp = end;
            if *cp == b'#' as i8 {
                end = format_skip(cp.offset(2), b"]\0".as_ptr() as *const ::core::ffi::c_char);
                if end.is_null() {
                    return 0;
                }
                cp = end.offset(1);
            }
        } else {
            more = utf8_open(&raw mut ud, *cp as u8);
            if more.0 == utf8_state::UTF8_MORE.0 {
                loop {
                    cp = cp.offset(1);
                    if !(*cp != 0 && more.0 == utf8_state::UTF8_MORE.0) {
                        break;
                    }
                    more = utf8_append(&raw mut ud, *cp as u8);
                }
                if more.0 == utf8_state::UTF8_DONE.0 {
                    width += u32::from(ud.width());
                }
            } else if *cp as i32 > 0x1f && (*cp as i32) < 0x7f {
                width = width + 1;
                cp = cp.offset(1);
            } else {
                cp = cp.offset(1);
            }
        }
    }
    return width;
}
pub unsafe fn format_trim_left(
    mut expanded: *const ::core::ffi::c_char,
    mut limit: u32,
) -> *mut ::core::ffi::c_char {
    let mut copy: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut out: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cp: *const ::core::ffi::c_char = expanded;
    let mut end: *const ::core::ffi::c_char = ptr::null();
    let mut n: u32 = 0;
    let mut width: u32 = 0;
    let mut leading_width: u32 = 0;
    let mut ud: Utf8Char = Utf8Char::EMPTY;
    let mut more: utf8_state = utf8_state::UTF8_MORE;
    copy = xcalloc(2, strlen(expanded) + 1) as *mut ::core::ffi::c_char;
    out = copy;
    while *cp != 0 {
        if width >= limit {
            break;
        }
        if *cp == b'#' as i8 {
            end = format_leading_hashes(cp, &raw mut n, &raw mut leading_width);
            if leading_width > limit - width {
                leading_width = limit - width;
            }
            if leading_width != 0 {
                if n == 1 {
                    let c2rust_fresh0 = out;
                    out = out.offset(1);
                    *c2rust_fresh0 = '#' as ::core::ffi::c_char;
                } else {
                    memset(
                        out as *mut ::core::ffi::c_void,
                        i32::from(b'#'),
                        usize::try_from(2 * leading_width).expect("bounded format width"),
                    );
                    out = out.offset((2 * leading_width) as isize);
                }
                width = width + leading_width;
            }
            cp = end;
            if *cp != b'#' as i8 {
                continue;
            }
            end = format_skip(cp.offset(2), b"]\0".as_ptr() as *const ::core::ffi::c_char);
            if end.is_null() {
                break;
            }
            memcpy(
                out as *mut ::core::ffi::c_void,
                cp as *const ::core::ffi::c_void,
                usize::try_from(
                    end.offset(1)
                        .offset_from(cp),
                )
                .expect("ordered format delimiter"),
            );
            out = out.offset(
                end.offset(1)
                    .offset_from(cp),
            );
            cp = end.offset(1);
        } else {
            more = utf8_open(&raw mut ud, *cp as u8);
            if more.0 == utf8_state::UTF8_MORE.0 {
                loop {
                    cp = cp.offset(1);
                    if !(*cp != 0 && more.0 == utf8_state::UTF8_MORE.0) {
                        break;
                    }
                    more = utf8_append(&raw mut ud, *cp as u8);
                }
                if more.0 == utf8_state::UTF8_DONE.0 {
                    if width + u32::from(ud.width()) <= limit {
                        memcpy(
                            out as *mut ::core::ffi::c_void,
                            ud.as_ptr() as *const ::core::ffi::c_void,
                            ud.len(),
                        );
                        out = out.offset(ud.len() as isize);
                    }
                    width += u32::from(ud.width());
                } else {
                    cp = cp.offset(-(ud.decoded_len() as isize));
                    cp = cp.offset(1);
                }
            } else if *cp as i32 > 0x1f && (*cp as i32) < 0x7f {
                if width + 1 <= limit {
                    let c2rust_fresh1 = out;
                    out = out.offset(1);
                    *c2rust_fresh1 = *cp;
                }
                width = width + 1;
                cp = cp.offset(1);
            } else {
                cp = cp.offset(1);
            }
        }
    }
    *out = '\0' as ::core::ffi::c_char;
    return copy;
}
pub unsafe fn format_trim_right(
    mut expanded: *const ::core::ffi::c_char,
    mut limit: u_int,
) -> *mut ::core::ffi::c_char {
    let mut copy: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut out: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cp: *const ::core::ffi::c_char = expanded;
    let mut end: *const ::core::ffi::c_char = ptr::null();
    let mut width: u_int = 0 as u_int;
    let mut total_width: u_int = 0;
    let mut skip: u_int = 0;
    let mut n: u_int = 0;
    let mut leading_width: u_int = 0;
    let mut copy_width: u_int = 0;
    let mut ud: Utf8Char = Utf8Char::EMPTY;
    let mut more: utf8_state = utf8_state::UTF8_MORE;
    total_width = format_width(expanded);
    if total_width <= limit {
        return xstrdup(expanded);
    }
    skip = total_width - limit;
    copy = xcalloc(2 as size_t, strlen(expanded) + 1) as *mut ::core::ffi::c_char;
    out = copy;
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if *cp as ::core::ffi::c_int == '#' as ::core::ffi::c_int {
            end = format_leading_hashes(cp, &raw mut n, &raw mut leading_width);
            copy_width = leading_width;
            if width <= skip {
                if skip - width >= copy_width {
                    copy_width = 0 as u_int;
                } else {
                    copy_width = copy_width - (skip - width);
                }
            }
            if copy_width != 0 as u_int {
                if n == 1 as u_int {
                    let c2rust_fresh2 = out;
                    out = out.offset(1);
                    *c2rust_fresh2 = '#' as ::core::ffi::c_char;
                } else {
                    memset(
                        out as *mut ::core::ffi::c_void,
                        '#' as ::core::ffi::c_int,
                        (2 * copy_width) as size_t,
                    );
                    out = out.offset((2 * copy_width) as isize);
                }
            }
            width = width + leading_width;
            cp = end;
            if *cp as ::core::ffi::c_int != '#' as ::core::ffi::c_int {
                continue;
            }
            end = format_skip(
                cp.offset(2 as ::core::ffi::c_int as isize),
                b"]\0".as_ptr() as *const ::core::ffi::c_char,
            );
            if end.is_null() {
                break;
            }
            memcpy(
                out as *mut ::core::ffi::c_void,
                cp as *const ::core::ffi::c_void,
                end.offset(1 as ::core::ffi::c_int as isize)
                    .offset_from(cp) as size_t,
            );
            out = out.offset(
                end.offset(1 as ::core::ffi::c_int as isize)
                    .offset_from(cp) as isize,
            );
            cp = end.offset(1 as ::core::ffi::c_int as isize);
        } else {
            more = utf8_open(&raw mut ud, *cp as u_char);
            if more.0 == utf8_state::UTF8_MORE.0 {
                loop {
                    cp = cp.offset(1);
                    if !(*cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
                        && more.0 == utf8_state::UTF8_MORE.0)
                    {
                        break;
                    }
                    more = utf8_append(&raw mut ud, *cp as u_char);
                }
                if more.0 == utf8_state::UTF8_DONE.0 {
                    if width >= skip {
                        memcpy(
                            out as *mut ::core::ffi::c_void,
                            ud.as_ptr() as *const ::core::ffi::c_void,
                            ud.len() as size_t,
                        );
                        out = out.offset(ud.len() as ::core::ffi::c_int as isize);
                    }
                    width = width + ud.width() as u_int;
                } else {
                    cp = cp.offset(-(ud.decoded_len() as ::core::ffi::c_int as isize));
                    cp = cp.offset(1);
                }
            } else if *cp as ::core::ffi::c_int > 0x1f as ::core::ffi::c_int
                && (*cp as ::core::ffi::c_int) < 0x7f as ::core::ffi::c_int
            {
                if width >= skip {
                    let c2rust_fresh3 = out;
                    out = out.offset(1);
                    *c2rust_fresh3 = *cp;
                }
                width = width + 1;
                cp = cp.offset(1);
            } else {
                cp = cp.offset(1);
            }
        }
    }
    *out = '\0' as ::core::ffi::c_char;
    return copy;
}
