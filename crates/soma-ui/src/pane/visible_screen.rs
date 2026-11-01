use soma_emulator::pane_screen_store::PaneScreenStore;
use soma_emulator::pane_screens::PaneScreens;
use soma_emulator::screen::screen::Screen;
use soma_emulator::screen_write::writer_screen::WriterScreen;
use soma_kernel::model_key::PaneKey;
use soma_mux::mux_state::MuxState;

use super::pane_ui::PaneUi;
use crate::pane_ui_state::PaneUiState;

/// Live visible-screen inputs; copying references neither borrows stores nor retains screen owners.
#[derive(Clone, Copy)]
pub struct VisibleScreens<'a> {
    mux: &'a MuxState,
    uis: &'a PaneUiState,
    screens: &'a PaneScreenStore,
}

/// Selects the live initialized mode without copying its owner or evaluating a leased base slot.
pub fn with_pane_screen<R>(
    ui: Option<&PaneUi>,
    screens: Option<&PaneScreens>,
    read: impl FnOnce(&Screen) -> R,
) -> R {
    match ui.and_then(PaneUi::visible_mode) {
        Some(mode) => mode.with_screen(read),
        None => match screens {
            Some(screens) => read(screens.base()),
            None => read(&Screen::default()),
        },
    }
}

impl<'a> VisibleScreens<'a> {
    /// Assembles visible-screen inputs without borrowing models or screen storage.
    pub fn new(mux: &'a MuxState, uis: &'a PaneUiState, screens: &'a PaneScreenStore) -> Self {
        Self {
            mux,
            uis,
            screens,
        }
    }

    /// Readers must not re-enter models, modes, formatting or I/O while the screen is borrowed.
    pub(crate) fn visit(self, pane: PaneKey, read: &mut dyn FnMut(&Screen)) {
        self.mux
            .assert_registry_unborrowed();
        self.screens
            .assert_unborrowed();
        let registry = self
            .mux
            .registry()
            .borrow();
        let screens = self
            .screens
            .borrow();
        if registry
            .pane(pane)
            .is_some()
        {
            self.uis
                .assert_unborrowed();
            let uis = self
                .uis
                .records()
                .borrow();
            with_pane_screen(uis.get(pane), screens.get(pane), read);
        }
    }

    /// Runs at most once while storage is borrowed; a missing pane returns `None`.
    pub fn read<R>(self, pane: PaneKey, read: impl FnOnce(&Screen) -> R) -> Option<R> {
        let mut read = Some(read);
        let mut result = None;
        self.visit(pane, &mut |screen| {
            result = Some(read
                .take()
                .expect("screen reader runs once")(screen));
        });
        result
    }

    /// Runs at most one write on the visible screen, returning `None` when the pane is gone.
    /// The closure must not re-enter models, modes, formatting or I/O while holding the screen borrow.
    pub fn write<R>(self, pane: PaneKey, write: impl FnOnce(&mut Screen) -> R) -> Option<R> {
        let mut write = Some(write);
        let mode_result = {
            self.uis
                .assert_unborrowed();
            let uis = self
                .uis
                .records()
                .borrow();
            uis.get(pane)
                .and_then(PaneUi::visible_mode)
                .map(|mode| {
                    mode.with_screen_mut(
                        write
                            .take()
                            .expect("screen writer runs once"),
                    )
                })
        };
        if mode_result.is_some() {
            return mode_result;
        }
        self.screens
            .with_pane_mut(pane, |screens| write.expect("base writer is uncalled")(screens.base_mut()))
    }

    /// Retains the selected owner, not the current top, across release callbacks and unwind.
    /// Panics if the selected screen is absent or already leased by another writer.
    pub fn take(self, pane: PaneKey) -> WriterScreen<'a> {
        let mode = {
            self.uis
                .assert_unborrowed();
            let uis = self
                .uis
                .records()
                .borrow();
            uis.get(pane)
                .and_then(PaneUi::visible_mode)
                .map(|mode| {
                    let owner = mode.screen_owner();
                    (owner.take_screen(), owner.clone())
                })
        };
        if let Some((screen, owner)) = mode {
            return WriterScreen::Mode {
                owner,
                screen: Some(screen),
            };
        }
        let screen = self
            .screens
            .take_base(pane);
        WriterScreen::Moved {
            store: self.screens,
            pane,
            screen: Some(screen),
        }
    }
}

#[cfg(test)]
mod tests {
    use soma_emulator::screen_write::screen_writer::ScreenWriter;
    use soma_kernel::geometry::Point;

    mod exact_owner {
        use std::cell::RefCell;
        use std::panic::{AssertUnwindSafe, catch_unwind};
        use std::rc::Rc;

        use soma_emulator::screen::default_cursor::CursorStyle;
        use soma_emulator::screen::screen::Screen;
        use soma_emulator::screen_write::screen_writer::ScreenWriter;

        use crate::mode::test_fixtures::install_mode_screen;
        use crate::test_fixtures::{PaneFixture, set_cursor_style};

        /// Given a mode writer, when released pushes another top mode, then reacquire and Drop use the original owner.
        #[test]
        fn released_top_change_and_drop_return_the_screen_to_the_original_mode() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let ui = fixture
                .ui()
                .borrow();
            let mux = ui.mux();
            let pane = fixture.pane();
            let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
            let mut screen = Screen::default();
            screen.init(ui.screen_resources(), 20, 5, 0);
            set_cursor_style(&mut screen, CursorStyle::Underline);
            let original_id = install_mode_screen(ui, pane, screen);
            let original = ui
                .with_pane_ui(pane, |ui| {
                    ui.mode_entry(original_id)
                        .visible_state()
                        .unwrap()
                        .clone()
                })
                .unwrap();
            let new_id = ui.with_pane_writer(pane, |borrow| {
                let screen = fixture
                    .ui()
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
                    set_cursor_style(&mut screen, CursorStyle::Bar);
                    screen.set_cursor_x(9);
                    let new_id = install_mode_screen(ui, pane, screen);
                    ui.with_pane_ui(pane, |ui| {
                        assert_eq!(ui.current_mode_id(), Some(new_id));
                        assert_eq!(
                            ui.visible_mode()
                                .unwrap()
                                .with_screen(Screen::cursor_x),
                            9
                        );
                        assert_eq!(
                            mux.with_registry_and_screens(|_, screens| screens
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
                    mux.with_registry_and_screens(|_, screens| screens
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

        /// Given a moved base screen, when released permits registry reentry, then reacquire and Drop preserve that base.
        #[test]
        fn base_released_ends_registry_borrows_before_effect_and_returns_the_same_screen() {
            use std::ptr;

            use soma_emulator::screen_write::writer_screen::WriterScreen;

            // Given
            let fixture = PaneFixture::new(0);
            let mux = fixture
                .ui()
                .borrow()
                .mux();
            let pane = fixture.pane();
            let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
            let screen = mux
                .screens()
                .take_base(pane);
            let address = ptr::from_ref(screen.as_ref());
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
                    assert_eq!(ptr::from_ref(base), address);
                    assert_eq!(base.cursor_x(), 2);
                    base.set_cursor_x(6);
                });
                log.borrow_mut()
                    .push("effect(base restored, registry reborrowed)");
            });
            assert_eq!(ptr::from_ref(&*writer), address);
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
                assert_eq!(ptr::from_ref(base), address);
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
        use std::panic::{AssertUnwindSafe, catch_unwind};

        use soma_emulator::screen::default_cursor::CursorStyle;
        use soma_emulator::screen::screen::Screen;

        use super::*;
        use crate::mode::test_fixtures::install_mode_screen;
        use crate::test_fixtures::{PaneFixture, set_cursor_style};

        /// Given stacked modes, when the visible writer releases and finishes, then only the top screen changes.
        #[test]
        fn restores_the_top_mode_without_writing_the_base() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let ui = fixture
                .ui()
                .borrow();
            let mux = ui.mux();
            let pane = fixture.pane();
            for style in [CursorStyle::Underline, CursorStyle::Bar] {
                let mut screen = Screen::default();
                screen.init(ui.screen_resources(), 20, 5, 0);
                set_cursor_style(&mut screen, style);
                install_mode_screen(ui, pane, screen);
            }

            // When
            ui.with_pane_writer(pane, |borrow| {
                let screen = fixture
                    .ui()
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
                            mux.with_registry_and_screens(|_, screens| screens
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
                    mux.with_registry_and_screens(|_, screens| screens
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
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let ui = fixture
                .ui()
                .borrow();
            let pane = fixture.pane();
            let mut screen = Screen::default();
            screen.init(ui.screen_resources(), 20, 5, 0);
            install_mode_screen(ui, pane, screen);

            // When
            let result = catch_unwind(AssertUnwindSafe(|| {
                ui.with_pane_writer(pane, |borrow| {
                    let screen = fixture
                        .ui()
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
        use std::panic::{AssertUnwindSafe, catch_unwind};

        use soma_kernel::cell::GRID_DEFAULT_CELL;

        use super::*;
        use crate::test_fixtures::PaneFixture;

        /// Given a moved writer, when a reader reenters, then only released exposes the current screen.
        #[test]
        fn readers_see_the_screen_only_inside_released() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let ui = fixture
                .ui()
                .borrow();
            let mux = ui.mux();
            let pane = fixture.pane();
            ui.with_pane_writer(pane, |borrow| {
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

        /// Given a moved writer, when state is retained or the writer is dropped, then the screen returns intact.
        #[test]
        fn state_handoff_and_drop_restore_the_screen() {
            let fixture = PaneFixture::new(0);
            let ui = fixture
                .ui()
                .borrow();
            let pane = fixture.pane();
            let _state = ui.with_pane_writer(pane, |borrow| {
                let mut writer = ScreenWriter::start_moved(borrow, pane);
                writer
                    .screen_mut()
                    .set_cursor_x(2);
                writer.into_state()
            });
            ui.mux()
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
            ui.with_pane_writer(pane, |borrow| {
                let mut writer = ScreenWriter::start_moved(borrow, pane);
                writer
                    .screen_mut()
                    .set_cursor_x(4);
                drop(writer);
            });
            ui.mux()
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
            let ui = fixture
                .ui()
                .borrow();
            let pane = fixture.pane();
            assert!(
                catch_unwind(AssertUnwindSafe(|| {
                    ui.with_pane_writer(pane, |borrow| {
                        let mut writer = ScreenWriter::start_moved(borrow, pane);
                        writer
                            .screen_mut()
                            .set_cursor_x(3);
                        writer.released(|| panic!("emission failed"));
                    });
                }))
                .is_err()
            );
            ui.mux()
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
