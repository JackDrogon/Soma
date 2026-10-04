use crate::geometry::{Point, Rect};

#[derive(Default)]
pub struct VisibleRanges {
    ranges: Vec<VisibleRange>,
}

impl VisibleRanges {
    pub(crate) fn as_slice(&self) -> &[VisibleRange] {
        &self.ranges
    }

    /// Zero-width spans do not expose cells, even when the clipping result has entries.
    pub(crate) fn is_empty(&self) -> bool {
        self.ranges
            .iter()
            .all(|range| range.nx == 0)
    }

    pub(crate) fn show_line(&mut self, column: u32, width: u32) {
        self.ranges
            .clear();
        self.ranges
            .push(VisibleRange {
                px: column,
                nx: width,
            });
    }

    /// Reuses the clipping buffer for the parts of a row not covered by an overlay.
    pub(crate) fn exclude_overlay(&mut self, overlay: Rect, line: Point, width: u32) {
        let origin = overlay.origin;
        let size = overlay.size;
        // Terminal-reported mouse positions and dimensions may reach the u32 edge.
        let bottom = origin
            .y
            .wrapping_add(size.height)
            .wrapping_sub(1);
        if line.y < origin.y || line.y > bottom {
            self.show_line(line.x, width);
            return;
        }
        let first = if line.x < origin.x {
            VisibleRange {
                px: line.x,
                nx: (origin.x - line.x).min(width),
            }
        } else {
            VisibleRange {
                px: 0,
                nx: 0,
            }
        };
        let overlay_end = origin
            .x
            .wrapping_add(size.width)
            .max(line.x);
        let input_end = line
            .x
            .wrapping_add(width);
        let second = if input_end > overlay_end {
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
        self.ranges
            .clear();
        self.ranges
            .extend([first, second]);
    }
}

#[derive(Copy, Clone)]
pub struct VisibleRange {
    pub px: u32,
    pub nx: u32,
}

bitflags::bitflags! {
    /// Pane state bits matching the fixed tmux pane flags.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct PaneFlags: i32 {
        const REDRAW = 0x1;
        const DROP = 0x2;
        const FOCUSED = 0x4;
        const VISITED = 0x8;
        const ZOOMED = 0x10;
        const NEWSTATUS = 0x20;
        const INPUTOFF = 0x40;
        const CHANGED = 0x80;
        const EXITED = 0x100;
        const STATUSREADY = 0x200;
        const STATUSDRAWN = 0x400;
        const EMPTY = 0x800;
        const STYLECHANGED = 0x1000;
        const THEMECHANGED = 0x2000;
        const UNSEENCHANGES = 0x4000;
        const REDRAWSCROLLBAR = 0x8000;
        const DESTROYED = 0x10000;
        const CMDRUNNING = 0x20000;
        const ACTIVITY = 0x40000;
        const CLOSEONCLICK = 0x80000;
        const CAPTUREALLKEYS = 0x100000;
        const FLOATOVERZOOM = 0x200000;
        const CLOSEONCANCEL = 0x400000;
    }
}

#[derive(Copy, Clone)]
pub struct PaneBufferOffset {
    pub used: usize,
}

/// A pane size transition waiting to be applied to the PTY.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PaneResize {
    width: u32,
    height: u32,
    old_width: u32,
    old_height: u32,
}

impl PaneResize {
    #[inline]
    pub(super) fn new(width: u32, height: u32, old_width: u32, old_height: u32) -> Self {
        Self {
            width,
            height,
            old_width,
            old_height,
        }
    }

    /// Returns the new pane size.
    #[inline]
    pub(crate) fn size(self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Returns the pane size before this transition.
    #[inline]
    pub(crate) fn old_size(self) -> (u32, u32) {
        (self.old_width, self.old_height)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneBorderLines(u32);

impl PaneBorderLines {
    pub const PANE_LINES_SINGLE: Self = Self(0);
    pub const PANE_LINES_DOUBLE: Self = Self(1);
    pub const PANE_LINES_HEAVY: Self = Self(2);
    pub const PANE_LINES_SIMPLE: Self = Self(3);
    pub const PANE_LINES_NUMBER: Self = Self(4);
    pub const PANE_LINES_SPACES: Self = Self(5);
    pub const PANE_LINES_NONE: Self = Self(6);
    pub const PANE_LINES_ROUNDED: Self = Self(7);

    /// The number stored by the `pane-border-lines` option.
    pub(crate) const fn choice(self) -> i64 {
        self.0 as i64
    }

    /// Unknown option values retain the single-line drawing fallback and the original narrowing.
    pub(crate) fn from_option(choice: i64) -> Self {
        Self::try_from(choice).unwrap_or_else(|choice| Self(choice as u32))
    }
}

impl TryFrom<i64> for PaneBorderLines {
    type Error = i64;

    fn try_from(choice: i64) -> Result<Self, Self::Error> {
        match choice {
            0..=7 => Ok(Self(choice as u32)),
            _ => Err(choice),
        }
    }
}

pub const DEFAULT_XPIXEL: i32 = 16;
pub const DEFAULT_YPIXEL: i32 = 32;
pub const WINDOW_PANE_NO_MODE: i32 = 0;
pub const WINDOW_PANE_COPY_MODE: i32 = 1;
pub const WINDOW_PANE_VIEW_MODE: i32 = 2;
pub(crate) const BORDER_COLOUR_INDICATOR: i32 = 1;
pub(crate) const MIN_PANE_SIZE: u32 = 1;
pub(crate) const MAX_PANE_SIZE: u32 = 10000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ScrollbarMode {
    #[default]
    Off,
    Modal,
    On,
    AutoHide,
}

impl ScrollbarMode {
    pub(crate) fn from_option(value: i64) -> Self {
        match value {
            0 => Self::Off,
            1 => Self::Modal,
            2 => Self::On,
            3 => Self::AutoHide,
            _ => unreachable!("validated pane-scrollbars choice"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ScrollbarPosition {
    #[default]
    Right,
    Left,
}

impl ScrollbarPosition {
    pub(crate) fn from_option(value: i64) -> Self {
        match value {
            0 => Self::Right,
            1 => Self::Left,
            _ => unreachable!("validated pane-scrollbars-position choice"),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    mod border_choices {
        use super::*;
        use crate::terminal::grid::{CellAttributes, GRID_DEFAULT_CELL};
        use crate::terminal::screen_write::BorderCellType;

        #[test]
        fn each_style_keeps_its_option_choice() {
            let styles = [
                PaneBorderLines::PANE_LINES_SINGLE,
                PaneBorderLines::PANE_LINES_DOUBLE,
                PaneBorderLines::PANE_LINES_HEAVY,
                PaneBorderLines::PANE_LINES_SIMPLE,
                PaneBorderLines::PANE_LINES_NUMBER,
                PaneBorderLines::PANE_LINES_SPACES,
                PaneBorderLines::PANE_LINES_NONE,
                PaneBorderLines::PANE_LINES_ROUNDED,
            ];
            for (choice, style) in styles
                .into_iter()
                .enumerate()
            {
                assert_eq!(style.choice(), choice as i64);
                assert_eq!(PaneBorderLines::try_from(choice as i64), Ok(style));
                assert_eq!(PaneBorderLines::from_option(choice as i64), style);
            }
        }

        #[test]
        fn unknown_option_choices_are_rejected() {
            for choice in [-1, 8, 99, i64::MAX] {
                assert_eq!(PaneBorderLines::try_from(choice), Err(choice));
            }
        }

        #[test]
        fn unknown_styles_keep_the_single_line_fallback() {
            let mut cell = GRID_DEFAULT_CELL;
            BorderCellType::DownRight.set_pane_cell(PaneBorderLines::from_option(99), None, &mut cell);
            assert_eq!(
                cell.character
                    .as_bytes(),
                b"l"
            );
            assert!(
                cell.attributes
                    .contains(CellAttributes::CHARSET)
            );
        }
    }

    mod visibility {
        use super::*;
        use crate::geometry::{Point, Rect, Size};

        /// Given a fully covered row, when the next row is outside the overlay, then previous clipping is replaced.
        #[test]
        fn an_uncovered_row_replaces_a_fully_hidden_row() {
            // Given
            let mut ranges = VisibleRanges::default();
            let overlay = Rect {
                origin: Point {
                    x: 0,
                    y: 0,
                },
                size: Size {
                    width: 10,
                    height: 1,
                },
            };
            ranges.exclude_overlay(
                overlay,
                Point {
                    x: 0,
                    y: 0,
                },
                10,
            );
            assert!(ranges.is_empty());

            // When
            ranges.exclude_overlay(
                overlay,
                Point {
                    x: 2,
                    y: 1,
                },
                5,
            );

            // Then
            assert!(!ranges.is_empty());
            assert_eq!(
                ranges
                    .ranges
                    .len(),
                1
            );
            assert_eq!((ranges.ranges[0].px, ranges.ranges[0].nx), (2, 5));
        }

        /// Given an overlay inside a row, when it is excluded, then the cells on both sides stay visible.
        #[test]
        fn overlay_range_keeps_cells_on_both_sides() {
            // Given
            let mut ranges = VisibleRanges::default();

            // When
            ranges.exclude_overlay(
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
            );

            // Then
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
}
