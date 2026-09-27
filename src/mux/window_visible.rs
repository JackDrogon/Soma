use crate::app::server_client::server_client_ensure_ranges;

pub use crate::mux::window::visible_range;
pub use crate::mux::window::visible_ranges;
pub use crate::mux::window::window_pane_get_pane_lines;
pub use crate::mux::window::{pane_lines, window_pane};
use crate::mux::window::{window_pane_is_floating, window_pane_is_visible, window_pane_scrollbar_reserve};
use std::ptr;

use crate::platform::xmalloc::xcalloc;
pub const PANE_SCROLLBARS_LEFT: i32 = 1;

// Calls without caller-owned storage reuse one buffer on the single server role thread.
static mut SHARED_RANGES: visible_ranges = visible_ranges {
    ranges: ptr::null_mut(),
    used: 0,
    size: 0,
};

pub unsafe fn window_position_is_visible(ranges: *const visible_ranges, position_x: u32) -> bool {
    if ranges.is_null() {
        return true;
    }
    let mut index = 0;
    while index < (*ranges).used {
        let range = (*ranges)
            .ranges
            .offset(index as isize);
        if (*range).nx != 0 && position_x >= (*range).px && position_x < (*range).px + (*range).nx {
            return true;
        }
        index += 1;
    }
    false
}
pub unsafe fn window_visible_ranges(
    base_pane_pointer: *mut window_pane,
    mut position_x: i32,
    position_y: i32,
    mut width: u32,
    mut ranges: *mut visible_ranges,
) -> *mut visible_ranges {
    '_empty: {
        if !(position_y < 0 || width == 0) {
            if position_x < 0 {
                // A negative pane offset clips the visible range from the left.
                let clipped_width = (-position_x) as u32;
                if clipped_width >= width {
                    break '_empty;
                }
                width -= clipped_width;
                position_x = 0;
            }
            if base_pane_pointer.is_null() {
                if !ranges.is_null() {
                    return ranges;
                }
                if SHARED_RANGES
                    .ranges
                    .is_null()
                {
                    SHARED_RANGES.ranges = xcalloc(1, size_of::<visible_range>()).cast();
                }
                (*SHARED_RANGES.ranges).px = position_x as u32;
                (*SHARED_RANGES.ranges).nx = width;
                SHARED_RANGES.size = 1;
                SHARED_RANGES.used = 1;
                return &raw mut SHARED_RANGES;
            }
            let base_pane = &*base_pane_pointer;
            let window_pointer = base_pane.window();
            let window = &*window_pointer;
            if !(position_y as u32 >= window.sy || position_x as u32 >= window.sx) {
                // `position_x` was clamped to `[0, sx)`.
                if position_x as u32 + width > window.sx {
                    width = window.sx - position_x as u32;
                }
                if ranges.is_null() {
                    server_client_ensure_ranges(&raw mut (*base_pane_pointer).r, 1);
                    ranges = &raw mut (*base_pane_pointer).r;
                    let range = &mut *(*ranges).ranges;
                    range.px = position_x as u32;
                    range.nx = width;
                    (*ranges).used = 1;
                }
                let mut found_base_pane = false;
                let mut pane_pointer = crate::mux::window::window_pane_zlast(window_pointer);
                while !pane_pointer.is_null() {
                    if pane_pointer == base_pane_pointer {
                        found_base_pane = true;
                    } else {
                        let pane = &*pane_pointer;
                        let borderless = window_pane_is_floating(pane_pointer) != 0
                            && window_pane_get_pane_lines(pane_pointer).0 == pane_lines::PANE_LINES_NONE.0;
                        let (top_border, bottom_border) = if borderless {
                            (pane.yoff, pane.yoff + pane.sy as i32 - 1)
                        } else {
                            let top_border = if pane.yoff > 0 { pane.yoff - 1 } else { 0 };
                            (top_border, pane.yoff + pane.sy as i32)
                        };
                        if !(!found_base_pane
                            || window_pane_is_visible(pane_pointer) == 0
                            || position_y < top_border
                            || position_y > bottom_border)
                        {
                            if !(window_pane_is_floating(pane_pointer) == 0
                                && (position_y == top_border || position_y == bottom_border))
                            {
                                let mut scrollbar_width = pane
                                    .scrollbar_style
                                    .scrollbar_width()
                                    + pane
                                        .scrollbar_style
                                        .scrollbar_pad();
                                let scrollbar_position;
                                if window_pane_scrollbar_reserve(pane_pointer) != 0 {
                                    scrollbar_position = window.sb_pos;
                                } else {
                                    scrollbar_position = 0;
                                    scrollbar_width = 0;
                                }
                                let mut index = 0;
                                while index < (*ranges).used {
                                    let mut range = (*ranges)
                                        .ranges
                                        .offset(index as isize);
                                    if (*range).nx != 0 {
                                        let (mut left_border, mut right_border) = if borderless {
                                            (pane.xoff, pane.xoff + pane.sx as i32 - 1)
                                        } else if scrollbar_position == PANE_SCROLLBARS_LEFT {
                                            (
                                                (pane.xoff - 1 - scrollbar_width).max(0),
                                                pane.xoff + pane.sx as i32,
                                            )
                                        } else {
                                            (
                                                (pane.xoff - 1).max(0),
                                                pane.xoff + pane.sx as i32 + scrollbar_width,
                                            )
                                        };
                                        left_border = left_border.max(0);
                                        if right_border >= 0 {
                                            if borderless && right_border >= window.sx as i32 {
                                                // Entering this block requires `position_x < sx`, so `sx >= 1`.
                                                right_border = (window.sx - 1) as i32;
                                            } else if !borderless && right_border > window.sx as i32 {
                                                right_border = (window.sx - 1) as i32;
                                            }
                                            if left_border <= right_border {
                                                let range_start = (*range).px as i32;
                                                // `nx != 0` is checked above, so `nx - 1` does not underflow.
                                                let range_end = range_start + (*range).nx as i32 - 1;
                                                if left_border > range_start
                                                    && left_border <= range_end
                                                    && right_border > range_end
                                                {
                                                    (*range).nx = (left_border - range_start) as u32;
                                                } else if right_border >= range_start
                                                    && right_border <= range_end
                                                    && left_border <= range_start
                                                {
                                                    (*range).nx = (range_end - right_border) as u32;
                                                    (*range).px = (right_border + 1) as u32;
                                                } else if left_border > range_start && right_border <= range_end
                                                {
                                                    server_client_ensure_ranges(ranges, (*ranges).used + 1);
                                                    let mut slot = (*ranges).used;
                                                    while slot > index {
                                                        ptr::copy_nonoverlapping(
                                                            (*ranges)
                                                                .ranges
                                                                .offset((slot - 1) as isize),
                                                            (*ranges)
                                                                .ranges
                                                                .offset(slot as isize),
                                                            1,
                                                        );
                                                        slot -= 1;
                                                    }
                                                    range = (*ranges)
                                                        .ranges
                                                        .offset(index as isize);
                                                    let next_range = &mut *(*ranges)
                                                        .ranges
                                                        .offset((index + 1) as isize);
                                                    next_range.px = (right_border + 1) as u32;
                                                    next_range.nx = (range_end - right_border) as u32;
                                                    (*range).nx = (left_border - range_start) as u32;
                                                    (*ranges).used += 1;
                                                } else if left_border <= range_start && right_border > range_end
                                                {
                                                    (*range).nx = 0;
                                                }
                                            }
                                        }
                                    }
                                    index += 1;
                                }
                            }
                        }
                    }
                    pane_pointer = crate::mux::window::window_pane_zprevious(window_pointer, pane_pointer);
                }
                return ranges;
            }
        }
    }
    if ranges.is_null() {
        if SHARED_RANGES
            .ranges
            .is_null()
        {
            SHARED_RANGES.ranges = xcalloc(1, size_of::<visible_range>()).cast();
        }
        SHARED_RANGES.size = 1;
        SHARED_RANGES.used = 0;
        return &raw mut SHARED_RANGES;
    }
    (*ranges).used = 0;
    ranges
}
