use bstr::{BStr, BString};
use soma_buffer::paste_store::{BufferMutation, BufferNotice};
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::command_pins::CommandPins;
use soma_command::queue::executor::CommandResult;
use soma_command::queue::task_cx::TaskCx;
use soma_config::option_choices::ModeKeys;
use soma_config::options::option_owner::OptionOwner;
use soma_emulator::pane_screens;
use soma_error::error;
use soma_events::payload::notification::Notification;
use soma_events::payload::notification_data::NotificationData;
use soma_id::model_key::SessionKey;
use soma_job::job::{JobFlags, JobNotifications};
use soma_key::mouse::MouseEvent;
use soma_mux::mux_effects as soma_mux_mux_effects;
use soma_mux::window::panes::Panes;
use soma_server::job_launch::JobSpec;
use soma_server::server_io::ServerIo;
use soma_server::{event_dispatch, mux_effects, pane_mode};
use soma_text::strtonum;
use soma_ui::mode::copy::copy_cursor::{CopyCursorMove, CopyMotion, window_copy_update_cursor_ctx};
use soma_ui::mode::copy::copy_jump::CopyJump;
use soma_ui::mode::copy::copy_render_state::{window_copy_redraw_lines_ctx, window_copy_redraw_screen_ctx};
use soma_ui::mode::copy::copy_search::window_copy_search_marks_ctx;
use soma_ui::mode::copy::copy_selection::window_copy_clear_selection_ctx;
use soma_ui::mode::copy::copy_view::{ScrollbarDrag, write_pane};
use soma_ui::mode::copy::mode::window_copy_mode_is_current;
use soma_ui::mode::mode_ctx::ModeCtx;
use soma_ui::ui_timer::UiTimer;

use super::commands::{CopyCommandAction, window_copy_dispatch};
use super::copy_command_context::CopyCommandContext;
use super::copy_cursor::{
    window_copy_cursor_end_of_line, window_copy_cursor_start_of_line, window_copy_cursor_vertical,
    window_copy_scroll_to_ctx,
};
use super::copy_mode_state::CopyModeState;
use super::copy_selection as selection;
use super::copy_selection::{
    window_copy_start_selection_ctx, window_copy_update_selection_ctx, window_copy_update_selection_view_ctx,
};
use super::interaction::{CopyCursorDrag, CopySelectionUnit};
use super::mode::window_copy_arm_deadline_ctx;

/// Short-lived orchestration over a live copy/view mode, borrowing rather than owning its context.
/// State borrows end before redraw, jobs or pane writes, which can reenter mode callbacks.
pub(super) struct CopyCtx<'a, 'c> {
    command: CommandBorrow<'a>,
    mode: &'a mut ModeCtx<'c>,
}

impl<'a, 'c> CopyCtx<'a, 'c> {
    /// Borrow the active copy/view callback context for one sequence of mode operations.
    pub(super) fn new(command: CommandBorrow<'a>, mode: &'a mut ModeCtx<'c>) -> Self {
        Self {
            command,
            mode,
        }
    }

    /// Resolves mouse coordinates in the target copy mode before moving its cursor.
    /// Ignore missing targets or unusable coordinates and remove the line-number gutter offset.
    /// Port of `window_copy_move_mouse()`.
    pub(super) fn move_mouse(&mut self, mouse: &MouseEvent) {
        let command = self.command;
        let mux = command.mux();
        let target = mux.with_registry(|registry| {
            registry
                .targets()
                .mouse_pane_target(mouse)
        });
        let Some((pane, _, _)) = target else {
            return;
        };
        let target = mux.with_registry(|registry| {
            let pane = registry.pane(pane)?;
            Some((selection::mouse_target_mode(command, pane.model_key())?, pane.mouse_position(mouse, false)?))
        });
        let Some((mode_id, (column, row))) = target else { return };
        window_copy_dispatch(command, mode_id, |context| {
            let state = context.state::<CopyModeState>();
            let column = {
                let data = state.borrow();
                let backing = data.backing();
                data.cursor_unoffset(
                    backing.grid(),
                    context
                        .input()
                        .options(context.window_owner()),
                    column,
                    data.screen()
                        .grid()
                        .width(),
                )
            };
            window_copy_update_cursor_ctx(context, column, row);
        });
    }

    /// Read the active window's key convention for Vi/Emacs endpoint rules.
    fn mode_keys(&self) -> ModeKeys {
        ModeKeys::from(
            self.mode
                .input()
                .options(
                    self.mode
                        .window_owner(),
                )
                .number(b"mode-keys"),
        )
    }

    /// Compute a motion under Vi/Emacs endpoint rules, then apply its scroll and selection updates.
    /// `no_reset` preserves word/line anchors during selection synchronization.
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

    /// Apply a backing-derived movement plan: scroll first, move the cursor, then synchronize selection.
    /// Redraw the planned rows only for a visible selection; `no_reset` preserves unit anchors.
    /// Port of `window_copy_acquire_cursor_up()` and `window_copy_acquire_cursor_down()`.
    pub(super) fn copy_acquire_cursor(&mut self, movement: CopyCursorMove, no_reset: bool) {
        /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
        for _ in 0..movement.scroll_count {
            window_copy_cursor_vertical(self.command, self.mode, movement.upward, true);
        }
        window_copy_update_cursor_ctx(self.mode, movement.column, movement.row);
        if window_copy_update_selection_ctx(self.mode, true, no_reset) {
            window_copy_redraw_lines_ctx(self.mode, movement.redraw_start, movement.redraw_count);
        }
    }

    /// Move to oldest history or live output, swapping a line-selection endpoint when needed.
    /// Rescan existing non-timed-out highlights, synchronize selection, and show the scrollbar if offset changed.
    /// Port of the movement in `window_copy_cmd_history_top()` and `window_copy_cmd_history_bottom()`.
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
            let command = self.command;
            let mut fx = soma_mux_mux_effects::MuxEffects::new();
            Panes::new(command.mux()).show_scrollbar(
                self.mode
                    .pane_key(),
                true,
                &mut fx,
            );
            mux_effects::flush(command.server(), &mut fx);
        }
    }

    /// Find the next/previous paragraph boundary in backing coordinates and scroll to it.
    /// Release the grid/state borrow before scrolling. Port of `window_copy_next_paragraph()` and its previous counterpart.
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
        window_copy_scroll_to_ctx(self.command, self.mode, column, row, 0);
    }

    /// Parse a line value in `-1..=i32::MAX`, update the viewport, synchronize selection and repaint.
    /// Invalid numbers are ignored; configured line numbering selects absolute or history-offset interpretation.
    /// Port of `window_copy_goto_line()`.
    pub(super) fn copy_goto_line(&mut self, text: &BStr) {
        let Ok(line) = strtonum::strtonum(text, -1, i32::MAX.into()) else {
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
                    .input()
                    .options(
                        self.mode
                            .window_owner(),
                    ),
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

    /// Move to the next/previous prompt or output-start flag, updating selection and repainting only on success.
    /// Missing flags leave the view unchanged. Port of `window_copy_cursor_prompt()`.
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

    /// Switch the active selection endpoint, adjusting cursor and view, then synchronize without resetting anchors.
    /// Without a selection nothing changes. Port of `window_copy_other_end()`.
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

    /// Set rectangular selection, clamp its cursor under Vi/Emacs rules, synchronize and repaint.
    /// Port of `window_copy_rectangle_set()`.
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

    /// Start dragging at pane-local mouse coordinates after removing the line-number gutter.
    /// Continue a word/line selection or choose a character endpoint/new selection, then repaint.
    /// Mode-state borrows end before cursor output. Port of the mode portion of `window_copy_start_drag()`.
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
                    .input()
                    .options(owner),
                mouse_x,
                mouse_y,
            );
            let column = data.cursor_unoffset(
                grid,
                self.mode
                    .input()
                    .options(owner),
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

    /// Move a dragging cursor, synchronize and redraw selection, then arm repeated scrolling at a view edge.
    /// Mouse coordinates are pane-local; gutter removal precedes movement. Port of the mode portion of `window_copy_drag_update()`.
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
                    .input()
                    .options(owner),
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
            window_copy_arm_deadline_ctx(self.mode, UiTimer::CopyDrag);
            window_copy_cursor_vertical(self.command, self.mode, upward, true);
        }
    }

    /// Scroll a full/half page and preserve end-of-line positioning before deciding whether to exit.
    /// Return `true` for downward scroll-exit at live output without a selection; the caller cancels the mode.
    /// Otherwise rescan highlights, update selection, show scrollbar and repaint. Port of `window_copy_pageup1()` and `window_copy_pagedown1()`.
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
            window_copy_cursor_end_of_line(self.command, self.mode);
        }
        if exit_mode {
            return true;
        }
        if let Some(search_regex) = search_regex {
            window_copy_search_marks_ctx(self.mode, None, search_regex, true);
        }
        window_copy_update_selection_ctx(self.mode, true, false);
        let command = self.command;
        let mut fx = soma_mux_mux_effects::MuxEffects::new();
        Panes::new(command.mux()).show_scrollbar(
            self.mode
                .pane_key(),
            true,
            &mut fx,
        );
        mux_effects::flush(command.server(), &mut fx);
        window_copy_redraw_screen_ctx(self.mode);
        false
    }

    /// Convert a scrollbar drag into history offset using its grab position and TTY row offset.
    /// Reset the mode on scroll-exit at live output without selection; otherwise rescan, reproject selection and repaint.
    /// No state borrow spans reset or drawing. Port of `window_copy_scroll1()`.
    pub(super) fn copy_scrollbar(
        &mut self,
        slider_mouse_position: i32,
        mouse_y: u32,
        tty_y_offset: u32,
        scroll_exit: bool,
    ) {
        let command = self.command;
        // Step 1: snapshot pane geometry before converting the terminal mouse row into a history delta.
        let drag = self.scrollbar_drag(slider_mouse_position);
        let state = self
            .mode
            .state::<CopyModeState>();
        let (offset, size) = state
            .borrow()
            .current_offset();
        let delta = drag.scroll_delta((offset, size), mouse_y, tty_y_offset);
        // Step 2: move the viewport, then correct a retained end-of-line cursor before testing scroll-exit.
        let end_of_line = {
            let mut data = state.borrow_mut();
            data.scrollbar_scroll(delta)
        };
        if end_of_line {
            window_copy_cursor_end_of_line(self.command, self.mode)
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
            pane_mode::reset_pane(
                command.server(),
                self.mode
                    .pane_key(),
            );
            return;
        }
        // Step 3: rescan and reproject the retained selection before showing and repainting the scrollbar.
        if let Some(search_regex) = search_regex {
            window_copy_search_marks_ctx(self.mode, None, search_regex, true);
        }
        window_copy_update_selection_view_ctx(self.mode, true, false);
        let mut fx = soma_mux_mux_effects::MuxEffects::new();
        Panes::new(command.mux()).show_scrollbar(
            self.mode
                .pane_key(),
            true,
            &mut fx,
        );
        mux_effects::flush(command.server(), &mut fx);
        window_copy_redraw_screen_ctx(self.mode);
    }

    /// Captures track, slider and grab geometry without retaining a pane/registry borrow.
    /// Geometry phase of `window_copy_scroll1()`; absent UI slider state retains the existing zero height.
    ///
    /// # Panics
    /// The active scrollbar mode's pane must remain registered.
    fn scrollbar_drag(&self, slider_mouse_position: i32) -> ScrollbarDrag {
        let command = self.command;
        let pane = self
            .mode
            .pane_key();
        let slider_height = command
            .ui()
            .with_pane_ui(pane, |ui| {
                ui.scrollbar_slider()
                    .1
            })
            .unwrap_or(0);
        command
            .mux()
            .with_registry(|registry| {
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
                    slider_height,
                    grab_position: slider_mouse_position,
                }
            })
    }

    /// Apply the saved character target's jump, including the Emacs backward-to endpoint rule.
    /// A missing match leaves state unchanged; a hit uses the cursor acquisition sequence.
    /// Port of the `window_copy_cursor_jump()` family.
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

    /// Decode argument zero as a jump character, remember its direction and apply the command repeat count.
    /// Requires a parsed one-argument jump; an undecodable target is ignored.
    /// Port of the `window_copy_cmd_jump_forward()` family.
    pub(super) fn copy_start_jump(&mut self, command: &CopyCommandContext<'_>, jump: CopyJump) {
        let repeat_count = self
            .mode
            .prefix();
        let arguments = command.wargs();
        let text = arguments
            .string(0)
            .expect("jump has one argument");
        let Some(character) = CopyJump::character(
            self.mode
                .input()
                .widths(),
            text,
        ) else {
            return;
        };
        {
            let mut data = command
                .state()
                .borrow_mut();
            data.jump_mut()
                .start(jump, character);
        }
        for _ in 0..repeat_count {
            // SAFETY: this command has initialized the jump target and the mode is active.
            self.copy_jump(jump);
        }
    }

    /// Repeat a saved character jump, optionally reversed, for the current command prefix.
    /// No saved jump is a no-op. Port of `window_copy_cmd_jump_again()` and `window_copy_cmd_jump_reverse()`.
    pub(super) fn copy_repeat_jump(&mut self, command: &CopyCommandContext<'_>, reverse: bool) {
        let repeat_count = self
            .mode
            .prefix();
        let jump = {
            let data = command
                .state()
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

    /// Exchange cursor and saved mark, then synchronize selection without rectangle redraw and repaint.
    /// Port of `window_copy_jump_to_mark()`.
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

    /// Repaint rows between old and current cursor; word updates request a full repaint separately.
    /// Compute the range before output to release state borrows. Port of `window_copy_redraw_selection()`.
    pub(super) fn copy_redraw_selection(&mut self, old_y: u32) {
        let state = self
            .mode
            .state::<CopyModeState>();
        let (start, count) = {
            let data = state.borrow();
            data.selection_redraw_rows(old_y)
        };
        window_copy_redraw_lines_ctx(self.mode, start, count);
    }

    /// Temporarily select repeated lines or their suffix, copy/pipe them, then clear and restore the cursor/view.
    /// Output formats expand first; a session-backed cancel request returns `Cancel` without restoring.
    /// Reentrant mode replacement skips restoration; normal completion requests `Redraw`.
    /// Port of `window_copy_do_copy_line()` and `window_copy_do_copy_end_of_line()`.
    pub(super) fn copy_line_output(
        &mut self,
        command_state: &CopyCommandContext<'_>,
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
                .state()
                .borrow_mut();
            if from_line_start {
                data.selection_mut()
                    .mode_mut()
                    .unit = CopySelectionUnit::Char
            }
            (data.position(), data.history_offset())
        };
        if from_line_start {
            window_copy_cursor_start_of_line(self.command, self.mode)
        }
        window_copy_start_selection_ctx(self.mode);
        for _ in 1..repeat {
            window_copy_cursor_vertical(self.command, self.mode, false, false)
        }
        window_copy_cursor_end_of_line(self.command, self.mode);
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
            .state()
            .borrow_mut();
        data.cursor_mut()
            .restore_view(saved_cursor.0, saved_cursor.1);
        CopyCommandAction::Redraw
    }

    /// Extract owned selection bytes under current key rules, falling back to a search match at the cursor.
    /// Return `None` when neither yields bytes; a selected newline stripped by Emacs can yield an empty buffer.
    /// Port of `window_copy_get_selection()`; the backing borrow ends before any output.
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

    /// Deliver owned bytes to requested destinations, honoring the global clipboard setting.
    /// Clipboard output and its notification precede paste storage; preserve a gutter-related redraw flag across output.
    /// Pane writes/notifications may reenter. Port of `window_copy_copy_buffer()`.
    pub(super) fn copy_buffer(
        &mut self,
        prefix: Option<&BStr>,
        buffer: Vec<u8>,
        set_paste: bool,
        set_clipboard: bool,
    ) {
        let command = self.command;
        let mux = command.mux();
        let formats = command.formats();
        let clipboard_enabled = formats
            .options(OptionOwner::Global)
            .number(b"set-clipboard")
            != 0;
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
                    .line_numbers_active(formats.options(owner))
            };
            let redraw = mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(
                        self.mode
                            .pane_key(),
                    )
                    .expect("mode pane disappeared during copy");
                if line_numbers_active
                    && mux
                        .screens()
                        .pane_redraw_pending(pane.model_key())
                {
                    mux.screens()
                        .remove_flags(pane.model_key(), pane_screens::ScreenFlags::REDRAW);
                    pane_screens::ScreenFlags::REDRAW
                } else {
                    pane_screens::ScreenFlags::empty()
                }
            });
            write_pane(self.mode, |_, writer| {
                // The clipboard API narrows the paste buffer length to u32 like C.
                let clipboard_length = buffer.len() as u32;
                writer.set_selection(b"\0", &buffer[..clipboard_length as usize]);
            });
            mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(
                        self.mode
                            .pane_key(),
                    )
                    .expect("mode pane disappeared during copy");
                mux.screens()
                    .insert_flags(pane.model_key(), redraw);
            });
            event_dispatch::fire(
                command.server(),
                Notification::PaneSetClipboard(NotificationData::for_pane_key(
                    mux,
                    self.mode
                        .pane_key(),
                )),
            );
        }
        if set_paste && !buffer.is_empty() {
            let limit = formats
                .options(OptionOwner::Global)
                .number(b"buffer-limit") as u32;
            let mutation = formats
                .buffers()
                .prepare_add(limit, prefix.map(|prefix| prefix.as_ref()), buffer);
            commit_paste_buffer(command, mutation).expect("automatic insertion cannot fail");
        }
    }

    /// Queue the selection for a pipe job before delivering present bytes to paste/clipboard destinations.
    /// An absent selection does not start a pipe job. Port of `window_copy_copy_pipe()`.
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

    /// Deliver a present selection/search match to requested destinations; absent bytes are a no-op.
    /// Does not clear the selection. Port of `window_copy_copy_selection()`.
    pub(super) fn copy_selection(&mut self, prefix: Option<&BStr>, set_paste: bool, set_clipboard: bool) {
        if let Some(buffer) = self.copy_selection_bytes() {
            self.copy_buffer(prefix, buffer, set_paste, set_clipboard)
        }
    }

    /// Send present selection bytes to the enabled clipboard, then append them to the top paste buffer.
    /// Preserve the existing buffer name or create a new unnamed buffer; absent bytes do nothing.
    /// Clipboard notification precedes paste replacement. Port of `window_copy_append_selection()`.
    pub(super) fn copy_append_selection(&mut self) {
        let Some(buffer) = self.copy_selection_bytes() else {
            return;
        };
        let command = self.command;
        let formats = command.formats();
        let set_clipboard = formats
            .options(OptionOwner::Global)
            .number(b"set-clipboard");
        if set_clipboard != 0 {
            write_pane(self.mode, |_, writer| {
                // The clipboard API narrows the paste buffer length to u32 like C.
                let clipboard_length = buffer.len() as u32;
                writer.set_selection(b"\0", &buffer[..clipboard_length as usize]);
            });
            event_dispatch::fire(
                command.server(),
                Notification::PaneSetClipboard(NotificationData::for_pane_key(
                    command.mux(),
                    self.mode
                        .pane_key(),
                )),
            );
        }
        let top = formats
            .buffers()
            .get_top();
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
        let limit = if name.is_none() && !combined.is_empty() {
            formats
                .options(OptionOwner::Global)
                .number(b"buffer-limit") as u32
        } else {
            0
        };
        if let Ok(mutation) = formats
            .buffers()
            .prepare_set(limit, formats.widths(), combined, name)
        {
            let _ = commit_paste_buffer(command, mutation);
        }
    }

    /// Snapshot selection bytes and queue an owned pipe payload, returning the snapshot for additional destinations.
    /// Absent bytes do not start a job; present bytes use the global default command when needed.
    /// Port of `window_copy_pipe()`.
    pub(super) fn copy_pipe_bytes(
        &mut self,
        session: Option<SessionKey>,
        command: Option<&BStr>,
    ) -> Option<Vec<u8>> {
        let buffer = self.copy_selection_bytes();
        if let Some(buffer) = &buffer {
            self.pipe_buffer(session, command, buffer);
        }
        buffer
    }

    /// Reads the default command only when needed and copies bytes before synchronous queue admission.
    /// Empty effective commands are ignored. Scheduling portion of `window_copy_pipe_buffer()`.
    pub(super) fn pipe_buffer(
        &mut self,
        session: Option<SessionKey>,
        shell_command: Option<&BStr>,
        buffer: &[u8],
    ) {
        let command = self.command;
        let shell_command = match shell_command {
            Some(shell_command) if !shell_command.is_empty() => BString::from(shell_command),
            _ => command
                .formats()
                .options(OptionOwner::Global)
                .string(b"copy-command"),
        };
        if shell_command.is_empty() {
            return;
        }
        let bytes = buffer.to_vec();
        queue_copy_job(command, session, shell_command, bytes);
    }
}

/// Pins the copy-job context before appending its delayed start to the global queue.
fn queue_copy_job(
    command: CommandBorrow<'_>,
    session: Option<SessionKey>,
    shell_command: BString,
    bytes: Vec<u8>,
) {
    let request = CopyPipeJob {
        pins: CommandPins::retain(command, None, session, b"copy job"),
        session,
        shell_command,
        bytes,
    };

    command
        .command_state()
        .tasks()
        .append(command, None, b"window_copy_job_start", |cx, _| Box::pin(request.run(cx)));
}

/// Owns the copy payload and admission-time session pin only until queued startup, not job completion.
struct CopyPipeJob {
    pins: CommandPins,
    session: Option<SessionKey>,
    shell_command: BString,
    bytes: Vec<u8>,
}

impl CopyPipeJob {
    /// Executes startup in one state step only after the queue reaches this task.
    async fn run(self, cx: TaskCx) -> CommandResult {
        cx.step(move |command, io| self.start(command, io))
            .await;

        Ok(())
    }

    /// Copy-pipe deliberately ignores launch failure; either outcome drops its retained inputs.
    fn start(self, command: CommandBorrow<'_>, io: &mut ServerIo<'_>) {
        let job = io.run_job(
            command.server(),
            JobSpec {
                session: self.session,
                flags: JobFlags::NOWAIT,
                ..JobSpec::new(&self.shell_command)
            },
            JobNotifications::default(),
        );

        if let Some(job) = job {
            io.with_jobs(|jobs| jobs.write(job, &self.bytes));
        }

        drop(self.pins);
    }
}

/// Commits copy-mode storage in phases so deletion observers still see the expected old buffer.
fn commit_paste_buffer(command: CommandBorrow<'_>, mutation: BufferMutation) -> error::Result<()> {
    let buffers = command
        .formats()
        .buffers();
    for (name, order) in mutation.deletions() {
        if let Some((deletion, notice)) = buffers.prepare_free(name, *order) {
            fire_paste_notice(command, notice);
            buffers.commit_free(deletion);
        }
    }
    for notice in buffers.commit(mutation)? {
        fire_paste_notice(command, notice);
    }
    Ok(())
}

/// Delivers the existing paste event synchronously, outside the buffer store borrow.
fn fire_paste_notice(command: CommandBorrow<'_>, notice: BufferNotice) {
    let (name, changed) = match notice {
        BufferNotice::Changed(name) => (name, true),
        BufferNotice::Deleted(name) => (name, false),
    };
    let mut payload = NotificationData::new();
    payload.set(b"paste_buffer", &name);
    let notification = if changed {
        Notification::PasteBufferChanged(payload)
    } else {
        Notification::PasteBufferDeleted(payload)
    };
    event_dispatch::fire(command.server(), notification);
}

#[cfg(test)]
mod tests {
    use soma_language::args::Args;
    use soma_ui::mode::copy::mode::{WINDOW_COPY_MODE, window_copy_with_current_mode};

    use super::*;
    use crate::test_fixtures::root::PaneFixture;

    mod jobs {
        use std::rc::Rc;

        use soma_command::queue::cmd_ctx::CmdCtx;
        use soma_command::queue::executor::{CmdResult, Executor};
        use soma_command::queue::queues::cmdq_next;
        use soma_job::job_registry;
        use soma_language::command::Command;
        use soma_language::command_id::CommandId;
        use soma_mux::deferred_free::DeferredFree;
        use soma_mux::session::sessions::Sessions;
        use soma_queue::queue_owner::QueueOwner;
        use soma_queue::queue_state::QueueState;
        use soma_test_harness::local_runtime;

        use super::*;
        use crate::test_fixtures;
        use crate::test_fixtures::{CommandFixture, IoFixture, mock};

        /// The command ahead of copy startup must observe no already-started job.
        fn observe_head(id: CommandId, command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
            if id == CommandId::WaitFor {
                assert!(
                    context
                        .io()
                        .with_jobs(|jobs| jobs.is_empty())
                );
            }

            mock::command(id, command, context)
        }

        static EXECUTOR: Executor = Executor::new(observe_head, mock::continuation, mock::prompt_input);

        /// Dropping the fixture's pin exposes exactly when the queued copy job returns its own pin.
        fn exercise_start(with_session: bool, reject_start: bool) {
            local_runtime::run_local(|| async {
                let owner = Rc::new(CommandFixture::with_executor(&EXECUTOR));
                let core = Rc::clone(&owner);
                let root = Rc::downgrade(&core);
                test_fixtures::initialize_options(core.mux_borrow());
                let session = test_fixtures::indexed_session(core.mux_borrow(), b"copy", 0, 0);
                let sessions = Sessions::new(core.mux_borrow());
                let mut driver = IoFixture::start(owner).unwrap();
                let command = core.command_borrow();
                let clients = command.clients();
                let trace = Rc::new(QueueState::default());
                let head = test_fixtures::waiting_command(command, None);
                clients
                    .admission()
                    .append(None, test_fixtures::tracing_command(clients, Rc::clone(&trace), "head"));

                queue_copy_job(
                    core.command_borrow(),
                    with_session.then_some(session),
                    BString::from(b"/bin/cat"),
                    b"copy\0\xff\n".to_vec(),
                );

                assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 1);
                assert!(
                    test_fixtures::queue_trace(&trace).is_empty(),
                    "earlier waiting items block the copy task"
                );
                // Remove only the fixture pin: a copy owner must keep the session alive until start.
                sessions.unpin(session, b"fixture");
                let mut cutoff = core.deferred_free_turn_cutoff(64);
                assert_eq!(
                    core.pop_deferred_free(&mut cutoff),
                    (!with_session).then_some(DeferredFree::Session(session))
                );
                assert_eq!(core.pop_deferred_free(&mut cutoff), None);
                assert!(
                    driver
                        .io_context()
                        .with_jobs(|jobs| jobs.is_empty()),
                    "copy job started before its queue callback"
                );
                if reject_start {
                    driver
                        .io_context()
                        .with_jobs(job_registry::job_kill_all);
                }

                assert!(
                    !head
                        .release
                        .is_abandoned()
                );
                head.release
                    .complete(());
                assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 3);
                assert_eq!(test_fixtures::queue_trace(&trace), ["head"]);
                if with_session {
                    assert!(
                        sessions
                            .take_reclaimable_session(session)
                            .is_none()
                    );
                }
                command
                    .command_state()
                    .apply_releases(command);

                let mut cutoff = core.deferred_free_turn_cutoff(64);
                assert_eq!(
                    core.pop_deferred_free(&mut cutoff),
                    with_session.then_some(DeferredFree::Session(session))
                );
                assert_eq!(core.pop_deferred_free(&mut cutoff), None);
                assert!(
                    sessions
                        .take_reclaimable_session(session)
                        .is_some()
                );
                {
                    driver
                        .io_context()
                        .with_jobs(|jobs| {
                            assert_eq!(
                                jobs.ids()
                                    .len(),
                                usize::from(!reject_start)
                            );
                            assert_eq!(job_registry::job_still_running(jobs), 0, "copy job lost NOWAIT");
                        });
                }
                // No await has driven transport/reaping: releasing the pin precedes job completion.
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                driver
                    .io_context()
                    .with_jobs(job_registry::job_kill_all);
                driver
                    .finish_jobs()
                    .await;
                driver
                    .shutdown()
                    .await
                    .unwrap();
                drop(driver);
                drop(core);
                assert!(
                    root.upgrade()
                        .is_none()
                );
            })
            .unwrap();
        }

        #[test]
        fn successful_start_releases_the_pin_before_job_completion() {
            test_fixtures::in_job_sandbox(
                "mode::copy::copy_ctx::tests::jobs::successful_start_releases_the_pin_before_job_completion",
                || exercise_start(/* with_session */ true, /* reject_start */ false),
            );
        }

        #[test]
        fn rejected_start_releases_the_pin_and_completes_the_callback() {
            test_fixtures::in_job_sandbox(
                "mode::copy::copy_ctx::tests::jobs::rejected_start_releases_the_pin_and_completes_the_callback",
                || exercise_start(/* with_session */ true, /* reject_start */ true),
            );
        }

        #[test]
        fn sessionless_starts_never_pin_an_unrelated_session() {
            test_fixtures::in_job_sandbox(
                "mode::copy::copy_ctx::tests::jobs::sessionless_starts_never_pin_an_unrelated_session",
                || exercise_start(/* with_session */ false, /* reject_start */ false),
            );
        }

        #[test]
        fn sessionless_rejected_starts_never_pin_an_unrelated_session() {
            test_fixtures::in_job_sandbox(
                "mode::copy::copy_ctx::tests::jobs::sessionless_rejected_starts_never_pin_an_unrelated_session",
                || exercise_start(/* with_session */ false, /* reject_start */ true),
            );
        }

        #[test]
        fn a_detached_copy_item_does_not_keep_its_root_or_touch_a_replacement_session() {
            let core = test_fixtures::shared_core();
            let root = Rc::downgrade(&core);
            let command = core.command_borrow();
            let session = test_fixtures::indexed_session(command.mux(), b"copy-cancel", 0, 0);
            let sessions = Sessions::new(command.mux());

            queue_copy_job(command, Some(session), BString::from(b"cat"), b"bytes\0\xff".to_vec());
            sessions.unpin(session, b"fixture");
            assert!(
                sessions
                    .take_reclaimable_session(session)
                    .is_none()
            );
            assert_eq!(root.strong_count(), 1, "the task must not retain a role root");

            let queue = command
                .clients()
                .queue();
            let item = queue
                .with_queue(QueueOwner::Global, |queue| {
                    queue
                        .items()
                        .front()
                        .copied()
                })
                .unwrap();
            queue.with_queue(QueueOwner::Global, |queue| queue.remove(item));
            let removed = queue.remove_item(item);
            drop(core);

            assert!(
                root.upgrade()
                    .is_none(),
                "a removed item and its task must not retain the root"
            );

            let replacement = test_fixtures::shared_core();
            let session = test_fixtures::indexed_session(replacement.mux_borrow(), b"replacement", 0, 0);
            drop(removed);
            replacement
                .command_borrow()
                .command_state()
                .apply_releases(replacement.command_borrow());

            let sessions = Sessions::new(replacement.mux_borrow());
            assert!(
                sessions
                    .take_reclaimable_session(session)
                    .is_none()
            );
            sessions.unpin(session, b"fixture");
            assert!(
                sessions
                    .take_reclaimable_session(session)
                    .is_some()
            );
        }
    }

    mod redraw {
        use soma_client::client_flags::ClientFlags;

        use super::*;

        const GOLDEN_COPY_REDRAW: &[u8] = b"S1;C1;1;ZF0;                    C1;16;Z[0/0]";

        /// Given copy-dependent styles, when redrawing the position line, then formatting can read mode state.
        #[test]
        fn redraw_formats_read_mode_state() {
            use soma_emulator::pane_screens;
            use soma_runtime::runtime_startup;
            use soma_server::pane_mode;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let pane = fixture.pane();
            let mut arguments = Args::default();
            assert!(crate::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                Some(pane),
                &WINDOW_COPY_MODE,
                None,
                None,
                Some(&mut arguments)
            ));
            let screens = core
                .mux_borrow()
                .screens();
            core.client_borrow()
                .with_registry_and_clients_mut(|models, clients| {
                    let pane = models
                        .pane_mut(pane)
                        .unwrap();
                    pane.options_mut()
                        .set_string(b"window-style", b"fg=#{copy_cursor_x}", false);
                    screens.remove_flags(pane.model_key(), pane_screens::ScreenFlags::REDRAW);
                    screens.mark_style_changed(pane.model_key(), false);
                    for key in clients.client_keys() {
                        clients
                            .client_mut(key)
                            .unwrap()
                            .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW);
                    }
                });

            // When
            window_copy_with_current_mode(core.ui_borrow(), pane, |context| {
                window_copy_redraw_lines_ctx(context, 0, 1)
            })
            .expect("copy mode remains live");

            // Then
            assert_eq!(fixture.tty_bytes(0), GOLDEN_COPY_REDRAW, "copy redraw TTY changed");
            pane_mode::reset_pane(core.server_borrow(), pane);
        }
    }
}
