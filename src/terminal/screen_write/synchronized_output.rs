use super::*;
use crate::mux::PaneId;

/// A short mutation borrow of the pane-owned synchronized-output row tracker.
pub(super) struct DirtyRows<'a> {
    rows: &'a mut Vec<bool>,
}

impl<'a> DirtyRows<'a> {
    pub(super) fn new(rows: &'a mut Vec<bool>) -> Self {
        Self {
            rows,
        }
    }

    pub(super) fn mark(&mut self, height: u32, mut y: u32, mut count: u32) {
        if self
            .rows
            .len()
            != height as usize
        {
            // Resizing an already dirty screen requires a complete redraw.
            if !self
                .rows
                .is_empty()
            {
                y = 0;
                count = height;
            }
            self.rows
                .clear();
            self.rows
                .resize(height as usize, false);
        }
        for line in y..y + count {
            self.rows[line as usize] = true;
        }
    }
}

/// Ends synchronized output on a pane and draws the lines it held back.
pub(crate) fn screen_write_stop_sync(core: &CoreState, key: PaneKey) {
    let syncing = core.with_registry(|registry| {
        registry
            .pane(key)
            .is_some_and(|pane| {
                pane.base()
                    .mode()
                    .contains(ScreenMode::SYNC)
            })
    });
    if !syncing {
        return;
    }
    core.disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneSynchronizedOutput);
    let id = flush_dirty(core, key);
    crate::log_debug!("screen_write_stop_sync: %{} stopped sync mode", id.get());
}

/// Commits the shared sync-end phase before any redraw can re-enter the pane.
fn flush_dirty(core: &CoreState, key: PaneKey) -> PaneId {
    let (id, dirty_rows) = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(key)
            .expect("synchronized-output pane is registered");
        pane.base_mut()
            .remove_mode(ScreenMode::SYNC);
        (pane.id(), mem::take(pane.sync_dirty_rows_mut()))
    });

    // SYNC is already cleared: reentrant TTY dispatch cannot add rows to the taken tracker.
    if !dirty_rows.is_empty() {
        let mut writer = ScreenWriter::start_moved(core, key);
        let mut context = empty_tty_context();
        writer.init_tty_context(&mut context, true, true);
        let mut lines = 0;
        for (y, dirty) in dirty_rows
            .into_iter()
            .enumerate()
        {
            if dirty {
                writer.redraw_line(&mut context, y as u32);
                lines += 1;
            }
        }
        crate::log_debug!("screen_write_flush_dirty: %{} had {} dirty lines", id.get(), lines);
        writer.finish();
    }
    id
}

/// Redraws held rows for an expired pane sync deadline, preserving the timer-specific log.
pub(crate) fn screen_write_handle_synchronized_output_due(core: &CoreState, key: PaneKey, due: DueDeadline) {
    if due.owner != DeadlineOwner::Pane(key) || due.kind != DeadlineKind::PaneSynchronizedOutput {
        return;
    }
    let Some((id, syncing)) = core.with_registry(|registry| {
        registry
            .pane(key)
            .map(|pane| {
                (
                    pane.id(),
                    pane.base()
                        .mode()
                        .contains(ScreenMode::SYNC),
                )
            })
    }) else {
        return;
    };
    crate::log_debug!("screen_write_handle_synchronized_output_due: %{} sync timer expired", id.get());
    core.disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneSynchronizedOutput);
    if syncing {
        flush_dirty(core, key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod starting {
        use super::*;
        use crate::terminal::input::test_support::PaneFixture;
        use crate::terminal::screen_write::test_support::render;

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
            let owner = DeadlineOwner::Pane(fixture.pane());

            // When
            fixture.parse(b"\x1b[?2026hA\r\nB");

            // Then
            assert!(core.is_armed(owner, DeadlineKind::PaneSynchronizedOutput));
            assert!(
                fixture
                    .tty_bytes(0)
                    .is_empty(),
                "sync leaked incremental output"
            );
            core.with_registry(|registry| {
                let screen = registry
                    .pane(fixture.pane())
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
            assert!(!core.is_armed(owner, DeadlineKind::PaneSynchronizedOutput));
            assert!(
                !fixture
                    .tty_bytes(0)
                    .is_empty(),
                "sync end did not redraw held output"
            );
        }
    }

    mod pane_sync {
        use super::*;
        use crate::terminal::input::test_support::PaneFixture;

        /// Observes the pane and deadline after any synchronized-output end path.
        fn assert_sync_ended(fixture: &PaneFixture) {
            let core = fixture.core();
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(fixture.pane())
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
                !core.is_armed(DeadlineOwner::Pane(fixture.pane()), DeadlineKind::PaneSynchronizedOutput),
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
            core.global_window_options()
                .borrow_mut()
                .set_number(b"pane-scrollbars", 2);
            crate::app::option_changes::OptionChanges::new(core).push(b"pane-scrollbars");

            // When
            fixture.parse(b"\x1b[?2026;1049hX");

            // Then
            assert_sync_ended(&fixture);
            core.with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                assert!(
                    pane.base()
                        .saved_grid()
                        .is_some(),
                    "alternate screen not selected"
                );
            });
        }

        /// Given held rows, when their parser is dropped, then redraw matches an explicit sync end byte for byte.
        #[test]
        fn dropping_a_syncing_parser_redraws_held_rows() {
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
                    .with_registry_mut(|registry| {
                        registry
                            .pane_mut(fixture.pane())
                            .unwrap()
                            .take_input_parser()
                    });
                drop(parser);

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
                screen_write_handle_synchronized_output_due(core, fixture.pane(), due);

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

    mod marking {
        use super::*;

        /// Given no pending rows, when marking a span, then only that span becomes dirty.
        #[test]
        fn first_span_does_not_dirty_other_rows() {
            // Given
            let mut rows = Vec::new();
            // When
            DirtyRows::new(&mut rows).mark(4, 1, 2);
            // Then
            assert_eq!(rows, [false, true, true, false], "dirty span: {rows:?}");
        }

        /// Given a dirty screen, when resized, then every row is marked for redraw.
        #[test]
        fn resize_invalidates_all_rows() {
            // Given
            let mut rows = vec![false, true];
            // When
            DirtyRows::new(&mut rows).mark(4, 2, 1);
            // Then
            assert_eq!(rows, [true; 4], "resized dirty span: {rows:?}");
        }
    }
}
