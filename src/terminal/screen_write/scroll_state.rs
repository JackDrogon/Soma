use super::*;

/// Scrolls awaiting emission; one batch always shares a clearing background.
#[derive(Debug, Default)]
pub(super) struct CollectedScroll {
    lines: u32,
    background: Colour,
}

impl CollectedScroll {
    pub(super) fn background(&self) -> Colour {
        self.background
    }
    pub(super) fn set_background(&mut self, background: Colour) {
        self.background = background;
    }
    pub(super) fn lines(&self) -> u32 {
        self.lines
    }
    pub(super) fn add(&mut self, lines: u32) {
        self.lines += lines;
    }
    pub(super) fn limit(&mut self, screen: &Screen) {
        self.lines = self
            .lines
            .min(screen.scroll_region_rows());
    }
    pub(super) fn reset(&mut self) {
        self.lines = 0;
        self.background = Colour::Default;
    }
}

/// A value view of the screen-owned scroll region, never a second mutable copy of it.
#[derive(Clone, Copy, Debug)]
pub(super) struct ScrollRegion {
    upper: u32,
    lower: u32,
    rows: u32,
}

impl ScrollRegion {
    pub(super) fn read(screen: &Screen) -> Self {
        let (upper, lower) = screen.scroll_region();
        Self {
            upper,
            lower,
            rows: screen.scroll_region_rows(),
        }
    }

    pub(super) fn count(self, count: u32) -> u32 {
        if count == 0 { 1 } else { count.min(self.rows) }
    }

    pub(super) fn cursor_outside(self, row: u32) -> bool {
        row < self.upper || row > self.lower
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::screen_write::test_support::ScreenOptions;

    mod scroll_limits {
        use super::*;

        /// Given a scroll region, when a collected scroll is limited, then it cannot exceed the inclusive rows.
        #[test]
        fn collected_scroll_uses_the_screens_region() {
            // Given
            let options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(options.core(), 8, 5, 0);
            screen.set_scroll_region(1, 3);
            let mut scroll = CollectedScroll::default();
            scroll.add(7);

            // When
            scroll.limit(&screen);

            // Then
            assert_eq!(scroll.lines(), 3, "scroll exceeded the region");
            assert_eq!(screen.scroll_region_rows(), 3, "inclusive region height changed");
            screen.free();
        }
    }
}
