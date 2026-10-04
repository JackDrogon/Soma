use super::*;
use crate::app::core::CoreState;
use crate::geometry::{Point, Rect, Size};
use crate::mux::model::{SessionKey, WindowKey};

/// The current terminal view of its window, copied without exposing cached terminal state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TtyViewport {
    pub(crate) area: Rect,
    pub(crate) window_bigger: bool,
}

struct ViewportInput {
    session: SessionKey,
    size: Size,
    pan_window: Option<WindowKey>,
    pan: Point,
}

impl From<&Client> for ViewportInput {
    fn from(client: &Client) -> Self {
        Self {
            session: client
                .session_key()
                .expect("attached client has no session"),
            size: Size {
                width: client
                    .tty()
                    .width,
                height: client
                    .tty()
                    .height,
            },
            pan_window: client.pan_window_key(),
            pan: client.pan(),
        }
    }
}

/// Rows the window can actually draw below the status lines.
#[inline]
pub(super) fn window_rows(terminal_height: u32, status_lines: u32) -> u32 {
    terminal_height.saturating_sub(status_lines)
}

/// Copies the current window's drawing geometry in one registry borrow, before status or screen reads.
fn current_window(core: &CoreState, session: SessionKey) -> (WindowKey, Size, Option<PaneKey>) {
    core.with_registry(|registry| {
        let session = registry
            .session(session)
            .expect("attached session is live");
        let current = session
            .current_key()
            .expect("attached session has a current window");
        let current = registry
            .winlink(current)
            .expect("current winlink is live");
        let key = current
            .window_key()
            .expect("linked window");
        let window = registry
            .window(key)
            .expect("linked window is live");
        (key, window.size(), window.active_key())
    })
}

impl ViewportInput {
    /// Computes the visible area and commits pan clamping before the client is borrowed again.
    fn window_view(&mut self, core: &CoreState, status_lines: u32) -> (bool, Rect) {
        let size = self.size;
        let (window_key, window_size, active_pane) = current_window(core, self.session);
        let rows = window_rows(size.height, status_lines);
        if size.width >= window_size.width && rows >= window_size.height {
            self.pan_window = None;
            let view = Rect {
                origin: Point::default(),
                size: window_size,
            };
            return (false, view);
        }
        let (width, height) = (size.width, rows);

        // Explicit pan takes precedence over following the active pane's cursor.
        if self.pan_window == Some(window_key) {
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

        let (mut x, mut y) = (0, 0);
        let cursor = core.with_registry(|registry| {
            let pane = registry
                .pane(active_pane.expect("window has an active pane"))
                .expect("active pane is live");
            let position = pane.position();
            pane.with_screen(|screen| {
                if screen
                    .mode()
                    .contains(ScreenMode::CURSOR)
                {
                    let cursor = screen.cursor();
                    Some(Point {
                        x: position.x as u32 + cursor.x,
                        y: position.y as u32 + cursor.y,
                    })
                } else {
                    None
                }
            })
        });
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
        self.pan_window = None;
        (
            true,
            Rect {
                origin: Point {
                    x,
                    y,
                },
                size: Size {
                    width,
                    height,
                },
            },
        )
    }
}

impl TtyViewport {
    /// Recomputes a client's viewport with no client borrow held across status or screen lookups.
    pub(crate) fn update_client(core: &CoreState, key: ClientKey) {
        let input = core.with_registry(|registry| {
            let client = registry.client(key)?;
            client
                .flags()
                .contains(ClientFlags::TERMINAL)
                .then(|| ViewportInput::from(client))
        });
        let Some(mut input) = input else { return };
        let lines = core
            .status_line()
            .line_size(key);
        let (bigger, area) = input.window_view(core, lines);
        let view = Self {
            area,
            window_bigger: bigger,
        };
        core.with_registry_mut(|registry| {
            if let Some(client) = registry.client_mut(key) {
                view.apply(client, input);
            }
        });
    }

    pub(crate) fn update_window(core: &CoreState, window: WindowKey) {
        let clients = core.with_registry(|registry| {
            registry
                .client_keys()
                .into_iter()
                .filter(|&key| {
                    registry
                        .client_current_window(key)
                        .is_some_and(|current| current.key() == Some(window))
                })
                .collect::<Vec<_>>()
        });
        for key in clients {
            Self::update_client(core, key);
        }
    }

    fn apply(self, client: &mut Client, input: ViewportInput) {
        client.set_pan_window_key(input.pan_window);
        client.set_pan(input.pan);
        let tty = client.tty_mut();
        tty.window_bigger = self.window_bigger;
        let view = self.area;
        let (_, old) = tty.window_view();
        if view == old {
            return;
        }
        let (old_origin, old_size) = (old.origin, old.size);
        let (origin, size) = (view.origin, view.size);
        crate::log_debug!(
            "tty_update_client_offset: {} offset has changed ({},{} {}x{} -> {},{} {}x{})",
            LogBytes(client.name()),
            old_origin.x,
            old_origin.y,
            old_size.width,
            old_size.height,
            origin.x,
            origin.y,
            size.width,
            size.height
        );
        let tty = client.tty_mut();
        tty.offset_x = origin.x;
        tty.offset_y = origin.y;
        tty.offset_width = size.width;
        tty.offset_height = size.height;
        client.request_redraw_of(
            crate::app::server_client::ClientFlags::REDRAW_WINDOW
                | crate::app::server_client::ClientFlags::REDRAW_STATUS,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod panning {
        use super::*;

        /// A current window larger than a terminal, with a registered active pane.
        fn current_window_fixture(core: &CoreState) -> (SessionKey, WindowKey) {
            use crate::config::options::{OPTIONS_TABLE, OptionScope};

            for definition in OPTIONS_TABLE {
                // Command defaults parse aliases and would re-enter the borrowed option store.
                if definition
                    .kind
                    .is_command()
                {
                    continue;
                }
                let store = if definition
                    .scope
                    .contains(OptionScope::SERVER)
                {
                    core.global_options()
                } else if definition
                    .scope
                    .contains(OptionScope::SESSION)
                {
                    core.global_session_options()
                } else {
                    core.global_window_options()
                };
                store
                    .borrow_mut()
                    .set_default(core, definition);
            }
            let session = crate::app::server_client::test_support::session(core, b"viewport");
            let window = core
                .windows()
                .create_window(100, 50, 0, 0);
            let link = core
                .sessions()
                .attach(session, window, 0)
                .unwrap();
            core.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(link));
            });
            let pane = core
                .panes()
                .add(window, None, 0, Default::default());
            core.with_registry_mut(|registry| {
                registry
                    .window_mut(window)
                    .unwrap()
                    .set_active(Some(pane));
            });
            (session, window)
        }

        /// Given an attached client panned past its window, when updated, then pan, view and redraw agree.
        #[test]
        fn client_update_commits_clamped_pan_and_requests_redraw() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let (session, window) = current_window_fixture(&core);
            let key = crate::app::server_client::test_support::register_test_client_with_flags_and_session(
                &core,
                b"viewport\xff",
                ClientFlags::TERMINAL | ClientFlags::READ_ONLY,
                Some(session),
            );
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(key)
                    .unwrap();
                client.set_pan_window_key(Some(window));
                client.set_pan(Point {
                    x: 90,
                    y: 45,
                });
                let tty = client.tty_mut();
                tty.width = 40;
                tty.height = 20;
            });

            // When
            TtyViewport::update_client(&core, key);

            // Then
            core.with_registry(|registry| {
                let client = registry
                    .client(key)
                    .unwrap();
                let expected = Rect {
                    origin: Point {
                        x: 60,
                        y: 30,
                    },
                    size: Size {
                        width: 40,
                        height: 20,
                    },
                };
                assert_eq!(client.pan(), expected.origin, "clamped pan was not committed");
                assert_eq!(client.pan_window_key(), Some(window), "pan ownership changed");
                assert_eq!(
                    client
                        .tty()
                        .window_view(),
                    (true, expected),
                    "cached viewport differs from pan"
                );
                assert!(
                    client
                        .flags()
                        .contains(
                            ClientFlags::READ_ONLY | ClientFlags::REDRAW_WINDOW | ClientFlags::REDRAW_STATUS
                        ),
                    "redraw lost existing client flags"
                );
            });
        }

        /// Given a mode cursor outside the terminal, when its mode is popped, then the view follows the base cursor.
        #[test]
        fn mode_cursor_steers_the_view() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let (session, window) = current_window_fixture(&core);
            let pane = core.with_registry(|registry| {
                let window = registry
                    .window(window)
                    .unwrap();
                window
                    .active_key()
                    .unwrap()
            });
            let mut screen = Screen::default();
            screen.init(&core, 100, 50, 0);
            screen.set_cursor(Point {
                x: 70,
                y: 40,
            });
            crate::mux::window::test_support::install_mode_screen(&core, pane, screen);
            let mut input = ViewportInput {
                session,
                size: Size {
                    width: 40,
                    height: 20,
                },
                pan_window: None,
                pan: Point::default(),
            };

            // When / Then
            let (bigger, area) = input.window_view(&core, 2);
            assert!(bigger, "mode cursor still belongs to an oversized window");
            assert_eq!(
                area.origin,
                Point {
                    x: 60,
                    y: 32
                },
                "mode cursor sets the viewport origin"
            );

            core.modes()
                .reset_pane(pane);
            let (bigger, area) = input.window_view(&core, 2);
            assert!(bigger, "popping a mode does not resize the window");
            assert_eq!(area.origin, Point::default(), "base cursor restores the viewport origin");
        }

        /// Given explicit pan beyond the current window, when updated, then status rows and window bounds clamp it.
        #[test]
        fn pan_is_clamped_after_reserving_status_rows() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let (session, window) = current_window_fixture(&core);
            let mut input = ViewportInput {
                session,
                size: Size {
                    width: 40,
                    height: 20,
                },
                pan_window: Some(window),
                pan: Point {
                    x: 90,
                    y: 45,
                },
            };

            // When
            let (bigger, area) = input.window_view(&core, 2);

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
            assert_eq!(input.pan, area.origin, "clamped pan was not committed");
            assert_eq!(input.pan_window, Some(window), "explicit pan was cleared");
        }

        /// Given a fitting window and retained pan, when updated, then the full window is visible and pan is cleared.
        #[test]
        fn fitting_window_clears_retained_pan() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let (session, window) = current_window_fixture(&core);
            let mut input = ViewportInput {
                session,
                size: Size {
                    width: 100,
                    height: 52,
                },
                pan_window: Some(window),
                pan: Point {
                    x: 9,
                    y: 8,
                },
            };

            // When
            let (bigger, area) = input.window_view(&core, 2);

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
            assert_eq!(input.pan_window, None, "fitting window kept pan ownership");
        }
    }

    mod snapshot {
        use super::*;

        /// Given a panned terminal, when its view is copied, then the origin, size and bigger flag stay together.
        #[test]
        fn view_copies_the_complete_cached_area() {
            // Given
            let mut tty = Tty::new();
            tty.window_bigger = true;
            tty.offset_x = 2;
            tty.offset_y = 3;
            tty.offset_width = 40;
            tty.offset_height = 12;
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
    fn status_lines_cannot_create_rows_beyond_terminal_height() {
        assert_eq!(window_rows(4, 5), 0);
        assert_eq!(window_rows(4, 4), 0);
        assert_eq!(window_rows(4, 2), 2);
    }
}
