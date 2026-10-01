use super::*;
use crate::geometry::{Point, Rect, Size};

pub fn server_client_ranges_is_empty(ranges: &VisibleRanges) -> bool {
    ranges
        .ranges
        .iter()
        .all(|range| range.nx == 0)
}
pub fn server_client_overlay_range(overlay: Rect, line: Point, width: u32, ranges: &mut VisibleRanges) {
    let Rect {
        origin: Point {
            x: overlay_x,
            y: overlay_y,
        },
        size: Size {
            width: overlay_width,
            height: overlay_height,
        },
    } = overlay;
    let Point {
        x: line_x,
        y: line_y,
    } = line;
    // A popup dragged by a terminal-reported mouse position can reach the u32 edge.
    let bottom = overlay_y
        .wrapping_add(overlay_height)
        .wrapping_sub(1);
    if line_y < overlay_y || line_y > bottom {
        let visible_ranges = &mut ranges.ranges;
        visible_ranges.clear();
        visible_ranges.push(VisibleRange {
            px: line_x,
            nx: width,
        });
        return;
    }
    let first_range = if line_x < overlay_x {
        VisibleRange {
            px: line_x,
            nx: (overlay_x - line_x).min(width),
        }
    } else {
        VisibleRange {
            px: 0,
            nx: 0,
        }
    };
    // A terminal-reported width can wrap the popup or redraw span.
    let mut overlay_end = overlay_x.wrapping_add(overlay_width);
    if line_x > overlay_end {
        overlay_end = line_x;
    }
    let input_end = line_x.wrapping_add(width);
    let second_range = if input_end > overlay_end {
        VisibleRange {
            px: overlay_end,
            nx: input_end - overlay_end,
        }
    } else {
        VisibleRange {
            px: 0,
            nx: 0,
        }
    };
    let visible_ranges = &mut ranges.ranges;
    visible_ranges.clear();
    visible_ranges.push(first_range);
    visible_ranges.push(second_range);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_range_keeps_cells_on_both_sides() {
        let mut ranges = VisibleRanges::default();

        server_client_overlay_range(
            Rect {
                origin: Point {
                    x: 4,
                    y: 2,
                },
                size: Size {
                    width: 3,
                    height: 2,
                },
            },
            Point {
                x: 2,
                y: 2,
            },
            8,
            &mut ranges,
        );

        assert_eq!(
            ranges
                .ranges
                .len(),
            2
        );
        assert_eq!((ranges.ranges[0].px, ranges.ranges[0].nx), (2, 2));
        assert_eq!((ranges.ranges[1].px, ranges.ranges[1].nx), (7, 3));
    }
}
