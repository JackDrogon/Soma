//! Exclusive screen ownership at writer emission boundaries.
//!
//! The release set is closed over writer, tty_dispatch and flush: registry and option reads/writes;
//! deadline queries, arm/disarm; visible ranges and scrollbar checks/redraw; pane style expansion;
//! initialization/redraw callbacks and prepared TTY dispatch (including set_client); layout repair,
//! resize and border redraw; and synchronized-output stop. Capture screen facts before releasing.
//! A moved screen is absent from its pane between these boundaries. Drop must run outside a registry borrow.

use std::ops::{Deref, DerefMut};

use super::{CoreState, PaneKey, Screen};
use crate::mux::window::ModeState;

pub(crate) enum WriterScreen<'a> {
    Owned(&'a mut Screen),
    Moved {
        core: &'a CoreState,
        pane: PaneKey,
        screen: Option<Box<Screen>>,
    },
    Mode {
        owner: ModeState,
        screen: Option<Box<Screen>>,
    },
}

impl WriterScreen<'_> {
    /// Makes the current screen visible to reentrant readers without lending the writer to the callback.
    pub(super) fn released<R>(&mut self, run: impl FnOnce() -> R) -> R {
        self.restore();
        let result = run();
        if let Self::Moved {
            core,
            pane,
            screen,
        } = self
        {
            *screen = Some(core.with_registry_mut(|registry| {
                registry
                    .pane_mut(*pane)
                    .expect("writer pane is registered")
                    .take_base()
            }));
        } else if let Self::Mode {
            owner,
            screen,
        } = self
        {
            *screen = Some(owner.take_screen());
        }
        result
    }

    /// Return ownership exactly once, including when unwinding through an emission boundary.
    pub(super) fn restore(&mut self) {
        if let Self::Moved {
            core,
            pane,
            screen,
        } = self
            && let Some(screen) = screen.take()
        {
            core.with_registry_mut(|registry| {
                if let Some(pane) = registry.pane_mut(*pane) {
                    pane.restore_base(screen);
                }
            });
        } else if let Self::Mode {
            owner,
            screen,
        } = self
            && let Some(screen) = screen.take()
        {
            owner.restore_screen(screen);
        }
    }
}

impl<'a> From<&'a mut Screen> for WriterScreen<'a> {
    fn from(screen: &'a mut Screen) -> Self {
        Self::Owned(screen)
    }
}

impl Deref for WriterScreen<'_> {
    type Target = Screen;

    fn deref(&self) -> &Screen {
        match self {
            Self::Owned(screen) => screen,
            Self::Moved {
                screen,
                ..
            }
            | Self::Mode {
                screen,
                ..
            } => screen
                .as_deref()
                .expect("writer screen is released"),
        }
    }
}

impl DerefMut for WriterScreen<'_> {
    fn deref_mut(&mut self) -> &mut Screen {
        match self {
            Self::Owned(screen) => screen,
            Self::Moved {
                screen,
                ..
            }
            | Self::Mode {
                screen,
                ..
            } => screen
                .as_deref_mut()
                .expect("writer screen is released"),
        }
    }
}

impl Drop for WriterScreen<'_> {
    fn drop(&mut self) {
        self.restore();
    }
}

#[cfg(test)]
mod tests {
    use crate::geometry::Point;
    use crate::terminal::screen_write::ScreenWriter;

    mod visible {
        use super::*;
        use crate::mux::window::test_support::install_mode_screen;
        use crate::terminal::input::test_support::PaneFixture;
        use crate::terminal::screen::{CursorStyle, Screen};
        use std::panic::{AssertUnwindSafe, catch_unwind};

        /// Given stacked modes, when the visible writer releases and finishes, then only the top screen changes.
        #[test]
        fn restores_the_top_mode_without_writing_the_base() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            for style in [CursorStyle::Underline, CursorStyle::Bar] {
                let mut screen = Screen::default();
                screen.init(core, 20, 5, 0);
                screen.set_cursor_style(style);
                install_mode_screen(core, pane, screen);
            }

            // When
            let mut writer = ScreenWriter::start_visible(core, pane);
            writer.cursor_move(Some(7), Some(2), false);
            assert!(
                catch_unwind(AssertUnwindSafe(|| core.with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .with_screen(Screen::cursor);
                })))
                .is_err(),
                "visible screen remained readable outside released"
            );
            writer.released(|| {
                core.with_registry(|registry| {
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    pane.with_screen(|screen| {
                        assert_eq!(screen.cursor_style(), CursorStyle::Bar);
                        assert_eq!(
                            screen.cursor(),
                            Point {
                                x: 7,
                                y: 2
                            }
                        );
                    });
                    assert_eq!(
                        pane.base()
                            .cursor(),
                        Point::default(),
                        "base screen was written"
                    );
                });
            });
            writer.finish();
            drop(writer);

            // Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                assert_eq!(
                    pane.with_screen(Screen::cursor),
                    Point {
                        x: 7,
                        y: 2
                    }
                );
                assert_eq!(
                    pane.base()
                        .cursor(),
                    Point::default()
                );
            });
        }

        /// Given a visible mode writer, when a released callback unwinds, then Drop leaves its screen restored.
        #[test]
        fn released_unwind_restores_the_mode_screen() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            let mut screen = Screen::default();
            screen.init(core, 20, 5, 0);
            install_mode_screen(core, pane, screen);

            // When
            let result = catch_unwind(AssertUnwindSafe(|| {
                let mut writer = ScreenWriter::start_visible(core, pane);
                writer.cursor_move(Some(3), Some(1), false);
                writer.released(|| panic!("emission failed"));
            }));

            // Then
            assert!(result.is_err());
            core.with_registry(|registry| {
                assert_eq!(
                    registry
                        .pane(pane)
                        .unwrap()
                        .with_screen(Screen::cursor),
                    Point {
                        x: 3,
                        y: 1
                    }
                );
            });
        }
    }

    mod moved {
        use super::*;
        use crate::terminal::input::test_support::PaneFixture;
        use std::panic::{AssertUnwindSafe, catch_unwind};

        /// Given a moved writer, when a reader reenters, then only released exposes the current screen.
        #[test]
        fn readers_see_the_screen_only_inside_released() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let pane = fixture.pane();
            let mut writer = ScreenWriter::start_moved(core, pane);
            assert!(
                catch_unwind(AssertUnwindSafe(|| core.with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .base();
                })))
                .is_err(),
                "pane retained its writer's screen"
            );

            // When
            writer.put_char(&crate::terminal::grid::GRID_DEFAULT_CELL, b'A');
            writer.cursor_move(Some(3), Some(1), false);
            writer.released(|| {
                core.with_registry(|registry| {
                    let screen = registry
                        .pane(pane)
                        .unwrap()
                        .base();
                    assert_eq!(
                        screen.cursor(),
                        Point {
                            x: 3,
                            y: 1
                        },
                        "release hid the current cursor"
                    );
                })
            });
            writer.finish();

            // Then
            core.with_registry(|registry| {
                let screen = registry
                    .pane(pane)
                    .unwrap()
                    .base();
                assert_eq!(
                    screen.cursor(),
                    Point {
                        x: 3,
                        y: 1
                    },
                    "finish did not return the screen"
                );
            });
            assert!(
                fixture
                    .tty_bytes(0)
                    .contains(&b'A'),
                "moved writer did not emit its cell"
            );
        }

        /// Given a dead pane with a cursor format, when retained on exit, then expansion sees the exit-message row.
        #[test]
        fn remain_on_exit_expands_the_cursor_after_scrolling() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let pane = fixture.pane();
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane)
                    .unwrap();
                pane.record_exit_status(7 << 8);
                pane.options_mut()
                    .set_number(b"remain-on-exit", 1);
                pane.options_mut()
                    .set_string(b"remain-on-exit-format", b"cursor=#{cursor_x},#{cursor_y}", false);
            });

            // When
            crate::app::server_actions::ServerActions::new(core).destroy_pane_after_close(pane, false);

            // Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                let screen = pane.base();
                let grid = screen.grid();
                let message: Vec<_> = (0..10)
                    .map(|x| {
                        grid.view_cell(x, 4)
                            .character
                            .first_byte()
                    })
                    .collect();
                assert_eq!(message, b"cursor=0,4", "exit format did not see the writer's cursor");
                assert!(
                    !screen
                        .mode()
                        .contains(crate::terminal::screen::ScreenMode::CURSOR),
                    "dead pane kept its cursor"
                );
            });
        }

        /// Given a moved writer, when state is retained or the writer is dropped, then the screen returns intact.
        #[test]
        fn state_handoff_and_drop_restore_the_screen() {
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            let mut writer = ScreenWriter::start_moved(core, pane);
            writer
                .screen_mut()
                .set_cursor_x(2);
            let _state = writer.into_state();
            core.with_registry(|registry| {
                assert_eq!(
                    registry
                        .pane(pane)
                        .unwrap()
                        .base()
                        .cursor_x(),
                    2
                )
            });
            let mut writer = ScreenWriter::start_moved(core, pane);
            writer
                .screen_mut()
                .set_cursor_x(4);
            drop(writer);
            core.with_registry(|registry| {
                assert_eq!(
                    registry
                        .pane(pane)
                        .unwrap()
                        .base()
                        .cursor_x(),
                    4
                )
            });
        }

        /// Given an emission callback that panics, when its writer unwinds, then the pane still owns its screen.
        #[test]
        fn unwinding_a_released_callback_keeps_the_screen_in_the_pane() {
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            assert!(
                catch_unwind(AssertUnwindSafe(|| {
                    let mut writer = ScreenWriter::start_moved(core, pane);
                    writer
                        .screen_mut()
                        .set_cursor_x(3);
                    writer.released(|| panic!("emission failed"));
                }))
                .is_err()
            );
            core.with_registry(|registry| {
                assert_eq!(
                    registry
                        .pane(pane)
                        .unwrap()
                        .base()
                        .cursor_x(),
                    3
                )
            });
        }
    }
}
