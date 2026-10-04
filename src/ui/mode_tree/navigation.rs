/// Selected row and scroll position, kept together through list navigation.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::ui::mode_tree) struct TreeCursor {
    current: u32,
    offset: u32,
}

fn offset_if_past_window(current: u32, height: u32) -> Option<u32> {
    // A height callback can leave the list at zero rows; C then never scrolls.
    if height != 0 && current >= height {
        Some(current - height + 1)
    } else {
        None
    }
}

impl TreeCursor {
    pub(super) fn current(&self) -> u32 {
        self.current
    }
    pub(super) fn offset(&self) -> u32 {
        self.offset
    }

    pub(super) fn select_row(&mut self, row: u32) {
        self.current = row;
    }

    pub(super) fn select_top(&mut self) {
        self.current = 0;
        self.offset = 0;
    }

    pub(super) fn scroll_into_view(&mut self, height: u32) {
        if let Some(offset) = offset_if_past_window(self.current, height) {
            self.offset = offset;
        }
    }

    pub(super) fn select_tag(&mut self, found: Option<u32>, count: u32, height: u32) -> bool {
        if let Some(found) = found {
            self.current = found;
            self.offset = offset_if_past_window(found, height).unwrap_or(0);
            return true;
        }
        if self.current >= count {
            if count == 0 {
                return false;
            }
            self.current = count - 1;
            self.offset = offset_if_past_window(self.current, height).unwrap_or(0);
        }
        false
    }

    pub(super) fn select_last(&mut self, count: u32, height: u32) {
        self.current = count - 1;
        self.offset = offset_if_past_window(self.current, height).unwrap_or(0);
    }

    pub(super) fn up(&mut self, count: u32, height: u32, wrap: bool) {
        if count == 0 {
            return;
        }
        if self.current == 0 {
            if wrap {
                self.current = count - 1;
                if count >= height {
                    self.offset = count - height;
                }
            }
        } else {
            self.current -= 1;
            if self.current < self.offset {
                self.offset -= 1;
            }
        }
    }

    pub(super) fn down(&mut self, count: u32, height: u32, wrap: bool) -> bool {
        if count == 0 {
            return false;
        }
        if self.current == count - 1 {
            if !wrap {
                return false;
            }
            self.select_top();
        } else {
            self.current += 1;
            // A zero-row list can scroll once its offset is nonzero.
            let window_end = self.offset + height;
            if window_end != 0 && self.current >= window_end {
                self.offset += 1;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod navigation {
        use super::*;

        /// Given a selection beyond the viewport, when selecting a tag or the final row,
        /// then its offset follows the same boundary and a missing tag clamps the selection.
        #[test]
        fn tag_and_last_selection_keep_the_row_visible() {
            // Given
            let mut cursor = TreeCursor::default();
            cursor.select_row(7);

            // When / Then
            cursor.scroll_into_view(3);
            assert_eq!((cursor.current(), cursor.offset()), (7, 5));
            assert!(cursor.select_tag(Some(4), 8, 3));
            assert_eq!((cursor.current(), cursor.offset()), (4, 2));
            assert!(!cursor.select_tag(None, 2, 3));
            assert_eq!((cursor.current(), cursor.offset()), (1, 0));
            cursor.select_last(8, 3);
            assert_eq!((cursor.current(), cursor.offset()), (7, 5));
            assert!(cursor.select_tag(Some(2), 8, 0));
            assert_eq!((cursor.current(), cursor.offset()), (2, 0));
        }

        /// Given three rows in a two-row viewport, when navigating its edges, then wrap and scroll agree.
        #[test]
        fn navigation_wraps_and_scrolls_at_the_visible_edges() {
            // Given
            let mut cursor = TreeCursor::default();
            // When / Then
            cursor.up(3, 2, false);
            assert_eq!(cursor.current(), 0);
            cursor.up(3, 2, true);
            assert_eq!((cursor.current(), cursor.offset()), (2, 1));
            assert!(!cursor.down(3, 2, false));
            assert!(cursor.down(3, 2, true));
            assert_eq!((cursor.current(), cursor.offset()), (0, 0));
            assert!(cursor.down(3, 2, true));
            assert!(cursor.down(3, 2, true));
            assert_eq!((cursor.current(), cursor.offset()), (2, 1));
            assert!(cursor.select_tag(Some(1), 3, 2));
            assert_eq!((cursor.current(), cursor.offset()), (1, 0));
        }

        /// Given zero list height, when selecting a row, then the wrapped C boundary does not scroll it.
        #[test]
        fn zero_height_does_not_scroll_the_current_line() {
            // When / Then
            assert_eq!(offset_if_past_window(3, 0), None);
            assert_eq!(offset_if_past_window(0, 5), None);
            assert_eq!(offset_if_past_window(5, 5), Some(1));
        }

        /// Given zero list height, when moving down, then only a nonzero offset can scroll.
        #[test]
        fn zero_height_down_does_not_scroll_from_the_top() {
            // When / Then
            let mut cursor = TreeCursor::default();
            assert!(cursor.down(3, 0, false));
            assert_eq!((cursor.current(), cursor.offset()), (1, 0));
            cursor.offset = 1;
            assert!(cursor.down(3, 0, false));
            assert_eq!((cursor.current(), cursor.offset()), (2, 2));
            cursor.current = 4;
            cursor.offset = 0;
            assert!(cursor.down(7, 4, false));
            assert_eq!((cursor.current(), cursor.offset()), (5, 1));
        }
    }
}
