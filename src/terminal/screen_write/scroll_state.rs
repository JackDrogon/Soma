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
            .min(region_rows(screen));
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
    height: u32,
}

impl ScrollRegion {
    pub(super) fn read(screen: &Screen) -> Self {
        Self {
            upper: screen.scroll_upper,
            lower: screen.scroll_lower,
            height: screen
                .grid()
                .height,
        }
    }

    pub(super) fn rows(self) -> u32 {
        if self.height == 0 {
            0
        } else {
            self.lower - self.upper + 1
        }
    }

    pub(super) fn count(self, count: u32) -> u32 {
        if count == 0 { 1 } else { count.min(self.rows()) }
    }

    pub(super) fn cursor_outside(self, row: u32) -> bool {
        row < self.upper || row > self.lower
    }
}

pub(super) fn region_rows(screen: &Screen) -> u32 {
    ScrollRegion::read(screen).rows()
}
