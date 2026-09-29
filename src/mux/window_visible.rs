pub use crate::mux::window::VisibleRange;
pub use crate::mux::window::window_pane_get_pane_lines;
pub use crate::mux::window::{Pane, PaneBorderLines};
use crate::mux::window::{window_pane_is_floating, window_pane_is_visible, window_pane_scrollbar_reserve};
pub const PANE_SCROLLBARS_LEFT: i32 = 1;

/// Whether `position_x` lies in any nonempty visible range.
pub fn window_position_is_visible(ranges: &[VisibleRange], position_x: u32) -> bool {
    ranges
        .iter()
        .any(|range| range.nx != 0 && position_x >= range.px && position_x < range.px + range.nx)
}
/// Returns the unobscured parts of a window span in window coordinates.
pub unsafe fn window_visible_ranges(
    base_pane_pointer: *mut Pane,
    mut position_x: i32,
    position_y: i32,
    mut width: u32,
) -> Vec<VisibleRange> {
    if position_y < 0 || width == 0 {
        return Vec::new();
    }
    if position_x < 0 {
        // A negative pane offset clips the visible range from the left.
        let clipped_width = (-position_x) as u32;
        if clipped_width >= width {
            return Vec::new();
        }
        width -= clipped_width;
        position_x = 0;
    }
    if base_pane_pointer.is_null() {
        return vec![VisibleRange {
            px: position_x as u32,
            nx: width,
        }];
    }

    let base_pane = &*base_pane_pointer;
    let window_pointer = base_pane.window();
    let window = &*window_pointer;
    if position_y as u32 >= window.sy || position_x as u32 >= window.sx {
        return Vec::new();
    }
    // `position_x` was clamped to `[0, sx)`.
    if position_x as u32 + width > window.sx {
        width = window.sx - position_x as u32;
    }
    let mut ranges = vec![VisibleRange {
        px: position_x as u32,
        nx: width,
    }];
    let mut found_base_pane = false;
    let mut pane_pointer = crate::mux::window::window_pane_zlast(window_pointer);
    while !pane_pointer.is_null() {
        if pane_pointer == base_pane_pointer {
            found_base_pane = true;
        } else {
            let pane = &*pane_pointer;
            let borderless = window_pane_is_floating(pane_pointer) != 0
                && window_pane_get_pane_lines(pane_pointer).0 == PaneBorderLines::PANE_LINES_NONE.0;
            let (top_border, bottom_border) = if borderless {
                (pane.yoff, pane.yoff + pane.sy as i32 - 1)
            } else {
                let top_border = if pane.yoff > 0 { pane.yoff - 1 } else { 0 };
                (top_border, pane.yoff + pane.sy as i32)
            };
            if found_base_pane
                && window_pane_is_visible(pane_pointer) != 0
                && position_y >= top_border
                && position_y <= bottom_border
                && (window_pane_is_floating(pane_pointer) != 0
                    || (position_y != top_border && position_y != bottom_border))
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
                while index < ranges.len() {
                    let range = ranges[index];
                    if range.nx != 0 {
                        let (mut left_border, mut right_border) = if borderless {
                            (pane.xoff, pane.xoff + pane.sx as i32 - 1)
                        } else if scrollbar_position == PANE_SCROLLBARS_LEFT {
                            ((pane.xoff - 1 - scrollbar_width).max(0), pane.xoff + pane.sx as i32)
                        } else {
                            ((pane.xoff - 1).max(0), pane.xoff + pane.sx as i32 + scrollbar_width)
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
                                let range_start = range.px as i32;
                                // `nx != 0` is checked above, so `nx - 1` does not underflow.
                                let range_end = range_start + range.nx as i32 - 1;
                                if left_border > range_start
                                    && left_border <= range_end
                                    && right_border > range_end
                                {
                                    ranges[index].nx = (left_border - range_start) as u32;
                                } else if right_border >= range_start
                                    && right_border <= range_end
                                    && left_border <= range_start
                                {
                                    ranges[index].nx = (range_end - right_border) as u32;
                                    ranges[index].px = (right_border + 1) as u32;
                                } else if left_border > range_start && right_border <= range_end {
                                    ranges[index].nx = (left_border - range_start) as u32;
                                    ranges.insert(
                                        index + 1,
                                        VisibleRange {
                                            px: (right_border + 1) as u32,
                                            nx: (range_end - right_border) as u32,
                                        },
                                    );
                                } else if left_border <= range_start && right_border > range_end {
                                    ranges[index].nx = 0;
                                }
                            }
                        }
                    }
                    index += 1;
                }
            }
        }
        pane_pointer = crate::mux::window::window_pane_zprevious(window_pointer, pane_pointer);
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr;

    #[test]
    fn caller_owns_clipped_ranges_without_a_pane() {
        let ranges = unsafe { window_visible_ranges(ptr::null_mut(), -2, 0, 5) };
        assert_eq!(ranges.len(), 1);
        assert_eq!((ranges[0].px, ranges[0].nx), (0, 3));

        assert!(unsafe { window_visible_ranges(ptr::null_mut(), -5, 0, 5) }.is_empty());
        assert!(unsafe { window_visible_ranges(ptr::null_mut(), 0, -1, 5) }.is_empty());
        assert!(unsafe { window_visible_ranges(ptr::null_mut(), 0, 0, 0) }.is_empty());
    }
}
