use super::ScreenWriter;
use crate::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use crate::emulator::screen::ScreenMode;
use crate::emulator::writer_borrow::WriterBorrow;
use crate::kernel::model_key::PaneKey;
use crate::kernel::pane_id::PaneId;

/// Ends synchronized output on a pane and draws the lines it held back.
pub fn screen_write_stop_sync(borrow: WriterBorrow<'_>, key: PaneKey) {
    let syncing = borrow
        .screens()
        .with_pane(key, |screens| {
            screens
                .base()
                .mode()
                .contains(ScreenMode::SYNC)
        })
        .unwrap_or(false);
    if !syncing {
        return;
    }
    let deadlines = borrow.deadlines();
    deadlines
        .records()
        .borrow_mut()
        .cancel(DeadlineOwner::Pane(key), DeadlineKind::PaneSynchronizedOutput);
    let id = flush_dirty(borrow, key);
    crate::log_debug!("screen_write_stop_sync: %{} stopped sync mode", id.get());
}

/// Commits the shared sync-end phase before any redraw can re-enter the pane.
fn flush_dirty(borrow: WriterBorrow<'_>, key: PaneKey) -> PaneId {
    let id = borrow
        .pane()
        .expect("pane facts were supplied")
        .id;
    let has_dirty = borrow
        .screens()
        .with_pane_mut(key, |screens| {
            screens
                .base_mut()
                .remove_mode(ScreenMode::SYNC);
            !screens
                .sync_dirty_rows_mut()
                .is_empty()
        })
        .expect("synchronized pane screens are registered");

    if has_dirty {
        let mut writer = ScreenWriter::start_moved(borrow, key);
        let lines = writer.flush_sync_dirty();
        crate::log_debug!("screen_write_flush_dirty: %{} had {} dirty lines", id.get(), lines);
        writer.finish();
        borrow
            .screens()
            .with_pane_mut(key, |screens| {
                screens
                    .sync_output_mut()
                    .clear()
            })
            .expect("synchronized pane screens are registered");
    }
    id
}

/// Redraws held rows for an expired pane sync deadline, preserving the timer-specific log.
pub fn screen_write_handle_synchronized_output_due(borrow: WriterBorrow<'_>, key: PaneKey, due: DueDeadline) {
    if due.owner != DeadlineOwner::Pane(key) || due.kind != DeadlineKind::PaneSynchronizedOutput {
        return;
    }
    let Some(syncing) = borrow
        .screens()
        .with_pane(key, |screens| {
            screens
                .base()
                .mode()
                .contains(ScreenMode::SYNC)
        })
    else {
        return;
    };
    let id = borrow
        .pane()
        .expect("pane facts were supplied")
        .id;
    crate::log_debug!("screen_write_handle_synchronized_output_due: %{} sync timer expired", id.get());
    let deadlines = borrow.deadlines();
    deadlines
        .records()
        .borrow_mut()
        .cancel(DeadlineOwner::Pane(key), DeadlineKind::PaneSynchronizedOutput);
    if syncing {
        flush_dirty(borrow, key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulator::screen::ScreenMode;
    use crate::kernel::cell::GRID_DEFAULT_CELL;
    use crate::kernel::geometry::Point;
    use std::time::Duration;
    use tokio::time::Instant;

    mod starting {
        use super::*;
        use crate::emulator::test_support::input::PaneFixture;
        use crate::emulator::test_support::screen_write::render;

        /// Given a writer without a pane, when sync is requested, then ordinary output is unchanged.
        #[test]
        fn absent_pane_does_not_enable_sync() {
            // Given
            let rows = render(4, 2, |writer| {
                // When
                writer.start_sync(None);
                writer.put_char(&GRID_DEFAULT_CELL, b'A');

                // Then
                assert!(
                    !writer
                        .screen()
                        .mode()
                        .contains(ScreenMode::SYNC)
                );
                assert_eq!(
                    writer
                        .screen()
                        .cursor(),
                    Point {
                        x: 1,
                        y: 0
                    }
                );
            });
            assert_eq!(
                rows[0][0]
                    .character
                    .as_bytes(),
                b"A"
            );
        }

        /// Given an attached pane, when sync starts and ends, then output is held and its deadline disarmed.
        #[test]
        fn sync_holds_output_until_explicit_end() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let owner = DeadlineOwner::Pane(fixture.pane());

            // When
            fixture.parse(b"\x1b[?2026hA\r\nB");

            // Then
            assert!(
                mux.deadlines()
                    .is_armed(owner, DeadlineKind::PaneSynchronizedOutput)
            );
            assert!(
                fixture
                    .tty_bytes(0)
                    .is_empty(),
                "sync leaked incremental output"
            );
            mux.with_registry_and_screens(|_, screens| {
                let screen = screens
                    .get(fixture.pane())
                    .unwrap()
                    .base();
                assert!(
                    screen
                        .mode()
                        .contains(ScreenMode::SYNC)
                );
                assert_eq!(
                    screen
                        .grid()
                        .view_cell(0, 0)
                        .character
                        .as_bytes(),
                    b"A"
                );
                assert_eq!(
                    screen
                        .grid()
                        .view_cell(0, 1)
                        .character
                        .as_bytes(),
                    b"B"
                );
            });
            fixture.parse(b"\x1b[?2026l");
            assert!(
                !mux.deadlines()
                    .is_armed(owner, DeadlineKind::PaneSynchronizedOutput)
            );
            assert!(
                !fixture
                    .tty_bytes(0)
                    .is_empty(),
                "sync end did not redraw held output"
            );
        }

        #[test]
        fn synchronized_scroll_is_emitted_once_without_unchanged_rows() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            core.client_borrow()
                .with_clients_mut(|clients| {
                    let key = clients.client_keys()[0];
                    let term = clients
                        .client_mut(key)
                        .unwrap()
                        .tty_mut()
                        .term_mut();
                    term.apply(b"csr=R%p1%d;%p2%d;", false);
                    term.apply(b"indn=I%p1%d;", false);
                });
            fixture.parse(b"ONE\r\nTWO\r\nTHREE\r\nFOUR\r\nFIVE");
            let before = fixture
                .tty_bytes(0)
                .len();
            fixture.parse(b"\x1b[?2026h\x1b[5;1H\r\nSIX");
            fixture.parse(b"\r\nSEVEN");
            assert_eq!(
                fixture
                    .tty_bytes(0)
                    .len(),
                before
            );
            fixture.parse(b"\x1b[?2026l");
            let output = fixture.tty_bytes(0);
            let frame = &output[before..];
            assert_eq!(
                frame
                    .windows(3)
                    .filter(|bytes| *bytes == b"I2;")
                    .count(),
                1
            );
            assert!(
                !frame
                    .windows(5)
                    .any(|bytes| bytes == b"THREE")
            );
            let ended = output.len();
            fixture.parse(b"\x1b[?2026l");
            assert_eq!(
                fixture
                    .tty_bytes(0)
                    .len(),
                ended
            );
        }
    }

    mod pane_sync {
        use super::*;
        use crate::emulator::test_support::input::PaneFixture;
        use crate::server::option_changes::OptionChanges;

        /// Observes the pane and deadline after any synchronized-output end path.
        fn assert_sync_ended(fixture: &PaneFixture) {
            let core = fixture.core();
            core.mux_borrow()
                .with_registry_and_screens_mut(|_, screens| {
                    let pane = screens
                        .get_mut(fixture.pane())
                        .unwrap();
                    assert!(
                        !pane
                            .base()
                            .mode()
                            .contains(ScreenMode::SYNC),
                        "sync mode retained"
                    );
                    assert!(
                        pane.sync_dirty_rows_mut()
                            .is_empty(),
                        "dirty rows retained"
                    );
                });
            assert!(
                !core
                    .mux_borrow()
                    .deadlines()
                    .is_armed(DeadlineOwner::Pane(fixture.pane()), DeadlineKind::PaneSynchronizedOutput),
                "sync deadline retained"
            );
        }

        /// Given a syncing pane with scrollbars, when alternate-screen entry resizes it, then sync ends.
        #[test]
        fn alternate_resize_ends_sync() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_window_options()
                .borrow_mut()
                .set_number(b"pane-scrollbars", 2);
            OptionChanges::new(core.server_borrow()).push(b"pane-scrollbars");

            // When
            fixture.parse(b"\x1b[?2026;1049hX");

            // Then
            assert_sync_ended(&fixture);
            core.mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    let pane = screens
                        .get(fixture.pane())
                        .unwrap();
                    assert!(
                        pane.base()
                            .saved_grid()
                            .is_some(),
                        "alternate screen not selected"
                    );
                });
        }

        /// Given held rows, when their parser is released, then redraw matches an explicit sync end byte for byte.
        #[test]
        fn releasing_a_syncing_parser_redraws_held_rows() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let dropped_output = {
                let fixture = PaneFixture::new(1);
                fixture.parse(b"\x1b[?2026hA");
                assert!(
                    fixture
                        .tty_bytes(0)
                        .is_empty(),
                    "sync did not hold output"
                );

                // When
                let parser = fixture
                    .core()
                    .mux_borrow()
                    .with_registry_and_screens_mut(|_, screens| {
                        screens
                            .get_mut(fixture.pane())
                            .unwrap()
                            .take_input_parser()
                    });
                let core = fixture.core();
                core.server_borrow()
                    .with_input(Some(fixture.pane()), |input| {
                        parser
                            .unwrap()
                            .release(input)
                    });
                assert_eq!(crate::emulator::test_support::input::registered_parser_count(core), 0);

                // Then
                assert_sync_ended(&fixture);
                fixture.tty_bytes(0)
            };
            let explicit = PaneFixture::new(1);
            explicit.parse(b"\x1b[?2026hA");
            explicit.parse(b"\x1b[?2026l");
            assert_sync_ended(&explicit);
            assert_eq!(dropped_output, explicit.tty_bytes(0), "parser drop redraw differs from explicit end");
        }

        /// Given held rows, when the armed deadline expires, then redraw matches an explicit sync end.
        #[test]
        fn deadline_redraws_like_explicit_end() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let expired_output = {
                let fixture = PaneFixture::new(1);
                let core = fixture.core();
                fixture.parse(b"\x1b[?2026hA\r\nB");
                assert!(
                    fixture
                        .tty_bytes(0)
                        .is_empty(),
                    "sync did not hold output"
                );

                // When
                let now = Instant::now() + Duration::from_secs(2);
                let due = loop {
                    let due = core
                        .pop_due(now, core.deadline_revision_cutoff())
                        .expect("synchronized-output deadline was not due");
                    if due.owner == DeadlineOwner::Pane(fixture.pane())
                        && due.kind == DeadlineKind::PaneSynchronizedOutput
                    {
                        break due;
                    }
                };
                core.ui_borrow()
                    .with_pane_writer(fixture.pane(), |borrow| {
                        screen_write_handle_synchronized_output_due(borrow, fixture.pane(), due)
                    });

                // Then
                assert_sync_ended(&fixture);
                fixture.tty_bytes(0)
            };
            let explicit = PaneFixture::new(1);
            explicit.parse(b"\x1b[?2026hA\r\nB");
            explicit.parse(b"\x1b[?2026l");
            assert_sync_ended(&explicit);
            assert_eq!(expired_output, explicit.tty_bytes(0), "deadline redraw differs from explicit end");
        }
    }
}
