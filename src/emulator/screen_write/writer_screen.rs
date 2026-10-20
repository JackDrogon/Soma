//! Exclusive screen ownership at writer emission boundaries.
//!
//! The release set is closed over writer, TTY dispatch and flush: registry and option reads/writes;
//! deadline queries, arm/disarm; visible ranges and scrollbar checks/redraw; pane style expansion;
//! initialization/redraw callbacks and prepared TTY dispatch (including set_client); layout repair,
//! resize and border redraw; and synchronized-output stop. Capture screen facts before releasing.
//! A moved screen is absent from its pane between these boundaries. Drop must run outside a registry borrow.

use std::ops::{Deref, DerefMut};

use crate::emulator::PaneScreenStore;
use crate::emulator::screen::Screen;
use crate::emulator::screen_owner::ScreenOwner;
use crate::kernel::model_key::PaneKey;

/// Exclusive screen access borrowed from a caller or temporarily moved from a pane/mode owner.
/// A moved screen is present only outside release callbacks; restoration and drop return it once.
pub enum WriterScreen<'a> {
    Owned(&'a mut Screen),
    Moved {
        store: &'a PaneScreenStore,
        pane: PaneKey,
        screen: Option<Box<Screen>>,
    },
    Mode {
        owner: ScreenOwner,
        screen: Option<Box<Screen>>,
    },
}

impl WriterScreen<'_> {
    /// Makes the current screen visible to reentrant readers without lending the writer to the callback.
    pub fn released<R>(&mut self, run: impl FnOnce() -> R) -> R {
        self.restore();
        let result = run();
        if let Self::Moved {
            store,
            pane,
            screen,
        } = self
        {
            *screen = Some(store.take_base(*pane));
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
            store,
            pane,
            screen,
        } = self
            && let Some(screen) = screen.take()
        {
            store.restore_base(*pane, screen);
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

    /// Borrows the screen while the writer holds it; access during a release callback is invalid.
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
    /// Mutably borrows the held screen, never a screen temporarily restored for a release callback.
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
    use crate::emulator::screen_write::ScreenWriter;
    use crate::kernel::geometry::Point;

    mod exact_owner {
        use crate::emulator::screen::{CursorStyle, Screen};
        use crate::emulator::screen_write::ScreenWriter;
        use crate::emulator::test_support::input::PaneFixture;
        use crate::mux::window::test_support::install_mode_screen;
        use std::cell::RefCell;
        use std::panic::{AssertUnwindSafe, catch_unwind};
        use std::rc::Rc;

        /// Given a mode writer, when released pushes another top mode, then reacquire and Drop use the original owner.
        #[test]
        fn released_top_change_and_drop_return_the_screen_to_the_original_mode() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let ui = core.ui_borrow();
            let pane = fixture.pane();
            let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
            let mut screen = Screen::default();
            screen.init(ui.screen_resources(), 20, 5, 0);
            screen.set_cursor_style(CursorStyle::Underline);
            let original_id = install_mode_screen(core, pane, screen);
            let original = ui
                .with_pane_ui(pane, |ui| {
                    ui.mode_entry(original_id)
                        .visible_state()
                        .unwrap()
                        .clone()
                })
                .unwrap();
            let new_id = ui.with_pane_writer(pane, |borrow| {
                let screen = core
                    .server_borrow()
                    .visible_screens()
                    .take(pane);
                let mut writer = ScreenWriter::start_pane(borrow, pane, screen);
                writer
                    .screen_mut()
                    .set_cursor_x(3);

                // When
                let new_id = writer.released(|| {
                    assert_eq!(original.with_screen(Screen::cursor_x), 3);
                    log.borrow_mut()
                        .push("released(original restored)");
                    let mut screen = Screen::default();
                    screen.init(ui.screen_resources(), 20, 5, 0);
                    screen.set_cursor_style(CursorStyle::Bar);
                    screen.set_cursor_x(9);
                    let new_id = install_mode_screen(core, pane, screen);
                    ui.with_pane_ui(pane, |ui| {
                        assert_eq!(ui.current_mode_id(), Some(new_id));
                        assert_eq!(
                            ui.visible_mode()
                                .unwrap()
                                .with_screen(Screen::cursor_x),
                            9
                        );
                        assert_eq!(
                            core.mux_borrow()
                                .with_registry_and_screens(|_, screens| screens
                                    .get(pane)
                                    .unwrap()
                                    .base()
                                    .cursor_x()),
                            0
                        );
                    });
                    assert_eq!(original.with_screen(Screen::cursor_x), 3);
                    log.borrow_mut()
                        .push("effect(new top, original still restored)");
                    new_id
                });
                assert_eq!(
                    writer
                        .screen_mut()
                        .cursor_style(),
                    CursorStyle::Underline
                );
                assert_eq!(
                    writer
                        .screen_mut()
                        .cursor_x(),
                    3
                );
                assert!(catch_unwind(AssertUnwindSafe(|| original.with_screen(Screen::cursor_x))).is_err());
                writer
                    .screen_mut()
                    .set_cursor_x(5);
                log.borrow_mut()
                    .push("reacquired(original only)");
                drop(writer);
                new_id
            });

            // Then
            assert_eq!(original.with_screen(Screen::cursor_x), 5);
            ui.with_pane_ui(pane, |ui| {
                assert_eq!(ui.current_mode_id(), Some(new_id));
                assert_eq!(
                    ui.visible_mode()
                        .unwrap()
                        .with_screen(Screen::cursor_x),
                    9
                );
                assert_eq!(
                    ui.visible_mode()
                        .unwrap()
                        .with_screen(Screen::cursor_style),
                    CursorStyle::Bar
                );
                assert_eq!(
                    core.mux_borrow()
                        .with_registry_and_screens(|_, screens| screens
                            .get(pane)
                            .unwrap()
                            .base()
                            .cursor_x()),
                    0
                );
            });
            log.borrow_mut()
                .push("Drop(original returned, new top untouched)");
            assert_eq!(
                *log.borrow(),
                [
                    "released(original restored)",
                    "effect(new top, original still restored)",
                    "reacquired(original only)",
                    "Drop(original returned, new top untouched)",
                ]
            );
        }

        /// Given a mode writer, when released replaces its mode and panics, then unwind preserves the original owner.
        #[test]
        fn released_replacement_unwind_returns_to_the_removed_original_mode() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let ui = core.ui_borrow();
            let pane = fixture.pane();
            let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
            let mut screen = Screen::default();
            screen.init(ui.screen_resources(), 20, 5, 0);
            screen.set_cursor_style(CursorStyle::Underline);
            let original_id = install_mode_screen(core, pane, screen);
            let original = ui
                .with_pane_ui(pane, |ui| {
                    ui.mode_entry(original_id)
                        .visible_state()
                        .unwrap()
                        .clone()
                })
                .unwrap();

            // When
            let result = catch_unwind(AssertUnwindSafe(|| {
                ui.with_pane_writer(pane, |borrow| {
                    let screen = core
                        .server_borrow()
                        .visible_screens()
                        .take(pane);
                    let mut writer = ScreenWriter::start_pane(borrow, pane, screen);
                    writer
                        .screen_mut()
                        .set_cursor_x(4);
                    writer.released(|| {
                        assert_eq!(original.with_screen(Screen::cursor_x), 4);
                        log.borrow_mut()
                            .push("released(original restored)");
                        crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
                        let mut screen = Screen::default();
                        screen.init(ui.screen_resources(), 20, 5, 0);
                        screen.set_cursor_style(CursorStyle::Bar);
                        screen.set_cursor_x(8);
                        let replacement = install_mode_screen(core, pane, screen);
                        ui.with_pane_ui(pane, |ui| {
                            assert!(
                                ui.find_mode_entry(original_id)
                                    .is_none()
                            );
                            assert_eq!(ui.current_mode_id(), Some(replacement));
                            assert_eq!(
                                ui.visible_mode()
                                    .unwrap()
                                    .with_screen(Screen::cursor_x),
                                8
                            );
                        });
                        assert_eq!(original.with_screen(Screen::cursor_x), 4);
                        log.borrow_mut()
                            .push("effect(original removed, replacement installed)");
                        panic!("emission failed after replacement");
                    });
                });
            }));

            // Then
            assert!(result.is_err());
            assert_eq!(original.with_screen(Screen::cursor_x), 4);
            assert_eq!(original.with_screen(Screen::cursor_style), CursorStyle::Underline);
            ui.with_pane_ui(pane, |ui| {
                assert_eq!(
                    ui.visible_mode()
                        .unwrap()
                        .with_screen(Screen::cursor_x),
                    8
                );
                assert_eq!(
                    ui.visible_mode()
                        .unwrap()
                        .with_screen(Screen::cursor_style),
                    CursorStyle::Bar
                );
                assert_eq!(
                    core.mux_borrow()
                        .with_registry_and_screens(|_, screens| screens
                            .get(pane)
                            .unwrap()
                            .base()
                            .cursor_x()),
                    0
                );
            });
            log.borrow_mut()
                .push("unwind(original returned, replacement untouched)");
            assert_eq!(
                *log.borrow(),
                [
                    "released(original restored)",
                    "effect(original removed, replacement installed)",
                    "unwind(original returned, replacement untouched)",
                ]
            );
        }

        /// Given a moved base screen, when released permits registry reentry, then reacquire and Drop preserve that base.
        #[test]
        fn base_released_ends_registry_borrows_before_effect_and_returns_the_same_screen() {
            use super::super::WriterScreen;

            // Given
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let pane = fixture.pane();
            let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
            let screen = mux
                .screens()
                .take_base(pane);
            let address = std::ptr::from_ref(screen.as_ref());
            let mut writer = WriterScreen::Moved {
                store: mux.screens(),
                pane,
                screen: Some(screen),
            };
            writer.set_cursor_x(2);

            // When
            writer.released(|| {
                mux.with_registry_and_screens_mut(|_, screens| {
                    let base = screens
                        .get_mut(pane)
                        .unwrap()
                        .base_mut();
                    assert_eq!(std::ptr::from_ref(base), address);
                    assert_eq!(base.cursor_x(), 2);
                    base.set_cursor_x(6);
                });
                log.borrow_mut()
                    .push("effect(base restored, registry reborrowed)");
            });
            assert_eq!(std::ptr::from_ref(&*writer), address);
            assert_eq!(writer.cursor_x(), 6);
            log.borrow_mut()
                .push("reacquired(same base)");
            drop(writer);

            // Then
            mux.with_registry_and_screens(|_, screens| {
                let base = screens
                    .get(pane)
                    .unwrap()
                    .base();
                assert_eq!(std::ptr::from_ref(base), address);
                assert_eq!(base.cursor_x(), 6);
            });
            log.borrow_mut()
                .push("Drop(base returned)");
            assert_eq!(
                *log.borrow(),
                ["effect(base restored, registry reborrowed)", "reacquired(same base)", "Drop(base returned)",]
            );
        }
    }

    mod visible {
        use super::*;
        use crate::emulator::screen::{CursorStyle, Screen};
        use crate::emulator::test_support::input::PaneFixture;
        use crate::mux::window::test_support::install_mode_screen;
        use std::panic::{AssertUnwindSafe, catch_unwind};

        /// Given stacked modes, when the visible writer releases and finishes, then only the top screen changes.
        #[test]
        fn restores_the_top_mode_without_writing_the_base() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let ui = core.ui_borrow();
            let pane = fixture.pane();
            for style in [CursorStyle::Underline, CursorStyle::Bar] {
                let mut screen = Screen::default();
                screen.init(ui.screen_resources(), 20, 5, 0);
                screen.set_cursor_style(style);
                install_mode_screen(core, pane, screen);
            }

            // When
            ui.with_pane_writer(pane, |borrow| {
                let screen = core
                    .server_borrow()
                    .visible_screens()
                    .take(pane);
                let mut writer = ScreenWriter::start_pane(borrow, pane, screen);
                writer.cursor_move(Some(7), Some(2), false);
                assert!(
                    catch_unwind(AssertUnwindSafe(|| ui.with_pane_ui(pane, |ui| {
                        ui.visible_mode()
                            .unwrap()
                            .with_screen(Screen::cursor);
                    })))
                    .is_err(),
                    "visible screen remained readable outside released"
                );
                writer.released(|| {
                    ui.with_pane_ui(pane, |ui| {
                        ui.visible_mode()
                            .unwrap()
                            .with_screen(|screen| {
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
                            core.mux_borrow()
                                .with_registry_and_screens(|_, screens| screens
                                    .get(pane)
                                    .unwrap()
                                    .base()
                                    .cursor()),
                            Point::default(),
                            "base screen was written"
                        );
                    });
                });
                writer.finish();
            });

            // Then
            ui.with_pane_ui(pane, |ui| {
                assert_eq!(
                    ui.visible_mode()
                        .unwrap()
                        .with_screen(Screen::cursor),
                    Point {
                        x: 7,
                        y: 2
                    }
                );
                assert_eq!(
                    core.mux_borrow()
                        .with_registry_and_screens(|_, screens| screens
                            .get(pane)
                            .unwrap()
                            .base()
                            .cursor()),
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
            let ui = core.ui_borrow();
            let pane = fixture.pane();
            let mut screen = Screen::default();
            screen.init(ui.screen_resources(), 20, 5, 0);
            install_mode_screen(core, pane, screen);

            // When
            let result = catch_unwind(AssertUnwindSafe(|| {
                ui.with_pane_writer(pane, |borrow| {
                    let screen = core
                        .server_borrow()
                        .visible_screens()
                        .take(pane);
                    let mut writer = ScreenWriter::start_pane(borrow, pane, screen);
                    writer.cursor_move(Some(3), Some(1), false);
                    writer.released(|| panic!("emission failed"));
                });
            }));

            // Then
            assert!(result.is_err());
            ui.with_pane_ui(pane, |ui| {
                assert_eq!(
                    ui.visible_mode()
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
        use crate::emulator::screen::ScreenMode;
        use crate::emulator::test_support::input::PaneFixture;
        use crate::kernel::cell::GRID_DEFAULT_CELL;
        use crate::server::ServerActions;
        use std::panic::{AssertUnwindSafe, catch_unwind};

        /// Given a moved writer, when a reader reenters, then only released exposes the current screen.
        #[test]
        fn readers_see_the_screen_only_inside_released() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let pane = fixture.pane();
            core.ui_borrow()
                .with_pane_writer(pane, |borrow| {
                    let mut writer = ScreenWriter::start_moved(borrow, pane);
                    assert!(
                        catch_unwind(AssertUnwindSafe(|| mux.with_registry_and_screens(|_, screens| {
                            screens
                                .get(pane)
                                .unwrap()
                                .base();
                        })))
                        .is_err(),
                        "pane retained its writer's screen"
                    );

                    // When
                    writer.put_char(&GRID_DEFAULT_CELL, b'A');
                    writer.cursor_move(Some(3), Some(1), false);
                    writer.released(|| {
                        mux.with_registry_and_screens(|_, screens| {
                            let screen = screens
                                .get(pane)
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
                });

            // Then
            mux.with_registry_and_screens(|_, screens| {
                let screen = screens
                    .get(pane)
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
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let process = processes
                        .get_mut(pane)
                        .unwrap()
                        .process_mut();
                    let pane = registry
                        .pane_mut(pane)
                        .unwrap();
                    pane.record_exit_status(process, 7 << 8);
                    pane.options_mut()
                        .set_number(b"remain-on-exit", 1);
                    pane.options_mut()
                        .set_string(b"remain-on-exit-format", b"cursor=#{cursor_x},#{cursor_y}", false);
                });

            // When
            ServerActions::new(core.server_borrow()).destroy_pane_after_close(pane, false);

            // Then
            core.mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    let pane = screens
                        .get(pane)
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
                            .contains(ScreenMode::CURSOR),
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
            let _state = core
                .ui_borrow()
                .with_pane_writer(pane, |borrow| {
                    let mut writer = ScreenWriter::start_moved(borrow, pane);
                    writer
                        .screen_mut()
                        .set_cursor_x(2);
                    writer.into_state()
                });
            core.mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    assert_eq!(
                        screens
                            .get(pane)
                            .unwrap()
                            .base()
                            .cursor_x(),
                        2
                    )
                });
            core.ui_borrow()
                .with_pane_writer(pane, |borrow| {
                    let mut writer = ScreenWriter::start_moved(borrow, pane);
                    writer
                        .screen_mut()
                        .set_cursor_x(4);
                    drop(writer);
                });
            core.mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    assert_eq!(
                        screens
                            .get(pane)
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
                    core.ui_borrow()
                        .with_pane_writer(pane, |borrow| {
                            let mut writer = ScreenWriter::start_moved(borrow, pane);
                            writer
                                .screen_mut()
                                .set_cursor_x(3);
                            writer.released(|| panic!("emission failed"));
                        });
                }))
                .is_err()
            );
            core.mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    assert_eq!(
                        screens
                            .get(pane)
                            .unwrap()
                            .base()
                            .cursor_x(),
                        3
                    )
                });
        }
    }
}
