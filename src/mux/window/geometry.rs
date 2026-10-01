use super::*;
use crate::geometry::{Point, Rect, Size};
use crate::mux::model::ModelRegistry;

pub(crate) fn window_pane_send_resize(pane: &Pane, size: Size, pixels: Size) {
    let Some(descriptor) = pane.descriptor() else {
        return;
    };
    crate::log_debug!(
        "window_pane_send_resize: %{} resize to {},{}",
        pane.id
            .get(),
        size.width,
        size.height
    );
    if let Err(error) = crate::platform::osdep_linux::set_terminal_size(descriptor, size, pixels) {
        crate::fatal!(error, "ioctl failed");
    }
}

pub(crate) fn window_pane_contains(core: &CoreState, pane: PaneKey, point: Point) -> bool {
    Windows::new(core).pane_contains(pane, point.x, point.y, false)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Rect<i32> {
    pub(super) fn contains(
        self,
        x: u32,
        y: u32,
        floating: bool,
        lines: PaneBorderLines,
        top_status: bool,
    ) -> bool {
        if floating && lines == PaneBorderLines::PANE_LINES_NONE {
            return x as i32
                >= self
                    .origin
                    .x
                && (x as i32)
                    < self
                        .origin
                        .x
                        + self
                            .size
                            .width as i32
                && y as i32
                    >= self
                        .origin
                        .y
                && (y as i32)
                    < self
                        .origin
                        .y
                        + self
                            .size
                            .height as i32;
        }
        let left = self
            .origin
            .x
            - i32::from(floating);
        let top = self
            .origin
            .y
            - i32::from(floating || top_status);
        x as i32 >= left
            && x <= (self
                .origin
                .x
                + self
                    .size
                    .width as i32) as u32
            && y as i32 >= top
            && y <= (self
                .origin
                .y
                + self
                    .size
                    .height as i32) as u32
    }
}

impl Pane {
    pub(crate) fn full_geometry(&self, window: &Window, registry: &ModelRegistry) -> Rect<i32> {
        let scrollbar_width = if self.reserves_scrollbar(window, registry) {
            (self
                .scrollbar_style
                .scrollbar_width()
                + self
                    .scrollbar_style
                    .scrollbar_pad()) as u32
        } else {
            0
        };
        Rect {
            origin: Point {
                x: self.xoff
                    - if window.sb_pos == PANE_SCROLLBARS_LEFT {
                        scrollbar_width as i32
                    } else {
                        0
                    },
                y: self.yoff,
            },
            size: Size {
                width: self.sx + scrollbar_width,
                height: self.sy,
            },
        }
    }
}

pub(crate) fn window_pane_adjacent(core: &CoreState, pane: PaneKey, direction: Direction) -> Option<PaneKey> {
    Windows::new(core).adjacent_pane(pane, direction)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod terminal_resize {
        use super::*;

        /// Given a PTY pane, when resized, then the kernel observes the same low-16-bit dimensions.
        #[test]
        fn pty_resize_keeps_dimension_truncation() {
            // Given
            let pty = nix::pty::openpty(None, None).unwrap();
            let mut pane = Pane::empty();
            pane.endpoint = Some(*crate::app::endpoint::test_support::pending_endpoint(pty.master, true, true));
            // When
            window_pane_send_resize(
                &pane,
                Size {
                    width: 65536 + 83,
                    height: 65536 + 27,
                },
                Size {
                    width: 8,
                    height: 16,
                },
            );
            // Then
            let mut command = std::process::Command::new("/usr/bin/timeout");
            command
                .args(["2", "/bin/stty", "size"])
                .stdin(std::process::Stdio::from(pty.slave));
            let output = command
                .output()
                .unwrap();
            assert!(
                output
                    .status
                    .success(),
                "stty failed: {output:?}"
            );
            assert_eq!(output.stdout, b"27 83\n");
        }
    }

    fn fixture(
        width: u32,
        height: u32,
        panes: &[(i32, i32, u32, u32)],
    ) -> (ModelRegistry, WindowKey, Vec<PaneKey>) {
        let mut registry = ModelRegistry::new();
        let mut window = Box::new(window_empty());
        window.sx = width;
        window.sy = height;
        let window_key = registry
            .try_insert_window(window)
            .unwrap_or_else(|_| panic!("window fixture"));
        registry
            .window_mut(window_key)
            .unwrap()
            .key = Some(window_key);
        let mut keys = Vec::new();
        for &(x, y, width, height) in panes {
            let mut pane = Box::new(Pane::empty());
            pane.window = Some(window_key);
            pane.xoff = x;
            pane.yoff = y;
            pane.sx = width;
            pane.sy = height;
            let key = registry
                .try_insert_pane(pane)
                .unwrap_or_else(|_| panic!("pane fixture"));
            registry
                .pane_mut(key)
                .unwrap()
                .key = Some(key);
            keys.push(key);
        }
        registry
            .window_mut(window_key)
            .unwrap()
            .panes = keys.clone();
        (registry, window_key, keys)
    }

    #[test]
    fn directions_find_neighbors_and_wrap_in_both_axes() {
        let (registry, key, panes) = fixture(11, 11, &[(0, 0, 5, 5), (6, 0, 5, 5), (0, 6, 5, 5), (6, 6, 5, 5)]);
        let window = registry
            .window(key)
            .unwrap();
        let first = registry
            .pane(panes[0])
            .unwrap();
        for (direction, expected) in [
            (Direction::Up, panes[2]),
            (Direction::Down, panes[2]),
            (Direction::Left, panes[1]),
            (Direction::Right, panes[1]),
        ] {
            assert_eq!(window.adjacent_pane(&registry, first, direction, PaneStatus::Off), Some(expected));
        }
        let last = registry
            .pane(panes[3])
            .unwrap();
        assert_eq!(window.adjacent_pane(&registry, last, Direction::Down, PaneStatus::Off), Some(panes[1]));
        assert_eq!(window.adjacent_pane(&registry, last, Direction::Right, PaneStatus::Off), Some(panes[2]));
    }

    #[test]
    fn activity_ties_keep_first_and_nonoverlapping_panes_are_excluded() {
        let (mut registry, key, panes) =
            fixture(21, 11, &[(0, 0, 10, 5), (0, 6, 5, 5), (6, 6, 4, 5), (15, 6, 5, 5)]);
        let window = registry
            .window(key)
            .unwrap();
        let first = registry
            .pane(panes[0])
            .unwrap();
        assert_eq!(window.adjacent_pane(&registry, first, Direction::Down, PaneStatus::Off), Some(panes[1]));
        registry
            .pane_mut(panes[2])
            .unwrap()
            .active_point = 2;
        registry
            .pane_mut(panes[3])
            .unwrap()
            .active_point = 9;
        let window = registry
            .window(key)
            .unwrap();
        let first = registry
            .pane(panes[0])
            .unwrap();
        assert_eq!(window.adjacent_pane(&registry, first, Direction::Down, PaneStatus::Off), Some(panes[2]));
        assert_eq!(window.adjacent_pane(&registry, first, Direction::Right, PaneStatus::Off), None);
    }

    #[test]
    fn vertical_wrap_respects_top_and_bottom_status_rows() {
        for (status, top, bottom, height) in [(PaneStatus::Top, 1, 7, 5), (PaneStatus::Bottom, 0, 6, 5)] {
            let (registry, key, panes) = fixture(10, 12, &[(0, top, 10, 5), (0, bottom, 10, height)]);
            let window = registry
                .window(key)
                .unwrap();
            assert_eq!(
                window.adjacent_pane(
                    &registry,
                    registry
                        .pane(panes[0])
                        .unwrap(),
                    Direction::Up,
                    status
                ),
                Some(panes[1])
            );
            assert_eq!(
                window.adjacent_pane(
                    &registry,
                    registry
                        .pane(panes[1])
                        .unwrap(),
                    Direction::Down,
                    status
                ),
                Some(panes[0])
            );
        }
    }

    #[test]
    fn containment_distinguishes_tiled_floating_and_borderless_edges() {
        let geometry = Rect {
            origin: Point {
                x: 3,
                y: 4,
            },
            size: Size {
                width: 5,
                height: 6,
            },
        };
        let border = PaneBorderLines::PANE_LINES_SINGLE;
        assert!(geometry.contains(8, 10, false, border, false));
        assert!(!geometry.contains(2, 3, false, border, false));
        assert!(geometry.contains(2, 3, true, border, false));
        assert!(!geometry.contains(8, 10, true, PaneBorderLines::PANE_LINES_NONE, false));
        assert!(geometry.contains(3, 3, false, border, true));
    }
}
