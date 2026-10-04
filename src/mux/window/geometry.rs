use super::*;
use crate::geometry::{Point, Rect, Size};
use crate::mux::model::ModelRegistry;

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
                .scrollbar_style()
                .scrollbar_width()
                + self
                    .scrollbar_style()
                    .scrollbar_pad()) as u32
        } else {
            0
        };
        Rect {
            origin: Point {
                x: self
                    .position()
                    .x
                    - if window
                        .scrollbar()
                        .1
                        == ScrollbarPosition::Left
                    {
                        scrollbar_width as i32
                    } else {
                        0
                    },
                y: self
                    .position()
                    .y,
            },
            size: Size {
                width: self
                    .size()
                    .width
                    + scrollbar_width,
                height: self
                    .size()
                    .height,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::window::test_support::window_empty;

    mod full_geometry {
        use super::*;

        /// Given a pane at a negative offset without a reserved scrollbar, when measured, then its rect is exact.
        #[test]
        fn an_unreserved_scrollbar_leaves_position_and_size_unchanged() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let window = test_support::window(&core, Size::default());
            let mut pane = Pane::empty();
            let position = Point {
                x: -3,
                y: 7,
            };
            let size = Size {
                width: 12,
                height: 4,
            };
            pane.set_position(position);
            pane.queue_resize(size.width, size.height);

            // When
            let geometry = core.with_registry(|registry| pane.full_geometry(&window, registry));

            // Then
            assert_eq!(
                geometry,
                Rect {
                    origin: position,
                    size
                }
            );
        }
    }

    mod terminal_resize {
        use super::*;

        /// Given a PTY pane, when resized, then the kernel observes the same low-16-bit dimensions.
        #[test]
        fn pty_resize_keeps_dimension_truncation() {
            // Given
            let pty = crate::platform::pty::open_pty(None, None).unwrap();
            let mut pane = Pane::empty();
            pane.install_endpoint(*crate::app::endpoint::test_support::pending_endpoint(pty.master, true, true));
            // When
            pane.send_resize(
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
        window.set_size(Size {
            width,
            height,
        });
        let window_key = registry.insert_window(window);
        registry
            .window_mut(window_key)
            .unwrap()
            .bind(WindowId::new(0), window_key);
        let mut keys = Vec::new();
        for &(x, y, width, height) in panes {
            let mut pane = Box::new(Pane::empty());
            pane.move_to_window(window_key);
            pane.set_position(Point {
                x,
                y,
            });
            pane.queue_resize(width, height);
            let key = PaneRecordsMut::new(&mut registry).create_pane(pane);
            keys.push(key);
        }
        let window = registry
            .window_mut(window_key)
            .unwrap();
        for (index, &key) in keys
            .iter()
            .enumerate()
        {
            window.insert_pane_at(index, index, key);
        }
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
            .set_active_point(2);
        registry
            .pane_mut(panes[3])
            .unwrap()
            .set_active_point(9);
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
