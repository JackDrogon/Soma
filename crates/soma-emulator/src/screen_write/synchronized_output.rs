use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_owner::DeadlineOwner;
use soma_deadline::deadline_state::DueDeadline;
use soma_kernel::model_key::PaneKey;
use soma_kernel::pane_id::PaneId;

use super::screen_writer::ScreenWriter;
use crate::screen::screen::ScreenMode;
use crate::writer_borrow::WriterBorrow;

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
    soma_platform::log_debug!("screen_write_stop_sync: %{} stopped sync mode", id.get());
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
        soma_platform::log_debug!("screen_write_flush_dirty: %{} had {} dirty lines", id.get(), lines);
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
    soma_platform::log_debug!("screen_write_handle_synchronized_output_due: %{} sync timer expired", id.get());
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
    use soma_kernel::cell::GRID_DEFAULT_CELL;
    use soma_kernel::geometry::Point;

    use crate::screen::screen::ScreenMode;

    mod starting {
        use super::*;
        use crate::test_fixtures::screen_write::render;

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
    }
}
