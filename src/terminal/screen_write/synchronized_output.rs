#![allow(unsafe_code)]

use super::*;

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

    /// Draws the pane's dirty rows after synchronized output has ended.
    pub(super) unsafe fn flush(core: &crate::app::core::CoreState, pane: *mut Pane) {
        if (*pane)
            .sync_dirty
            .is_empty()
        {
            return;
        }
        let mut writer = ScreenWriter::start_pane(core, (*pane).model_key(), &mut (*pane).base);
        let mut context = empty_tty_context();
        writer.init_tty_context(&mut context, true, true);
        let mut lines = 0;
        for y in 0..writer
            .screen
            .grid()
            .height
        {
            if (&(*pane).sync_dirty)[y as usize] {
                writer.redraw_line(&mut context, y);
                lines += 1;
            }
        }
        crate::log_debug!(
            "screen_write_flush_dirty: %{} had {} dirty lines",
            (*pane)
                .id
                .get(),
            lines
        );
        writer.finish();
        screen_write_clear_dirty(pane.as_mut());
    }
}

/// Starts synchronized output on a pane, ending it by itself after a second.
pub(crate) fn screen_write_start_sync(core: &crate::app::core::CoreState, pane: Option<PaneKey>) {
    let Some(key) = pane else { return };
    let (id, order) = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(key)
            .expect("synchronized-output pane is registered");
        pane.base_mut()
            .mode
            .insert(ScreenMode::SYNC);
        (
            pane.id,
            pane.sync_deadline_order
                .expect("registered pane has no synchronized-output deadline order"),
        )
    });
    core.try_arm(
        DeadlineOwner::Pane(key),
        DeadlineKind::PaneSynchronizedOutput,
        order,
        Instant::now() + Duration::from_secs(1),
    )
    .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    crate::log_debug!("screen_write_start_sync: %{} started sync mode", id.get());
}

/// Ends synchronized output on a pane and draws the lines it held back.
pub unsafe fn screen_write_stop_sync(pane: *mut Pane) {
    if pane.is_null()
        || !(*pane)
            .base()
            .mode
            .contains(ScreenMode::SYNC)
    {
        return;
    }
    let model = (*pane).model();
    let key = (*pane)
        .key
        .expect("registered pane has no model key");
    let core = model.state();
    core.disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneSynchronizedOutput);
    (*pane)
        .base_mut()
        .mode
        .remove(ScreenMode::SYNC);
    DirtyRows::flush(core, pane);
    crate::log_debug!(
        "screen_write_stop_sync: %{} stopped sync mode",
        (*pane)
            .id
            .get()
    );
}

/// Forgets which lines synchronized output held back on a pane.
pub fn screen_write_clear_dirty(pane: Option<&mut Pane>) {
    if let Some(pane) = pane {
        pane.sync_dirty
            .clear();
    }
}

pub(crate) unsafe fn screen_write_handle_synchronized_output_due(
    core: &crate::app::core::CoreState,
    pane: *mut Pane,
    due: DueDeadline,
) {
    let Some(key) = (*pane).key else { return };
    if due.owner != DeadlineOwner::Pane(key) || due.kind != DeadlineKind::PaneSynchronizedOutput {
        return;
    }
    crate::log_debug!(
        "screen_write_handle_synchronized_output_due: %{} sync timer expired",
        (*pane)
            .id
            .get()
    );
    if (*pane)
        .base()
        .mode
        .contains(ScreenMode::SYNC)
    {
        (*pane)
            .base_mut()
            .mode
            .remove(ScreenMode::SYNC);
        DirtyRows::flush(core, pane);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
