use super::*;

pub(crate) unsafe fn server_client_overlay_visible_ranges(
    core: &CoreState,
    client: ClientKey,
    line_x: u32,
    line_y: u32,
    width: u32,
) -> Option<*mut VisibleRanges> {
    let client_pointer = core.with_registry_mut(|registry| {
        registry
            .client_mut(client)
            .map(ptr::from_mut)
    })?;
    if !(&*client_pointer).overlay_checks_content() {
        return None;
    }
    let overlay_pointer = (&mut *client_pointer)
        .overlay_pointer()
        .expect("client overlay disappeared while checking visible ranges");
    let overlay = &mut *overlay_pointer;
    Some(overlay.visible_ranges(line_x, line_y, width))
}
pub fn server_client_ranges_is_empty(ranges: &VisibleRanges) -> bool {
    ranges
        .ranges
        .iter()
        .all(|range| range.nx == 0)
}
pub unsafe fn server_client_overlay_range(
    overlay_x: u32,
    overlay_y: u32,
    overlay_width: u32,
    overlay_height: u32,
    line_x: u32,
    line_y: u32,
    width: u32,
    ranges: *mut VisibleRanges,
) {
    // A popup dragged by a terminal-reported mouse position can reach the u32 edge.
    let bottom = overlay_y
        .wrapping_add(overlay_height)
        .wrapping_sub(1);
    if line_y < overlay_y || line_y > bottom {
        let visible_ranges = &mut (*ranges).ranges;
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
    let visible_ranges = &mut (*ranges).ranges;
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

        unsafe { server_client_overlay_range(4, 2, 3, 2, 2, 2, 8, &raw mut ranges) };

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
