use super::*;

/// Copy-mode orchestration. State borrows end before redraw, jobs or pane writes.
pub(super) struct CopyCtx<'a, 'c> {
    mode: &'a mut ModeCtx<'c>,
}

impl<'a, 'c> CopyCtx<'a, 'c> {
    pub(super) fn new(mode: &'a mut ModeCtx<'c>) -> Self {
        Self {
            mode,
        }
    }

    /// Appends view output before redrawing the rows changed by its literal or terminal parser.
    pub(super) fn append_line(&mut self, parse: bool, build: impl FnOnce(&mut ByteWriter)) {
        let message = build_bytes(build);
        let message = c_string_bytes(&message);
        let state = self
            .mode
            .state::<CopyModeState>();
        let (old_cursor_y, history_size, cursor_y) = {
            let mut data = state.borrow_mut();
            data.append_view_line(
                self.mode
                    .core(),
                self.mode
                    .id(),
                message,
                parse,
            )
        };
        if history_size != 0 {
            window_copy_redraw_lines_ctx(self.mode, 0, 1);
        }
        // Parsed output can move above the old cursor through an escape sequence.
        window_copy_redraw_lines_ctx(self.mode, old_cursor_y, (cursor_y + 1).wrapping_sub(old_cursor_y));
    }

    /// Resolves mouse coordinates in the target copy mode before moving its cursor.
    pub(super) fn move_mouse(&mut self, mouse: &MouseEvent) {
        let core = self
            .mode
            .core();
        let target = core.with_registry(|registry| {
            crate::command::target_finder::TargetFinder::new(registry).mouse_pane_target(mouse)
        });
        let Some((pane, _, _)) = target else { return };
        let target = core.with_registry(|registry| {
            let pane = registry.pane(pane)?;
            Some((selection::mouse_target_mode(pane)?, pane.mouse_position(mouse, false)?))
        });
        let Some((mode_id, (column, row))) = target else { return };
        window_copy_dispatch(core, mode_id, |context| {
            let state = context.state::<CopyModeState>();
            let column = {
                let data = state.borrow();
                let backing = data.backing();
                data.cursor_unoffset(
                    backing.grid(),
                    context.core(),
                    context.window_owner(),
                    column,
                    data.screen()
                        .grid()
                        .width(),
                )
            };
            window_copy_update_cursor_ctx(context, column, row);
        });
    }

    fn mode_keys(&self) -> ModeKeys {
        ModeKeys::from(option_number(
            self.mode
                .core(),
            self.mode
                .window_owner(),
            b"mode-keys",
        ))
    }

    pub(super) fn write_pane<R>(
        &mut self,
        write: impl FnOnce(&mut ModeCtx<'_>, &mut ScreenWriter<'_>) -> R,
    ) -> R {
        let mut writer = ScreenWriter::start_visible(
            self.mode
                .core(),
            self.mode
                .pane_key(),
        );
        let result = write(self.mode, &mut writer);
        writer.finish();
        result
    }

    pub(super) fn scrollbar_overlay_visible(&self) -> bool {
        self.mode
            .core()
            .with_registry(|registry| {
                let pane = registry
                    .pane(
                        self.mode
                            .pane_key(),
                    )
                    .expect("copy pane is registered");
                let window = registry
                    .window_storage(
                        pane.window_key()
                            .expect("copy pane has a window"),
                    )
                    .expect("copy window is registered");
                pane.scrollbar_overlay(window, registry) && pane.scrollbar_visible(window, registry)
            })
    }

    pub(super) fn copy_motion(&mut self, motion: CopyMotion<'_>, no_reset: bool) {
        let vi_mode = match motion {
            CopyMotion::Right {
                ..
            }
            | CopyMotion::LineEnd
            | CopyMotion::NextWordEnd(_)
            | CopyMotion::PreviousWord {
                ..
            } => self.mode_keys() == ModeKeys::Vi,
            _ => false,
        };
        let movement = {
            let state = self
                .mode
                .state::<CopyModeState>();
            let data = state.borrow();
            // SAFETY: the mode owns the backing screen throughout this state borrow.
            let backing = data.backing();
            data.cursor_motion(backing.grid(), motion, vi_mode)
        };
        self.copy_acquire_cursor(movement, no_reset);
    }

    pub(super) fn copy_acquire_cursor(&mut self, movement: CopyCursorMove, no_reset: bool) {
        /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
        for _ in 0..movement.scroll_count {
            window_copy_cursor_vertical(self.mode, movement.upward, true);
        }
        window_copy_update_cursor_ctx(self.mode, movement.column, movement.row);
        if window_copy_update_selection_ctx(self.mode, true, no_reset) {
            window_copy_redraw_lines_ctx(self.mode, movement.redraw_start, movement.redraw_count);
        }
    }

    pub(super) fn copy_history_edge(&mut self, top: bool) {
        let state = self
            .mode
            .state::<CopyModeState>();
        let swap_end = {
            let data = state.borrow();
            // SAFETY: the mode owns the backing screen throughout this state borrow.
            let backing = data.backing();
            data.should_swap_line_end(backing.grid(), top)
        };
        if swap_end {
            self.copy_other_end();
        }
        let vi_mode = !top && self.mode_keys() == ModeKeys::Vi;
        let (old_scroll, search_regex) = {
            let mut data = state.borrow_mut();
            data.move_to_history_edge(top, vi_mode)
        };
        if let Some(search_regex) = search_regex {
            window_copy_search_marks_ctx(self.mode, None, search_regex, true);
        }
        window_copy_update_selection_ctx(self.mode, true, false);
        if state
            .borrow()
            .history_offset()
            != old_scroll
        {
            self.mode
                .core()
                .panes()
                .show_scrollbar(
                    self.mode
                        .pane_key(),
                    true,
                );
        }
    }

    pub(super) fn copy_paragraph(&mut self, forward: bool) {
        let state = self
            .mode
            .state::<CopyModeState>();
        let (column, row) = {
            let data = state.borrow();
            // SAFETY: the mode owns the backing screen throughout this state borrow.
            let backing = data.backing();
            data.paragraph_position(backing.grid(), forward)
        };
        window_copy_scroll_to_ctx(self.mode, column, row, 0);
    }

    pub(super) fn copy_goto_line(&mut self, text: &BStr) {
        let Ok(line) = strtonum(text, -1, i32::MAX.into()) else {
            return;
        };
        let absolute = {
            // SAFETY: the active mode keeps its pane and window alive during option reads.

            let state = self
                .mode
                .state::<CopyModeState>();
            let data = state.borrow();
            data.line_numbers_are_absolute(
                self.mode
                    .core(),
                self.mode
                    .window_owner(),
            )
        };
        let state = self
            .mode
            .state::<CopyModeState>();
        {
            let mut data = state.borrow_mut();
            data.goto_line(line as i32, absolute);
        }
        window_copy_update_selection_ctx(self.mode, true, false);
        window_copy_redraw_screen_ctx(self.mode);
    }

    pub(super) fn copy_prompt(&mut self, forward: bool, start_output: bool) {
        let state = self
            .mode
            .state::<CopyModeState>();
        let moved = {
            let mut data = state.borrow_mut();
            data.move_to_prompt(forward, start_output)
        };
        if moved {
            window_copy_update_selection_ctx(self.mode, true, false);
            window_copy_redraw_screen_ctx(self.mode);
        }
    }

    pub(super) fn copy_other_end(&mut self) {
        let vi_mode = self.mode_keys() == ModeKeys::Vi;
        let state = self
            .mode
            .state::<CopyModeState>();
        let changed = {
            let mut data = state.borrow_mut();
            data.other_end(vi_mode)
        };
        if changed {
            window_copy_update_selection_ctx(self.mode, true, true);
            window_copy_redraw_screen_ctx(self.mode);
        }
    }

    pub(super) fn copy_rectangle(&mut self, enabled: bool) {
        let vi_mode = self.mode_keys() == ModeKeys::Vi;
        let state = self
            .mode
            .state::<CopyModeState>();
        let cursor = {
            let mut data = state.borrow_mut();
            data.set_rectangle(enabled, vi_mode)
        };
        if let Some((x, y)) = cursor {
            window_copy_update_cursor_ctx(self.mode, x, y);
        }
        window_copy_update_selection_ctx(self.mode, true, false);
        window_copy_redraw_screen_ctx(self.mode);
    }

    pub(super) fn copy_start_drag(&mut self, mouse_x: u32, mouse_y: u32) {
        let owner = {
            // SAFETY: the active mode keeps the pane and window alive during the option snapshot.

            self.mode
                .window_owner()
        };
        let state = self
            .mode
            .state::<CopyModeState>();
        let (cursor, selection_position) = {
            let data = state.borrow();
            // SAFETY: the mode owns the backing screen throughout this state borrow.
            let backing = data.backing();
            let grid = backing.grid();
            let position = data.mouse_selection_position(
                grid,
                self.mode
                    .core(),
                owner,
                mouse_x,
                mouse_y,
            );
            let column = data.cursor_unoffset(
                grid,
                self.mode
                    .core(),
                owner,
                mouse_x,
                data.screen()
                    .grid()
                    .width(),
            );
            ((column, mouse_y), position)
        };
        let start = {
            let mut data = state.borrow_mut();
            data.start_mouse_selection(cursor, selection_position)
        };
        let (mut column, mut row) = start.cursor;
        match start.unit {
            CopySelectionUnit::Word => {
                let has_separators = state
                    .borrow()
                    .selection()
                    .separators()
                    .is_some();
                if has_separators {
                    window_copy_update_cursor_ctx(self.mode, column, row);
                    let data = state.borrow();
                    // SAFETY: the mode owns the backing screen throughout this state borrow.
                    let backing = data.backing();
                    (column, row) = data
                        .word_drag_cursor(backing.grid())
                        .expect("word drag has separators");
                }
                window_copy_update_cursor_ctx(self.mode, column, row);
            }
            CopySelectionUnit::Line => window_copy_update_cursor_ctx(self.mode, 0, row),
            CopySelectionUnit::Char => {
                window_copy_update_cursor_ctx(self.mode, column, row);
                if let Some(endpoint) = start.endpoint {
                    if endpoint != CopyCursorDrag::None {
                        state
                            .borrow_mut()
                            .selection_mut()
                            .mode_mut()
                            .dragging = endpoint;
                    }
                    window_copy_update_selection_ctx(self.mode, true, false);
                } else {
                    window_copy_start_selection_ctx(self.mode);
                }
            }
        }
        window_copy_redraw_screen_ctx(self.mode);
    }

    pub(super) fn copy_drag_update(&mut self, mouse_x: u32, mouse_y: u32) {
        let owner = {
            // SAFETY: the active mode keeps the pane and window alive during the option snapshot.

            self.mode
                .window_owner()
        };
        let state = self
            .mode
            .state::<CopyModeState>();
        let (column, old_cursor, height) = {
            let data = state.borrow();
            // SAFETY: the mode owns the backing screen throughout this state borrow.
            let backing = data.backing();
            let column = data.cursor_unoffset(
                backing.grid(),
                self.mode
                    .core(),
                owner,
                mouse_x,
                data.screen()
                    .grid()
                    .width(),
            );
            (
                column,
                (
                    data.position()
                        .x,
                    data.position()
                        .y,
                ),
                data.screen()
                    .grid()
                    .height(),
            )
        };
        window_copy_update_cursor_ctx(self.mode, column, mouse_y);
        if window_copy_update_selection_ctx(self.mode, true, false) {
            self.copy_redraw_selection(old_cursor.1);
        }
        let direction = state
            .borrow()
            .drag_scroll_direction(old_cursor, mouse_y, height);
        if let Some(upward) = direction {
            window_copy_arm_deadline_ctx(self.mode, DeadlineKind::CopyDrag);
            window_copy_cursor_vertical(self.mode, upward, true);
        }
    }

    pub(super) fn copy_page(&mut self, upward: bool, half_page: bool, scroll_exit: bool) -> bool {
        let state = self
            .mode
            .state::<CopyModeState>();
        let (end_of_line, exit_mode, search_regex) = {
            let mut data = state.borrow_mut();
            let end_of_line = data.page_scroll(upward, half_page);
            (
                end_of_line,
                !upward
                    && scroll_exit
                    && data.history_offset() == 0
                    && data
                        .screen()
                        .selection()
                        .is_none(),
                data.search()
                    .rescan_regex(),
            )
        };
        if end_of_line {
            window_copy_cursor_end_of_line(self.mode);
        }
        if exit_mode {
            return true;
        }
        if let Some(search_regex) = search_regex {
            window_copy_search_marks_ctx(self.mode, None, search_regex, true);
        }
        window_copy_update_selection_ctx(self.mode, true, false);
        self.mode
            .core()
            .panes()
            .show_scrollbar(
                self.mode
                    .pane_key(),
                true,
            );
        window_copy_redraw_screen_ctx(self.mode);
        false
    }

    pub(super) fn copy_scrollbar(
        &mut self,
        slider_mouse_position: i32,
        mouse_y: u32,
        tty_y_offset: u32,
        scroll_exit: bool,
    ) {
        let core = self
            .mode
            .core();
        let pane = self
            .mode
            .pane_key();
        let drag = core.with_registry(|registry| {
            let pane = registry
                .pane(pane)
                .expect("scrollbar mode pane is registered");
            ScrollbarDrag {
                height: pane
                    .size()
                    .height,
                top: pane
                    .position()
                    .y as u32,
                slider_height: pane
                    .scrollbar_slider()
                    .1,
                grab_position: slider_mouse_position,
            }
        });
        let state = self
            .mode
            .state::<CopyModeState>();
        let (offset, size) = state
            .borrow()
            .current_offset();
        let delta = drag.scroll_delta((offset, size), mouse_y, tty_y_offset);
        let end_of_line = {
            let mut data = state.borrow_mut();
            data.scrollbar_scroll(delta)
        };
        if end_of_line {
            window_copy_cursor_end_of_line(self.mode)
        }
        let (exit_mode, search_regex) = {
            let data = state.borrow();
            (
                scroll_exit
                    && data.history_offset() == 0
                    && data
                        .screen()
                        .selection()
                        .is_none(),
                data.search()
                    .rescan_regex(),
            )
        };
        if exit_mode {
            self.mode
                .core()
                .modes()
                .reset_pane(
                    self.mode
                        .pane_key(),
                );
            return;
        }
        if let Some(search_regex) = search_regex {
            window_copy_search_marks_ctx(self.mode, None, search_regex, true);
        }
        window_copy_update_selection_view_ctx(self.mode, true, false);
        self.mode
            .core()
            .panes()
            .show_scrollbar(
                self.mode
                    .pane_key(),
                true,
            );
        window_copy_redraw_screen_ctx(self.mode);
    }

    pub(super) fn copy_jump(&mut self, jump: CopyJump) {
        let one_more = jump == CopyJump::ToBackward && self.mode_keys() != ModeKeys::Vi;
        let state = self
            .mode
            .state::<CopyModeState>();
        let movement = {
            let data = state.borrow();
            // SAFETY: the mode owns the backing screen throughout this state borrow.
            let backing = data.backing();
            data.jump_movement(
                backing.grid(),
                data.jump()
                    .target(),
                jump,
                one_more,
            )
        };
        if let Some(movement) = movement {
            self.copy_acquire_cursor(movement, false)
        }
    }

    pub(super) fn copy_start_jump(&mut self, command: &CopyCommandContext, jump: CopyJump) {
        let repeat_count = self
            .mode
            .prefix();
        let arguments = &command.wargs;
        let text = arguments
            .string(0)
            .expect("jump has one argument");
        let Some(character) = CopyJump::character(
            self.mode
                .core()
                .utf8(),
            text,
        ) else {
            return;
        };
        {
            let mut data = command
                .state
                .borrow_mut();
            data.jump_mut()
                .start(jump, character);
        }
        for _ in 0..repeat_count {
            // SAFETY: this command has initialized the jump target and the mode is active.
            self.copy_jump(jump);
        }
    }

    pub(super) fn copy_repeat_jump(&mut self, command: &CopyCommandContext, reverse: bool) {
        let repeat_count = self
            .mode
            .prefix();
        let jump = {
            let data = command
                .state
                .borrow();
            data.jump()
                .repeat(reverse)
        };
        if let Some(jump) = jump {
            for _ in 0..repeat_count {
                // SAFETY: a saved jump type has an initialized target owned by the active mode.
                self.copy_jump(jump);
            }
        }
    }

    pub(super) fn copy_jump_to_mark(&mut self) {
        let state = self
            .mode
            .state::<CopyModeState>();
        {
            let mut data = state.borrow_mut();
            data.jump_to_mark();
        }
        window_copy_update_selection_ctx(self.mode, false, false);
        window_copy_redraw_screen_ctx(self.mode);
    }

    pub(super) fn copy_redraw_selection(&mut self, old_y: u32) {
        let state = self
            .mode
            .state::<CopyModeState>();
        let (start, count) = {
            let data = state.borrow();
            // SAFETY: the mode owns the backing screen throughout this state borrow.
            let backing = data.backing();
            data.selection_redraw_rows(backing.grid(), old_y)
        };
        window_copy_redraw_lines_ctx(self.mode, start, count);
    }

    pub(super) fn copy_line_output(
        &mut self,
        command_state: &CopyCommandContext,
        from_line_start: bool,
        pipe: bool,
        cancel: bool,
    ) -> CopyCommandAction {
        let repeat = self
            .mode
            .prefix();
        let output = command_state.expanded_output(self.mode, pipe);
        let saved_cursor = {
            let mut data = command_state
                .state
                .borrow_mut();
            if from_line_start {
                data.selection_mut()
                    .mode_mut()
                    .unit = CopySelectionUnit::Char
            }
            (data.position(), data.history_offset())
        };
        if from_line_start {
            window_copy_cursor_start_of_line(self.mode)
        }
        window_copy_start_selection_ctx(self.mode);
        for _ in 1..repeat {
            window_copy_cursor_vertical(self.mode, false, false)
        }
        window_copy_cursor_end_of_line(self.mode);
        if output
            .session()
            .is_some()
        {
            let (set_paste, set_clipboard) = output.destinations();
            if pipe {
                self.copy_pipe(output.session(), output.prefix(), output.command(), set_paste, set_clipboard);
            } else {
                self.copy_selection(output.prefix(), set_paste, set_clipboard);
            }
            if cancel {
                return CopyCommandAction::Cancel;
            }
        }
        if !window_copy_mode_is_current(self.mode) {
            return CopyCommandAction::Redraw;
        }
        window_copy_clear_selection_ctx(self.mode);
        if !window_copy_mode_is_current(self.mode) {
            return CopyCommandAction::Redraw;
        }
        let mut data = command_state
            .state
            .borrow_mut();
        data.cursor_mut()
            .restore_view(saved_cursor.0, saved_cursor.1);
        CopyCommandAction::Redraw
    }

    pub(super) fn copy_selection_bytes(&self) -> Option<Vec<u8>> {
        let keys = self.mode_keys();
        let state = self
            .mode
            .state::<CopyModeState>();
        let data = state.borrow();
        // SAFETY: the mode owns the backing screen throughout this state borrow.
        let backing = data.backing();
        data.selection_bytes(backing.grid(), keys)
    }

    fn copy_buffer(&mut self, prefix: Option<&BStr>, buffer: Vec<u8>, set_paste: bool, set_clipboard: bool) {
        let core = self
            .mode
            .core();
        let clipboard_enabled = option_number(core, OptionOwner::Global, b"set-clipboard") != 0;
        if set_clipboard && clipboard_enabled {
            let owner = self
                .mode
                .window_owner();
            let line_numbers_active = {
                let state = self
                    .mode
                    .state::<CopyModeState>();
                state
                    .borrow()
                    .line_numbers_active(core, owner)
            };
            let redraw = core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(
                        self.mode
                            .pane_key(),
                    )
                    .expect("mode pane disappeared during copy");
                if line_numbers_active
                    && pane
                        .flags()
                        .contains(crate::mux::window::PaneFlags::REDRAW)
                {
                    pane.remove_flags(crate::mux::window::PaneFlags::REDRAW);
                    crate::mux::window::PaneFlags::REDRAW
                } else {
                    crate::mux::window::PaneFlags::empty()
                }
            });
            self.write_pane(|_, writer| {
                // The clipboard API narrows the paste buffer length to u32 like C.
                let clipboard_length = buffer.len() as u32;
                writer.set_selection(b"\0", &buffer[..clipboard_length as usize]);
            });
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(
                        self.mode
                            .pane_key(),
                    )
                    .expect("mode pane disappeared during copy");
                pane.insert_flags(redraw);
            });
            Events::new(core).fire(Notification::PaneSetClipboard(NotificationData::for_pane_key(
                core,
                self.mode
                    .pane_key(),
            )));
        }
        if set_paste {
            crate::app::paste::paste_add_bytes(core, prefix.map(|prefix| prefix.as_ref()), buffer)
        }
    }

    pub(super) fn copy_pipe(
        &mut self,
        session: Option<SessionKey>,
        prefix: Option<&BStr>,
        command: Option<&BStr>,
        set_paste: bool,
        set_clipboard: bool,
    ) {
        if let Some(buffer) = self.copy_pipe_bytes(session, command) {
            self.copy_buffer(prefix, buffer, set_paste, set_clipboard);
        }
    }

    pub(super) fn copy_selection(&mut self, prefix: Option<&BStr>, set_paste: bool, set_clipboard: bool) {
        if let Some(buffer) = self.copy_selection_bytes() {
            self.copy_buffer(prefix, buffer, set_paste, set_clipboard)
        }
    }

    pub(super) fn copy_append_selection(&mut self) {
        let Some(buffer) = self.copy_selection_bytes() else {
            return;
        };
        let core = self
            .mode
            .core();
        let set_clipboard = option_number(core, OptionOwner::Global, b"set-clipboard");
        if set_clipboard != 0 {
            self.write_pane(|_, writer| {
                // The clipboard API narrows the paste buffer length to u32 like C.
                let clipboard_length = buffer.len() as u32;
                writer.set_selection(b"\0", &buffer[..clipboard_length as usize]);
            });
            Events::new(core).fire(Notification::PaneSetClipboard(NotificationData::for_pane_key(
                core,
                self.mode
                    .pane_key(),
            )));
        }
        let top = paste_get_top(core);
        let (combined, name) = match &top {
            Some(previous) => {
                let mut combined = Vec::with_capacity(
                    previous
                        .data()
                        .len()
                        + buffer.len(),
                );
                combined.extend_from_slice(previous.data());
                combined.extend_from_slice(&buffer);
                (
                    combined,
                    Some(
                        previous
                            .name()
                            .as_ref(),
                    ),
                )
            }
            None => (buffer, None),
        };
        let _ = paste_set_bytes(core, combined, name);
    }

    pub(super) fn copy_pipe_bytes(
        &mut self,
        session: Option<SessionKey>,
        command: Option<&BStr>,
    ) -> Option<Vec<u8>> {
        let buffer = self.copy_selection_bytes();
        job::CopyJobStart::schedule(self.mode, session, command, buffer.as_deref());
        buffer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::window::PaneFlags;
    use crate::terminal::input::test_support::PaneFixture;

    mod redraw {
        use super::*;

        const GOLDEN_COPY_REDRAW: &[u8] = b"S1;C1;1;ZF0;                    C1;16;Z[0/0]";

        /// Given copy-dependent styles, when redrawing the position line, then formatting can read mode state.
        #[test]
        fn redraw_formats_read_mode_state() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let pane = fixture.pane();
            let mut arguments = Args::default();
            assert!(
                core.modes()
                    .set_pane(pane, Some(pane), &WINDOW_COPY_MODE, None, None, Some(&mut arguments))
            );
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane)
                    .unwrap();
                pane.options_mut()
                    .set_string(b"window-style", b"fg=#{copy_cursor_x}", false);
                pane.remove_flags(PaneFlags::REDRAW);
                pane.insert_flags(PaneFlags::STYLECHANGED);
                for key in registry.client_keys() {
                    registry
                        .client_mut(key)
                        .unwrap()
                        .apply_flags(
                            crate::app::server_client::ClientFlags::empty(),
                            crate::app::server_client::ClientFlags::ALL_REDRAW,
                        );
                }
            });

            // When
            window_copy_with_current_mode(core, pane, |context| window_copy_redraw_lines_ctx(context, 0, 1))
                .expect("copy mode remains live");

            // Then
            assert_eq!(fixture.tty_bytes(0), GOLDEN_COPY_REDRAW, "copy redraw TTY changed");
            core.modes()
                .reset_pane(pane);
        }
    }
}
