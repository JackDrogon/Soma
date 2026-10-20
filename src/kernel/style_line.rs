use crate::kernel::style::StyleRange;
use bstr::BString;

/// Mouse-sensitive spans in the order produced while drawing a status line.
#[derive(Default)]
pub struct StyleRanges {
    ranges: Vec<StyleRange>,
}

/// Cached text and mouse ranges for one rendered status line.
#[derive(Default)]
pub struct StyleLine {
    expanded: Option<BString>,
    ranges: StyleRanges,
}

impl StyleLine {
    /// Owns the expanded bytes and the ranges produced by the same completed draw.
    pub fn new(expanded: BString, ranges: StyleRanges) -> Self {
        Self {
            expanded: Some(expanded),
            ranges,
        }
    }

    /// Bytes from the last completed draw, or `None` when the line cache is invalid.
    pub fn expanded(&self) -> Option<&BString> {
        self.expanded
            .as_ref()
    }

    /// Mouse spans belonging to the cached draw, in output-column coordinates.
    pub fn ranges(&self) -> &StyleRanges {
        &self.ranges
    }

    /// Exclusive access to rebuild mouse spans before committing the new expanded bytes.
    pub fn ranges_mut(&mut self) -> &mut StyleRanges {
        &mut self.ranges
    }

    /// Commits the format only after its new ranges have been drawn.
    pub fn cache_expanded(&mut self, expanded: Option<BString>) {
        self.expanded = expanded;
    }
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

    /// Appends a composed half-open column span without changing overlap precedence.
    pub fn push(&mut self, range: StyleRange) {
        self.ranges
            .push(range);
    }
}

#[cfg(test)]
mod tests {
    use super::StyleLine;
    use super::StyleRanges;
    use crate::kernel::style::{RangeString, RangeType, StyleRange};
    use bstr::BString;

    /// Given cached text and mouse spans, when the line is discarded, then neither cache survives.
    #[test]
    fn replacing_a_line_clears_text_and_mouse_ranges() {
        let mut line = StyleLine {
            expanded: Some(BString::from(b"text-\xff")),
            ..StyleLine::default()
        };
        line.ranges
            .push(StyleRange {
                range_type: RangeType::Window,
                range_argument: 1,
                range_string: RangeString::default(),
                start: 2,
                end: 6,
            });

        line = StyleLine::default();

        assert_eq!(line.expanded, None);
        assert!(
            line.ranges
                .get_range(2)
                .is_none()
        );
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
}
