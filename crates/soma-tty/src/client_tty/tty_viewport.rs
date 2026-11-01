use soma_kernel::geometry::{Point, Rect, Size};
use soma_kernel::model_key::WindowKey;

use crate::client_tty::tty::Tty;

/// The current terminal view of its window, copied without exposing cached terminal state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TtyViewport {
    /// Visible rectangle in zero-based window cell coordinates, excluding status rows.
    pub area: Rect,
    /// Whether the window exceeds the terminal's available width or height.
    pub window_bigger: bool,
}

/// Value-only geometry, pan request and visible cursor sampled by the viewport caller.
#[derive(Clone, Copy)]
pub struct ViewportInput {
    /// Outer terminal dimensions in cells, including rows reserved for status.
    pub size: Size,
    /// Window targeted by the client's explicit pan request, if any.
    pub pan_window: Option<WindowKey>,
    /// Requested zero-based viewport origin in window cells, clamped during computation.
    pub pan: Point,
    /// Window currently displayed by this client.
    pub window: WindowKey,
    /// Displayed window dimensions in cells.
    pub window_size: Size,
    /// Visible cursor position in window cells for automatic following, or none when hidden.
    pub cursor: Option<Point>,
    /// Number of terminal rows reserved for the status display.
    pub status_lines: u32,
}

/// Rows the window can actually draw below the status lines.
#[inline]
pub(super) fn window_rows(terminal_height: u32, status_lines: u32) -> u32 {
    terminal_height.saturating_sub(status_lines)
}

impl ViewportInput {
    /// Allows callers to defer visible-screen sampling until cursor following is actually needed.
    pub fn needs_cursor(&self) -> bool {
        let rows = window_rows(
            self.size
                .height,
            self.status_lines,
        );
        !self.window_fits(rows) && self.pan_window != Some(self.window)
    }

    /// A fitting window bypasses both explicit pan and visible-screen sampling.
    fn window_fits(&self, rows: u32) -> bool {
        self.size
            .width
            >= self
                .window_size
                .width
            && rows
                >= self
                    .window_size
                    .height
    }

    /// Computes the visible area and clamps the returned pan state without accessing any stores.
    /// Port of `tty_window_offset1()`; available rows use the existing saturating status-height policy.
    fn window_view(&mut self) -> (bool, Rect) {
        // Step 1: a fully fitting window clears explicit panning and needs no cursor lookup.
        let size = self.size;
        let window_size = self.window_size;
        let rows = window_rows(size.height, self.status_lines);
        if self.window_fits(rows) {
            self.pan_window = None;
            let view = Rect {
                origin: Point::default(),
                size: window_size,
            };
            return (false, view);
        }
        let (width, height) = (size.width, rows);

        // Step 2: explicit pan wins over cursor following and is clamped to the remaining window extent.
        if self.pan_window == Some(self.window) {
            let pan = &mut self.pan;
            pan.x = pan
                .x
                .min(
                    window_size
                        .width
                        .saturating_sub(width),
                );
            pan.y = pan
                .y
                .min(
                    window_size
                        .height
                        .saturating_sub(height),
                );
            let view = Rect {
                origin: *pan,
                size: Size {
                    width,
                    height,
                },
            };
            return (true, view);
        }

        // Step 3: follow the visible cursor only when no explicit pan targets this window.
        let viewport = Size {
            width,
            height,
        };
        let origin = Self::cursor_offset(self.cursor, viewport, window_size);
        self.pan_window = None;
        (
            true,
            Rect {
                origin,
                size: viewport,
            },
        )
    }

    /// Cursor-following phase of `tty_window_offset1()` without client-state mutation.
    /// An invisible cursor anchors the viewport at zero; visible cursors keep upstream horizontal/vertical rules.
    fn cursor_offset(
        cursor: Option<Point>,
        Size {
            width,
            height,
        }: Size,
        window_size: Size,
    ) -> Point {
        let (mut x, mut y) = (0, 0);
        if let Some(cursor) = cursor {
            let (cursor_x, cursor_y) = (cursor.x, cursor.y);
            if cursor_x < width {
                x = 0;
            } else if cursor_x > window_size.width - width {
                x = window_size.width - width;
            } else {
                x = cursor_x - width / 2;
            }
            if cursor_y < height {
                y = 0;
            } else if cursor_y > window_size.height - height {
                y = window_size.height - height;
            } else {
                y = cursor_y - height + 1;
            }
        }
        Point {
            x,
            y,
        }
    }
}

impl TtyViewport {
    /// Returns the viewport and the pan ownership/origin to commit alongside it.
    #[must_use]
    pub fn compute(mut input: ViewportInput) -> (Self, (Option<WindowKey>, Point)) {
        let (bigger, area) = input.window_view();
        let view = Self {
            area,
            window_bigger: bigger,
        };
        (view, (input.pan_window, input.pan))
    }

    /// Updates only terminal-owned fields, returning old/new rectangles when redraw is required.
    #[must_use]
    pub fn apply(self, tty: &mut Tty) -> Option<(Rect, Rect)> {
        tty.set_window_bigger(self.window_bigger);
        let view = self.area;
        let (_, old) = tty.window_view();
        if view == old {
            return None;
        }
        let (origin, size) = (view.origin, view.size);
        tty.set_offset_x(origin.x);
        tty.set_offset_y(origin.y);
        tty.set_offset_width(size.width);
        tty.set_offset_height(size.height);
        Some((old, view))
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::owners::pinned_owners::PinnedOwners;

    use super::*;
    use crate::client_tty::tty::Tty;

    mod panning {
        use super::*;

        /// Given explicit pan beyond the current window, when updated, then status rows and window bounds clamp it.
        #[test]
        fn pan_is_clamped_after_reserving_status_rows() {
            // Given
            let window = PinnedOwners::<WindowKey, ()>::default().insert(());
            let input = ViewportInput {
                size: Size {
                    width: 40,
                    height: 20,
                },
                pan_window: Some(window),
                pan: Point {
                    x: 90,
                    y: 45,
                },
                window,
                window_size: Size {
                    width: 100,
                    height: 50,
                },
                cursor: None,
                status_lines: 2,
            };

            // When
            let (view, (pan_window, pan)) = TtyViewport::compute(input);
            let TtyViewport {
                window_bigger: bigger,
                area,
            } = view;

            // Then
            assert!(bigger, "oversized window was not marked bigger");
            assert_eq!(
                area,
                Rect {
                    origin: Point {
                        x: 60,
                        y: 32
                    },
                    size: Size {
                        width: 40,
                        height: 18
                    }
                }
            );
            assert_eq!(pan, area.origin, "clamped pan was not committed");
            assert_eq!(pan_window, Some(window), "explicit pan was cleared");
        }

        /// Given a fitting window and retained pan, when updated, then the full window is visible and pan is cleared.
        #[test]
        fn fitting_window_clears_retained_pan() {
            // Given
            let window = PinnedOwners::<WindowKey, ()>::default().insert(());
            let input = ViewportInput {
                size: Size {
                    width: 100,
                    height: 52,
                },
                pan_window: Some(window),
                pan: Point {
                    x: 9,
                    y: 8,
                },
                window,
                window_size: Size {
                    width: 100,
                    height: 50,
                },
                cursor: None,
                status_lines: 2,
            };

            // When
            let (view, (pan_window, _)) = TtyViewport::compute(input);
            let TtyViewport {
                window_bigger: bigger,
                area,
            } = view;

            // Then
            assert!(!bigger, "fitting window was marked bigger");
            assert_eq!(
                area,
                Rect {
                    origin: Point::default(),
                    size: Size {
                        width: 100,
                        height: 50
                    }
                }
            );
            assert_eq!(pan_window, None, "fitting window kept pan ownership");
        }
    }

    mod snapshot {
        use super::*;

        /// Given a panned terminal, when its view is copied, then the origin, size and bigger flag stay together.
        #[test]
        fn view_copies_the_complete_cached_area() {
            // Given
            let mut tty = Tty::new();
            tty.set_window_bigger(true);
            tty.set_offset_x(2);
            tty.set_offset_y(3);
            tty.set_offset_width(40);
            tty.set_offset_height(12);
            // When
            let (bigger, area) = tty.window_view();
            // Then
            assert!(bigger, "the window still exceeds its terminal");
            assert_eq!(
                area.origin,
                Point {
                    x: 2,
                    y: 3
                },
                "cached origin {area:?}"
            );
            assert_eq!(
                area.size,
                Size {
                    width: 40,
                    height: 12
                },
                "cached size {area:?}"
            );
        }
    }

    #[test]
    fn cursor_following_preserves_horizontal_and_vertical_rules() {
        let mut windows = PinnedOwners::<WindowKey, ()>::default();
        let window = windows.insert(());
        let previous_window = windows.insert(());
        for (cursor, expected) in [
            (None, Point::default()),
            (
                Some(Point {
                    x: 10,
                    y: 10,
                }),
                Point::default(),
            ),
            (
                Some(Point {
                    x: 70,
                    y: 40,
                }),
                Point {
                    x: 60,
                    y: 32,
                },
            ),
            (
                Some(Point {
                    x: 45,
                    y: 20,
                }),
                Point {
                    x: 25,
                    y: 3,
                },
            ),
        ] {
            let input = ViewportInput {
                size: Size {
                    width: 40,
                    height: 20,
                },
                pan_window: Some(previous_window),
                pan: Point {
                    x: 9,
                    y: 8,
                },
                window,
                window_size: Size {
                    width: 100,
                    height: 50,
                },
                cursor,
                status_lines: 2,
            };
            assert!(input.needs_cursor());
            let (view, (pan_window, pan)) = TtyViewport::compute(input);
            assert!(view.window_bigger);
            assert_eq!(
                view.area
                    .origin,
                expected
            );
            assert_eq!(
                view.area
                    .size,
                Size {
                    width: 40,
                    height: 18
                }
            );
            assert_eq!(pan_window, None);
            assert_eq!(
                pan,
                Point {
                    x: 9,
                    y: 8
                }
            );
        }
    }

    #[test]
    fn status_lines_cannot_create_rows_beyond_terminal_height() {
        assert_eq!(window_rows(4, 5), 0);
        assert_eq!(window_rows(4, 4), 0);
        assert_eq!(window_rows(4, 2), 2);
    }
}
