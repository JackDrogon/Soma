use super::*;

impl<'screen> ScreenWriter<'screen> {
    pub(super) fn pane(&self) -> *mut Pane {
        let (Some(model), Some(key)) = (self.model, self.pane) else {
            return ptr::null_mut();
        };
        // SAFETY: writers are only used by the server role while its driver owns the core;
        // this lookup does not re-enter the registry or retain the reference.
        unsafe {
            model.with_registry(|registry| {
                registry
                    .pane(key)
                    .map_or(ptr::null_mut(), |pane| ptr::from_ref(pane).cast_mut())
            })
        }
    }

    /// A writer onto `s` with nothing collected, making the screen's line
    /// lists if no writer has made them yet.
    pub(crate) fn resume(screen: &'screen mut Screen, state: WriterState) -> Self {
        if screen.write_list.is_empty() {
            screen_write_make_list(screen);
        }
        Self { state, screen }
    }

    pub(super) fn screen_pointer(&mut self) -> *mut Screen {
        ptr::from_mut(self.screen)
    }

    /// A writer onto a pane's screen, or onto `s` shown in that pane when `s`
    /// is not null.
    pub unsafe fn start_pane(pane: *mut Pane, screen: &'screen mut Screen) -> Self {
        let pane_ref = &*pane;
        let key = pane_ref.key.expect("registered pane has no model key");
        let state = WriterState {
            model: pane_ref.model,
            pane: Some(key),
            target: WriterTarget::PaneBase(key),
            ..WriterState::default()
        };
        let writer = Self::resume(screen, state);
        let grid = writer.screen.grid();
        crate::log_debug!(
            "screen_write_start_pane: size {}x{}, pane %{} (at {},{})",
            grid.width,
            grid.height,
            pane_ref.id.get(),
            pane_ref.xoff,
            pane_ref.yoff,
        );
        writer
    }

    /// A writer onto `s` whose terminal context `init_tty_context` fills in.
    pub unsafe fn start_callback(
        screen: &'screen mut Screen,
        init_tty_context: Option<InitTtyContext>,
        target: WriterTarget,
    ) -> Self {
        let state = WriterState {
            init_tty_context,
            target,
            ..WriterState::default()
        };
        let writer = Self::resume(screen, state);
        let grid = writer.screen.grid();
        crate::log_debug!("screen_write_start_callback: size {}x{}, with callback", grid.width, grid.height,);
        writer
    }

    /// A writer onto `s` that no terminal shows.
    pub unsafe fn start(screen: &'screen mut Screen) -> Self {
        let writer = Self::resume(screen, WriterState::default());
        let grid = writer.screen.grid();
        crate::log_debug!("screen_write_start: size {}x{}, no pane", grid.width, grid.height);
        writer
    }

    /// Ends the writer (tmux `screen_write_stop`): the run being collected
    /// goes onto its line and everything collected is sent to the terminals.
    pub unsafe fn finish(&mut self) {
        screen_write_collect_end(self);
        screen_write_collect_flush(self, false, "screen_write_stop");
    }

    pub(crate) fn into_state(self) -> WriterState {
        self.state
    }
}

/// Resets the screen's modes, tabs and scroll region and clears it.
pub unsafe fn screen_write_reset(writer: &mut ScreenWriter<'_>) {
    let screen = writer.screen_pointer();
    let grid = (*screen).grid();
    (&mut *screen).reset_tabs();
    screen_write_scrollregion(writer, 0, grid.height.checked_sub(1).unwrap_or(u32::MAX));
    (*screen).mode = ScreenMode::CURSOR | ScreenMode::WRAP;
    if crate::app::core::current_core()
        .state()
        .options(OptionOwner::Global)
        .number(b"extended-keys")
        == 2
    {
        (*screen).mode = (*screen).mode.difference(ScreenMode::EXTENDED_KEY_MODES) | ScreenMode::EXTENDED_KEYS;
    }
    screen_write_clearscreen(writer, Colour::Default);
    screen_write_set_cursor(writer, Some(0), Some(0));
}

/// Where a pane sits in its window, or the origin for a writer with no pane.
pub(super) fn pane_offset(pane: Option<&Pane>) -> (i32, i32) {
    match pane {
        Some(pane) => (pane.xoff, pane.yoff),
        None => (0, 0),
    }
}

pub(crate) unsafe fn screen_write_handle_synchronized_output_due(pane: *mut Pane, due: DueDeadline) {
    let Some(key) = (*pane).key else {
        return;
    };
    if due.owner != DeadlineOwner::Pane(key) || due.kind != DeadlineKind::PaneSynchronizedOutput {
        return;
    }
    crate::log_debug!(
        "screen_write_handle_synchronized_output_due: %{} sync timer expired",
        (*pane).id.get()
    );
    if (*pane).base.mode.contains(ScreenMode::SYNC) {
        (*pane).base.mode.remove(ScreenMode::SYNC);
        screen_write_flush_dirty(pane);
    }
}
