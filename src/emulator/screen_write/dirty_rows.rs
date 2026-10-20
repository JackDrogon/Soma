use crate::kernel::colour::Colour;

/// Pane-owned rows and scrolling held until synchronized output ends.
#[derive(Debug, Default)]
pub struct DirtyRows {
    rows: Vec<bool>,
    scroll: SyncScroll,
}

/// Deferred upward scroll in inclusive screen-row bounds; a zero count means no pending operation.
/// The background is the erase colour for newly exposed rows, not their retained cell style.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SyncScroll {
    /// Inclusive first visible row of the scrolling region.
    pub upper: u32,
    /// Inclusive last visible row of the scrolling region.
    pub lower: u32,
    /// Upward scroll distance in rows; zero denotes an empty pending operation.
    pub count: u32,
    pub background: Colour,
}

impl DirtyRows {
    /// Borrows dirty flags indexed by visible screen row; empty until the tracker is allocated.
    pub(crate) fn rows_mut(&mut self) -> &mut Vec<bool> {
        &mut self.rows
    }

    /// Forgets dirty rows and pending scrolling after sync output finishes, retaining row capacity.
    pub fn clear(&mut self) {
        self.rows
            .clear();
        self.scroll
            .count = 0;
    }

    /// Sizes the tracker for a screen; resizing an existing tracker dirties all rows and cancels its scroll.
    /// Port of `screen_write_sync_allocate_dirty()`; initial allocation starts clean.
    fn allocate(&mut self, height: u32) {
        if self
            .rows
            .len()
            == height as usize
        {
            return;
        }
        let resized = !self
            .rows
            .is_empty();
        self.rows
            .clear();
        self.rows
            .resize(height as usize, resized);
        if resized {
            self.scroll
                .count = 0;
        }
    }

    /// Marks the in-bounds range `y..y + count` for deferred redraw at the current screen height.
    /// If a nonempty tracker changes height, marks the whole resized screen instead; no output is emitted.
    pub fn mark(&mut self, height: u32, y: u32, count: u32) {
        self.allocate(height);
        self.rows[y as usize..(y + count) as usize].fill(true);
    }

    /// Moves dirty rows with the grid; only newly exposed rows need painting after the scroll.
    pub(crate) fn scroll(&mut self, height: u32, upper: u32, lower: u32, count: u32, background: Colour) {
        self.allocate(height);
        if self
            .scroll
            .count
            != 0
            && (self
                .scroll
                .upper
                != upper
                || self
                    .scroll
                    .lower
                    != lower
                || self
                    .scroll
                    .background
                    != background)
        {
            self.rows
                .fill(true);
            self.scroll
                .count = 0;
            return;
        }
        self.rows
            .copy_within((upper + count) as usize..=lower as usize, upper as usize);
        self.rows[(lower + 1 - count) as usize..=lower as usize].fill(true);
        self.scroll = SyncScroll {
            upper,
            lower,
            background,
            count: self
                .scroll
                .count
                + count,
        };
        if self
            .scroll
            .count
            >= lower + 1 - upper
        {
            self.rows[upper as usize..=lower as usize].fill(true);
            self.scroll
                .count = 0;
        }
    }

    /// Transfers a pending scroll to the emitter once, clearing only its count; `None` means no scroll.
    pub(crate) fn take_scroll(&mut self) -> Option<SyncScroll> {
        if self
            .scroll
            .count
            == 0
        {
            return None;
        }
        let scroll = self.scroll;
        self.scroll
            .count = 0;
        Some(scroll)
    }

    /// Marks the remembered inclusive scroll region when incremental scrolling falls back to redraw.
    ///
    /// # Panics
    /// Panics unless the remembered region lies within the currently allocated dirty rows.
    pub(crate) fn redraw_scroll_region(&mut self) {
        self.rows[self
            .scroll
            .upper as usize
            ..=self
                .scroll
                .lower as usize]
            .fill(true);
    }
}

#[cfg(test)]
mod tests {
    use super::DirtyRows;

    mod marking {
        use super::*;

        /// Given no pending rows, when marking a span, then only that span becomes dirty.
        #[test]
        fn first_span_does_not_dirty_other_rows() {
            // Given
            let mut dirty = DirtyRows::default();
            // When
            dirty.mark(4, 1, 2);
            // Then
            assert_eq!(dirty.rows, [false, true, true, false], "dirty span: {dirty:?}");
        }

        /// Given a dirty screen, when resized, then every row is marked for redraw.
        #[test]
        fn resize_invalidates_all_rows() {
            // Given
            let mut dirty = DirtyRows {
                rows: vec![false, true],
                ..DirtyRows::default()
            };
            // When
            dirty.mark(4, 2, 1);
            // Then
            assert_eq!(dirty.rows, [true; 4], "resized dirty span: {dirty:?}");
        }
    }

    #[test]
    fn accumulated_scroll_aligns_dirty_rows_and_is_taken_once() {
        let mut dirty = DirtyRows::default();
        dirty.mark(6, 3, 1);
        dirty.scroll(6, 1, 5, 1, crate::kernel::colour::Colour::Default);
        dirty.scroll(6, 1, 5, 1, crate::kernel::colour::Colour::Default);
        assert_eq!(dirty.rows, [false, true, false, false, true, true]);
        assert_eq!(
            dirty
                .take_scroll()
                .unwrap()
                .count,
            2
        );
        assert!(
            dirty
                .take_scroll()
                .is_none()
        );
    }

    #[test]
    fn resize_or_region_change_discards_deferred_scroll() {
        let mut dirty = DirtyRows::default();
        dirty.scroll(6, 1, 5, 1, crate::kernel::colour::Colour::Default);
        dirty.mark(4, 0, 1);
        assert_eq!(dirty.rows, [true; 4]);
        assert!(
            dirty
                .take_scroll()
                .is_none()
        );
        dirty.clear();
        dirty.scroll(6, 1, 5, 1, crate::kernel::colour::Colour::Default);
        dirty.scroll(6, 0, 5, 1, crate::kernel::colour::Colour::Default);
        assert_eq!(dirty.rows, [true; 6]);
        assert!(
            dirty
                .take_scroll()
                .is_none()
        );
    }
}
