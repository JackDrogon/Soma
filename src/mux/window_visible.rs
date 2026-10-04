use crate::app::core::CoreState;
use crate::mux::model::PaneKey;
pub use crate::mux::window::VisibleRange;
use crate::mux::window::{PaneBorderLines, ScrollbarPosition};

/// Whether `position_x` lies in any nonempty visible range.
pub fn window_position_is_visible(ranges: &[VisibleRange], position_x: u32) -> bool {
    ranges
        .iter()
        .any(|range| range.nx != 0 && position_x >= range.px && position_x < range.px + range.nx)
}
/// Returns the unobscured parts of a window span in window coordinates.
pub fn window_visible_ranges(
    target: Option<(&CoreState, PaneKey)>,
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
    let Some((core, base_pane)) = target else {
        return vec![VisibleRange {
            px: position_x as u32,
            nx: width,
        }];
    };
    let (window_key, window_width, window_height, mut z_index) = core.with_registry(|registry| {
        let pane = registry
            .pane(base_pane)
            .expect("visible pane must be registered");
        let key = pane
            .window_key()
            .expect("visible pane must have a window");
        let window = registry
            .window_storage(key)
            .expect("visible window must be registered");
        let size = window.size();
        (
            key,
            size.width,
            size.height,
            window
                .z_order_keys()
                .count(),
        )
    });
    if position_y as u32 >= window_height || position_x as u32 >= window_width {
        return Vec::new();
    }
    // `position_x` was clamped to `[0, sx)`.
    if position_x as u32 + width > window_width {
        width = window_width - position_x as u32;
    }
    let mut ranges = vec![VisibleRange {
        px: position_x as u32,
        nx: width,
    }];
    let mut found_base_pane = false;
    while z_index != 0 {
        z_index -= 1;
        let (pane_key, geometry, floating, visible, scrollbar_position, scrollbar_width) =
            core.with_registry(|registry| {
                let window = registry
                    .window_storage(window_key)
                    .expect("visible window must be registered");
                let key = window.z_order()[z_index];
                let pane = registry
                    .pane(key)
                    .expect("visible pane must be registered");
                let reserves_scrollbar = pane.reserves_scrollbar(window, registry);
                let scrollbar_position = if reserves_scrollbar {
                    window
                        .scrollbar()
                        .1
                } else {
                    ScrollbarPosition::Right
                };
                let scrollbar_width = if reserves_scrollbar {
                    pane.scrollbar_style()
                        .scrollbar_width()
                        + pane
                            .scrollbar_style()
                            .scrollbar_pad()
                } else {
                    0
                };
                (
                    key,
                    (pane.position(), pane.size()),
                    pane.is_floating(window.layout()),
                    pane.is_visible(window),
                    scrollbar_position,
                    scrollbar_width,
                )
            });
        if pane_key == base_pane {
            found_base_pane = true;
        } else {
            let (position, size) = geometry;
            let (pane_x, pane_y) = (position.x, position.y);
            let (pane_width, pane_height) = (size.width, size.height);
            let borderless = floating
                && core
                    .panes()
                    .pane_border_lines(pane_key)
                    == PaneBorderLines::PANE_LINES_NONE;
            let (top_border, bottom_border) = if borderless {
                (pane_y, pane_y + pane_height as i32 - 1)
            } else {
                let top_border = if pane_y > 0 { pane_y - 1 } else { 0 };
                (top_border, pane_y + pane_height as i32)
            };
            if found_base_pane
                && visible
                && position_y >= top_border
                && position_y <= bottom_border
                && (floating || (position_y != top_border && position_y != bottom_border))
            {
                let mut index = 0;
                while index < ranges.len() {
                    let range = ranges[index];
                    if range.nx != 0 {
                        let (mut left_border, mut right_border) = if borderless {
                            (pane_x, pane_x + pane_width as i32 - 1)
                        } else if scrollbar_position == ScrollbarPosition::Left {
                            ((pane_x - 1 - scrollbar_width).max(0), pane_x + pane_width as i32)
                        } else {
                            ((pane_x - 1).max(0), pane_x + pane_width as i32 + scrollbar_width)
                        };
                        left_border = left_border.max(0);
                        if right_border >= 0 {
                            if borderless && right_border >= window_width as i32 {
                                // Entering this block requires `position_x < sx`, so `sx >= 1`.
                                right_border = (window_width - 1) as i32;
                            } else if !borderless && right_border > window_width as i32 {
                                right_border = (window_width - 1) as i32;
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
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caller_owns_clipped_ranges_without_a_pane() {
        let ranges = window_visible_ranges(None, -2, 0, 5);
        assert_eq!(ranges.len(), 1);
        assert_eq!((ranges[0].px, ranges[0].nx), (0, 3));

        assert!(window_visible_ranges(None, -5, 0, 5).is_empty());
        assert!(window_visible_ranges(None, 0, -1, 5).is_empty());
        assert!(window_visible_ranges(None, 0, 0, 0).is_empty());
    }
}
