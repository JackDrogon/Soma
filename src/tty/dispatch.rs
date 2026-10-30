use smallvec::SmallVec;
use std::ops::Range;

use crate::emulator::screen_output::DrawingRanges;
use crate::mux::window::VisibleRange;

/// Projects mux spans while keeping inline rows inline and reusing spilled storage in place.
pub fn project_ranges(ranges: SmallVec<[VisibleRange; 2]>) -> DrawingRanges {
    if !ranges.spilled() {
        return ranges
            .into_iter()
            .map(|range| range.px..range.px + range.nx)
            .collect();
    }
    // Both elements have the same size/alignment; Vec's in-place collect retains the original allocation.
    let projected: Vec<Range<u32>> = ranges
        .into_vec()
        .into_iter()
        .map(|range| range.px..range.px + range.nx)
        .collect();
    SmallVec::from_vec(projected)
}
