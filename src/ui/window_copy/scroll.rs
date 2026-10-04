use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ScrollbarDrag {
    pub(super) height: u32,
    pub(super) top: u32,
    pub(super) slider_height: u32,
    pub(super) grab_position: i32,
}

impl ScrollbarDrag {
    pub(super) fn scroll_delta(self, offset: (u32, u32), mouse_y: u32, tty_y_offset: u32) -> i32 {
        // Terminal mouse rows can exceed the client height; adding the tty view offset can wrap.
        let window_y = mouse_y.wrapping_add(tty_y_offset);
        let grab_position = self.grab_position as u32;
        let slider_y = if window_y <= self.top + grab_position {
            0
        } else if window_y - grab_position > self.top + self.height - self.slider_height {
            self.height - self.slider_height
        } else {
            window_y - self.top - grab_position
        };
        let new_offset = (slider_y as f32 * ((offset.1 + self.height) as f32 / self.height as f32)) as u32;
        // A downward slider move makes the unsigned difference encode a negative signed delta.
        offset
            .0
            .wrapping_sub(new_offset) as i32
    }
}

impl CopyModeState {
    fn scroll_requires_line_end(&self, grid: &Grid) -> bool {
        if self
            .screen()
            .selection()
            .is_some()
            && self
                .selection()
                .mode()
                .rectangle
        {
            return false;
        }
        let line_length = grid.line_length(
            self.visible_row(
                grid,
                self.position()
                    .y,
            ),
        );
        self.position()
            .x
            >= self
                .cursor()
                .desired_column()
                .1
            && self
                .position()
                .x
                != line_length
            || self
                .position()
                .x
                > line_length
    }

    pub(super) fn scrollbar_scroll(&mut self, delta: i32) -> bool {
        self.restore_scroll_column();
        let (history_size, height) = {
            let grid = self
                .backing()
                .grid();
            (grid.history_size(), grid.height())
        };
        let count = delta.unsigned_abs();
        if delta >= 0 {
            if count > history_size - self.history_offset() {
                self.scroll_to_offset(history_size);
                self.cursor_mut()
                    .position_mut()
                    .y = self
                    .position()
                    .y
                    .saturating_sub(count);
            } else {
                self.scroll_to_offset(self.history_offset() + count);
            }
        } else if self.history_offset() < count {
            self.scroll_to_offset(0);
            // A trimmed backing grid can have no visible rows, leaving cy at u32::MAX.
            self.cursor_mut()
                .position_mut()
                .y = if count
                >= height.wrapping_sub(
                    self.position()
                        .y,
                ) {
                height.wrapping_sub(1)
            } else {
                self.position()
                    .y
                    + count
            };
        } else {
            self.scroll_to_offset(self.history_offset() - count);
        }
        self.selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::None;
        self.scroll_requires_line_end(
            self.backing()
                .grid(),
        )
    }

    fn scroll_to_row(&self, grid: &Grid, row: u32) -> Option<(bool, u32)> {
        if self
            .position()
            .y
            > row
        {
            let count = self
                .position()
                .y
                - row;
            (self.history_offset() >= count).then_some((true, count))
        } else if self
            .position()
            .y
            < row
        {
            let count = row
                - self
                    .position()
                    .y;
            (grid.history_size() - self.history_offset() >= count).then_some((false, count))
        } else {
            None
        }
    }

    fn refresh_top(&mut self) -> u32 {
        let history_size = self
            .backing()
            .grid()
            .history_size();
        self.scroll_to_offset(
            self.history_offset()
                .min(history_size),
        );
        history_size - self.history_offset()
    }

    fn restore_after_refresh(&mut self, top: u32, follow: bool, vi_mode: bool) {
        let history_size = self
            .backing()
            .grid()
            .history_size();
        if follow {
            self.cursor_mut()
                .position_mut()
                .y = self
                .screen()
                .grid()
                .height()
                - 1;
            self.cursor_mut()
                .position_mut()
                .x = self.cursor_limit(
                self.backing()
                    .grid(),
                history_size
                    + self
                        .position()
                        .y,
                false,
                vi_mode,
            );
            self.scroll_to_offset(0);
        } else if top <= history_size {
            self.scroll_to_offset(history_size - top);
        } else {
            self.cursor_mut()
                .position_mut()
                .y = 0;
            self.scroll_to_offset(history_size);
        }
    }

    fn refresh_follows_output(&self) -> bool {
        self.history_offset() == 0
            && self
                .position()
                .y
                == self
                    .screen()
                    .grid()
                    .height()
                    - 1
    }

    fn auto_refresh(&self, unseen_changes: bool) -> Option<bool> {
        if unseen_changes
            && self
                .screen()
                .selection()
                .is_none()
            && self
                .selection()
                .mode()
                .dragging
                == CopyCursorDrag::None
        {
            Some(self.refresh_follows_output())
        } else {
            None
        }
    }

    pub(super) fn page_scroll(&mut self, upward: bool, half_page: bool) -> bool {
        self.restore_scroll_column();
        let (history_size, backing_height) = {
            let grid = self
                .backing()
                .grid();
            (grid.history_size(), grid.height())
        };
        let height = self
            .screen()
            .grid()
            .height();
        let count = if height <= 2 {
            1
        } else if half_page {
            height / 2
        } else {
            height - 2
        };
        if upward {
            if count > history_size - self.history_offset() {
                self.scroll_to_offset(history_size);
                self.cursor_mut()
                    .position_mut()
                    .y = self
                    .position()
                    .y
                    .saturating_sub(count);
            } else {
                self.scroll_to_offset(self.history_offset() + count);
            }
        } else if self.history_offset() < count {
            self.scroll_to_offset(0);
            self.cursor_mut()
                .position_mut()
                .y = if self
                .position()
                .y
                + count
                >= backing_height
            {
                // Copy-mode -s can trim every blank visible line from the backing grid.
                backing_height.wrapping_sub(1)
            } else {
                self.position()
                    .y
                    + count
            };
        } else {
            self.scroll_to_offset(self.history_offset() - count);
        }
        self.scroll_requires_line_end(
            self.backing()
                .grid(),
        )
    }

    fn scroll_lines(&mut self, delete_lines: bool, count: u32) -> u32 {
        let grid = self
            .backing()
            .grid();
        let count = if delete_lines {
            count.min(self.history_offset())
        } else {
            if count > grid.history_size() {
                return 0;
            }
            count.min(grid.history_size() - self.history_offset())
        };
        if delete_lines {
            self.scroll_to_offset(self.history_offset() - count);
        } else {
            self.scroll_to_offset(self.history_offset() + count);
        }
        count
    }
}

pub fn window_copy_scroll(
    core: &CoreState,
    pane: PaneKey,
    slider_mouse_position: i32,
    mouse_y: u32,
    tty_y_offset: u32,
    scroll_exit: bool,
) {
    let target = core.with_registry(|registry| {
        let pane = registry
            .pane(pane)
            .expect("scrollbar pane is registered");
        Some((
            pane.current_mode_id()?,
            pane.window_key()
                .expect("scrollbar pane has a window"),
        ))
    });
    let Some((mode_id, window)) = target else { return };
    core.windows()
        .set_active_pane(window, pane, false);
    window_copy_dispatch(core, mode_id, |context| {
        CopyCtx::new(context).copy_scrollbar(slider_mouse_position, mouse_y, tty_y_offset, scroll_exit)
    });
}

pub fn window_copy_pageup(core: &CoreState, pane: PaneKey, half_page: i32) {
    window_copy_with_current_mode(core, pane, |context| {
        CopyCtx::new(context).copy_page(true, half_page != 0, false)
    })
    .expect("copy mode pane has no current mode");
}
pub fn window_copy_pagedown(core: &CoreState, pane: PaneKey, half_page: i32, scroll_exit: i32) {
    let exit_mode = window_copy_with_current_mode(core, pane, |context| {
        CopyCtx::new(context).copy_page(false, half_page != 0, scroll_exit != 0)
    })
    .expect("copy mode pane has no current mode");
    if exit_mode {
        core.modes()
            .reset_pane(pane);
    }
}
pub(super) fn window_copy_cmd_scroll_to(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
    target_row: u32,
) -> CopyCommandAction {
    let scroll = {
        let state = command_state
            .state
            .borrow();
        // SAFETY: the mode owns the backing screen throughout this state borrow.
        let backing = state.backing();
        state.scroll_to_row(backing.grid(), target_row)
    };
    if let Some((delete_lines, count)) = scroll {
        window_copy_scroll_lines(context, delete_lines, count);
        if !window_copy_mode_is_current(context) {
            return CopyCommandAction::Move;
        }
        let mut data = command_state
            .state
            .borrow_mut();
        if delete_lines {
            data.cursor_mut()
                .position_mut()
                .y -= count;
        } else {
            data.cursor_mut()
                .position_mut()
                .y += count;
        }
    }
    window_copy_update_selection_view_ctx(context, false, false);
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_scroll_bottom(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let bottom = {
        let state = command_state
            .state
            .borrow();
        state
            .screen()
            .grid()
            .height()
            - 1
    };
    window_copy_cmd_scroll_to(context, command_state, bottom)
}
pub(super) fn window_copy_cmd_scroll_middle(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let middle = {
        let state = command_state
            .state
            .borrow();
        (state
            .screen()
            .grid()
            .height()
            - 1)
            / 2
    };
    window_copy_cmd_scroll_to(context, command_state, middle)
}
pub(super) fn window_copy_cmd_scroll_to_mouse(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let core = context.core();
    let scroll_exit = command_state
        .wargs
        .flag_count(b'e')
        != 0;
    let (grab_position, tty_y_offset) = core.with_registry(|registry| {
        let client = registry
            .client(
                command_state
                    .client
                    .expect("scrollbar command has a client"),
            )
            .expect("scrollbar client is registered");
        let (_, view) = client
            .tty()
            .window_view();
        (
            client
                .tty()
                .slider_grab(),
            view.origin
                .y,
        )
    });
    let mouse_y = command_state
        .mouse
        .as_ref()
        .expect("scrollbar command has a mouse event")
        .y;
    window_copy_scroll(core, context.pane_key(), grab_position, mouse_y, tty_y_offset, scroll_exit);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_scroll_top(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_scroll_to(context, command_state, 0)
}
pub(super) fn window_copy_cmd_halfpage_down(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        let scroll_exit = command_state
            .state
            .borrow()
            .scroll_exit();
        if CopyCtx::new(context).copy_page(false, true, scroll_exit) {
            return CopyCommandAction::Cancel;
        }
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_halfpage_down_and_cancel(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        if CopyCtx::new(context).copy_page(false, true, true) {
            return CopyCommandAction::Cancel;
        }
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_halfpage_up(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        CopyCtx::new(context).copy_page(true, true, false);
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_page_down(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        let scroll_exit = command_state
            .state
            .borrow()
            .scroll_exit();
        if CopyCtx::new(context).copy_page(false, false, scroll_exit) {
            return CopyCommandAction::Cancel;
        }
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_page_down_and_cancel(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        if CopyCtx::new(context).copy_page(false, false, true) {
            return CopyCommandAction::Cancel;
        }
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_page_up(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        CopyCtx::new(context).copy_page(true, false, false);
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_scroll_exit_on(
    _context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    command_state
        .state
        .borrow_mut()
        .set_scroll_exit(true);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_scroll_exit_off(
    _context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    command_state
        .state
        .borrow_mut()
        .set_scroll_exit(false);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_scroll_exit_toggle(
    _context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut state = command_state
        .state
        .borrow_mut();
    let exit = !state.scroll_exit();
    state.set_scroll_exit(exit);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_scroll_down(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let repeat = context.prefix();
    {
        let state = command_state
            .state
            .borrow();
        if state.history_offset() == 0
            && state.scroll_exit()
            && state
                .screen()
                .selection()
                .is_none()
        {
            return CopyCommandAction::Cancel;
        }
        if state.history_offset() == 0 {
            return CopyCommandAction::Nothing;
        }
    }
    let is_dragging = command_state.is_dragging(context.core());
    if command_state
        .state
        .borrow()
        .screen()
        .selection()
        .is_some()
        && !is_dragging
    {
        {
            let mut state = command_state
                .state
                .borrow_mut();
            state
                .selection_mut()
                .mode_mut()
                .dragging = CopyCursorDrag::None;
            state
                .selection_mut()
                .mode_mut()
                .line = CopyLineSelection::None;
        }
        window_copy_scroll_lines(context, true, repeat);
        return CopyCommandAction::Nothing;
    }
    for _ in 0..repeat {
        window_copy_cursor_vertical(context, false, true);
    }
    let state = command_state
        .state
        .borrow();
    if state.scroll_exit()
        && state.history_offset() == 0
        && state
            .screen()
            .selection()
            .is_none()
    {
        return CopyCommandAction::Cancel;
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_scroll_down_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let repeat = context.prefix();
    let is_dragging = command_state.is_dragging(context.core());
    if command_state
        .state
        .borrow()
        .screen()
        .selection()
        .is_some()
        && !is_dragging
    {
        {
            let mut state = command_state
                .state
                .borrow_mut();
            state
                .selection_mut()
                .mode_mut()
                .dragging = CopyCursorDrag::None;
            state
                .selection_mut()
                .mode_mut()
                .line = CopyLineSelection::None;
        }
        window_copy_scroll_lines(context, true, repeat);
        return CopyCommandAction::Nothing;
    }
    for _ in 0..repeat {
        window_copy_cursor_vertical(context, false, true);
    }
    if command_state
        .state
        .borrow()
        .history_offset()
        == 0
    {
        return CopyCommandAction::Cancel;
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_scroll_up(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let repeat = context.prefix();
    let at_history_top = {
        let state = command_state
            .state
            .borrow();
        let backing = state.backing();
        state.history_offset()
            == backing
                .grid()
                .history_size()
    };
    if at_history_top {
        return CopyCommandAction::Nothing;
    }
    let is_dragging = command_state.is_dragging(context.core());
    if command_state
        .state
        .borrow()
        .screen()
        .selection()
        .is_some()
        && !is_dragging
    {
        {
            let mut state = command_state
                .state
                .borrow_mut();
            state
                .selection_mut()
                .mode_mut()
                .dragging = CopyCursorDrag::None;
            state
                .selection_mut()
                .mode_mut()
                .line = CopyLineSelection::None;
        }
        window_copy_scroll_lines(context, false, repeat);
        return CopyCommandAction::Nothing;
    }
    for _ in 0..repeat {
        window_copy_cursor_vertical(context, true, true);
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_do_refresh(context: &mut ModeCtx<'_>, follow: bool) {
    let core = context.core();
    let source = context
        .source_pane_key()
        .expect("copy mode has a source pane");
    let trim = source != context.pane_key();
    let vi_mode = ModeKeys::from(option_number(core, context.window_owner(), b"mode-keys")) == ModeKeys::Vi;
    let state = context.state::<CopyModeState>();
    let scroll_from_top = state
        .borrow_mut()
        .refresh_top();
    if !window_copy_sync_backing_ctx(context) {
        core.with_registry(|registry| {
            let source = registry
                .pane(source)
                .expect("copy source pane is registered");
            let mut data = state.borrow_mut();
            let (backing, _) = data.clone_backing(core, source.base(), trim, false);
            data.replace_backing(backing);
        });
    }
    core.with_registry(|registry| {
        let source = registry
            .pane(source)
            .expect("copy source pane is registered");
        let mut data = state.borrow_mut();
        data.restore_after_refresh(scroll_from_top, follow, vi_mode);
        data.sync_snapshot(
            source
                .base()
                .grid(),
        );
    });
    window_copy_size_changed_ctx(context);
}

pub(super) fn window_copy_refresh_arm(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    if state
        .borrow()
        .refresh_pending()
    {
        window_copy_arm_deadline_ctx(context, DeadlineKind::CopyRefresh);
    }
}

pub(super) fn window_copy_refresh_allowed(context: &ModeCtx<'_>) -> bool {
    let state = context.state::<CopyModeState>();
    let is_copy_mode = !state
        .borrow()
        .is_view_mode();
    is_copy_mode && context.source_pane_key() == Some(context.pane_key())
}

pub(super) fn window_copy_handle_refresh_deadline(context: &mut ModeCtx<'_>) {
    /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
    if !window_copy_mode_is_current(context) {
        return;
    }
    let state = context.state::<CopyModeState>();
    let unseen_changes = context
        .core()
        .with_registry(|registry| {
            let pane = registry
                .pane(context.pane_key())
                .expect("mode pane disappeared during refresh");
            pane.flags()
                .contains(crate::mux::window::PaneFlags::UNSEENCHANGES)
        });
    let follow = {
        let data = state.borrow();
        if !data.refresh_pending() {
            return;
        }
        data.auto_refresh(unseen_changes)
    };
    if let Some(follow) = follow {
        window_copy_do_refresh(context, follow);
        window_copy_redraw_screen_ctx(context);
        context
            .core()
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(context.pane_key())
                    .expect("mode pane disappeared during refresh");
                pane.insert_flags(crate::mux::window::PaneFlags::REDRAW);
                pane.remove_flags(crate::mux::window::PaneFlags::UNSEENCHANGES);
            });
    }
    window_copy_refresh_arm(context);
}
pub(super) fn window_copy_refresh_start(context: &mut ModeCtx<'_>) {
    if !window_copy_refresh_allowed(context) {
        return;
    }
    let state = context.state::<CopyModeState>();
    if state
        .borrow()
        .refresh_pending()
    {
        return;
    }
    state
        .borrow_mut()
        .start_refresh();
    window_copy_refresh_arm(context);
}
pub(super) fn window_copy_refresh_stop(context: &mut ModeCtx<'_>) {
    context
        .state::<CopyModeState>()
        .borrow_mut()
        .finish_refresh();
    let core = context.core();
    let owner = context
        .id()
        .deadline_owner();
    core.disarm(owner, DeadlineKind::CopyRefresh);
}
pub(super) fn window_copy_cmd_refresh_now(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    if !window_copy_refresh_allowed(context) {
        return CopyCommandAction::Nothing;
    }
    let follow = command_state
        .state
        .borrow()
        .refresh_follows_output();
    window_copy_do_refresh(context, follow);
    context
        .core()
        .with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(context.pane_key())
                .expect("mode pane disappeared during refresh");
            pane.remove_flags(crate::mux::window::PaneFlags::UNSEENCHANGES);
        });
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_refresh_on(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_refresh_start(context);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_refresh_off(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_refresh_stop(context);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_refresh_toggle(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let refresh_active = command_state
        .state
        .borrow()
        .refresh_pending();
    if refresh_active {
        window_copy_refresh_stop(context);
    } else {
        window_copy_refresh_start(context);
    }
    CopyCommandAction::Move
}

pub(super) fn window_copy_scroll_lines(context: &mut ModeCtx<'_>, delete_lines: bool, count: u32) {
    let core = context.core();
    let owner = context.window_owner();
    let state = context.state::<CopyModeState>();
    let (count, screen_height, search_regex) = {
        let mut data = state.borrow_mut();
        let count = data.scroll_lines(delete_lines, count);
        if count == 0 {
            return;
        }
        let search_regex = data
            .search()
            .rescan_regex();
        (
            count,
            data.screen()
                .grid()
                .height(),
            search_regex,
        )
    };
    core.panes()
        .show_scrollbar(context.pane_key(), true);
    if let Some(search_regex) = search_regex {
        window_copy_search_marks_ctx(context, None, search_regex, true);
        if !window_copy_mode_is_current(context) {
            return;
        }
    }
    window_copy_update_selection_view_ctx(context, false, false);

    let (cursor_x, cursor_y, selection_active, line_numbers_active, line_number_mode) = {
        let data = state.borrow();
        let backing = data.backing();
        (
            data.cursor_offset(
                backing.grid(),
                core,
                owner,
                data.position()
                    .x,
                data.screen()
                    .grid()
                    .width(),
            ),
            data.position()
                .y,
            data.screen()
                .selection()
                .is_some(),
            data.line_numbers_active(core, owner),
            data.line_number_mode(core, owner),
        )
    };
    if window_copy_cursor_line_active(core, owner)
        || line_numbers_active && line_number_mode != CopyLineNumberMode::Absolute
    {
        window_copy_redraw_screen_ctx(context);
        return;
    }
    let draw_mode_screen = line_numbers_active || CopyCtx::new(context).scrollbar_overlay_visible();
    if draw_mode_screen {
        let mut writer_state = {
            let mut data = state.borrow_mut();
            let mut writer = ScreenWriter::start(core, data.screen_mut());
            writer.cursor_move(Some(0), Some(0), false);
            if delete_lines {
                writer.delete_line(count, Colour::Default);
            } else {
                writer.insert_line(count, Colour::Default);
            }
            writer.into_state()
        };
        if delete_lines {
            // A repeat larger than the view made C's wrapped start exceed the end: no lines were written.
            if count <= screen_height {
                for row in screen_height - count..screen_height {
                    writer_state = window_copy_write_mode_line_ctx(context, writer_state, row);
                }
            }
            writer_state = window_copy_write_mode_line_ctx(context, writer_state, 0);
            if screen_height > 1 {
                writer_state = window_copy_write_mode_line_ctx(context, writer_state, 1);
            }
            if screen_height > 3 {
                writer_state = window_copy_write_mode_line_ctx(context, writer_state, screen_height - 2);
            }
            if selection_active && screen_height > count {
                writer_state = window_copy_write_mode_line_ctx(context, writer_state, screen_height - count - 1);
            }
        } else {
            for row in 0..count {
                writer_state = window_copy_write_mode_line_ctx(context, writer_state, row);
            }
            if selection_active && screen_height > count {
                writer_state = window_copy_write_mode_line_ctx(context, writer_state, count);
            } else if count == 1 {
                writer_state = window_copy_write_mode_line_ctx(context, writer_state, 1);
            }
        }
        let mut data = state.borrow_mut();
        let mut writer = ScreenWriter::resume(core, data.screen_mut(), writer_state);
        writer.cursor_move(Some(cursor_x), Some(cursor_y), false);
        writer.finish();
        drop(writer);
        drop(data);
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(context.pane_key())
                .expect("copy pane is registered");
            pane.insert_flags(
                crate::mux::window::PaneFlags::REDRAW | crate::mux::window::PaneFlags::REDRAWSCROLLBAR,
            );
        });
        return;
    }

    CopyCtx::new(context).write_pane(|context, writer| {
        writer.cursor_move(Some(0), Some(0), false);
        if delete_lines {
            writer.delete_line(count, Colour::Default);
            if count <= screen_height {
                for row in screen_height - count..screen_height {
                    window_copy_write_line_ctx(context, writer, row);
                }
            }
            window_copy_write_line_ctx(context, writer, 0);
            if screen_height > 1 {
                window_copy_write_line_ctx(context, writer, 1);
            }
            if screen_height > 3 {
                window_copy_write_line_ctx(context, writer, screen_height - 2);
            }
            if selection_active && screen_height > count {
                window_copy_write_line_ctx(context, writer, screen_height - count - 1);
            }
        } else {
            writer.insert_line(count, Colour::Default);
            for row in 0..count {
                window_copy_write_line_ctx(context, writer, row);
            }
            if selection_active && screen_height > count {
                window_copy_write_line_ctx(context, writer, count);
            } else if count == 1 {
                window_copy_write_line_ctx(context, writer, 1);
            }
        }
        writer.cursor_move(Some(cursor_x), Some(cursor_y), false);
    });
    core.panes()
        .redraw_scrollbar(context.pane_key());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::grid::test_support::standalone_grid;

    #[test]
    fn scrollbar_drag_preserves_inverse_geometry_and_tty_offset() {
        let drag = ScrollbarDrag {
            height: 10,
            top: 5,
            slider_height: 2,
            grab_position: 1,
        };
        assert_eq!(drag.scroll_delta((50, 90), 0, 0), 50);
        assert_eq!(drag.scroll_delta((50, 90), 10, 0), 10);
        assert_eq!(drag.scroll_delta((50, 90), 7, 3), 10);
        assert_eq!(drag.scroll_delta((50, 90), 100, 0), -30);
        assert_eq!(drag.scroll_delta((50, 90), u32::MAX, 1), 50);
    }

    #[test]
    fn scrollbar_scroll_clamps_history_and_stops_dragging_the_selection() {
        let (_core, mut state) = state::test_support::copy_state(8, 6);
        let mut grid = standalone_grid(8, 12, 0);
        grid.set_history_size(6);
        grid.set_height(6);
        state::test_support::install_backing(&mut state, &grid);
        state
            .cursor_mut()
            .restore_view(
                Point {
                    x: 3,
                    y: 2,
                },
                1,
            );
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::EndSelection;
        assert!(state.scrollbar_scroll(8));
        assert_eq!(
            (
                state
                    .cursor()
                    .history_offset(),
                state
                    .cursor()
                    .position()
                    .y,
                state
                    .cursor()
                    .desired_column()
                    .0
            ),
            (6, 0, 3)
        );
        assert_eq!(
            state
                .selection()
                .mode()
                .dragging,
            CopyCursorDrag::None
        );
        assert!(state.scrollbar_scroll(-8));
        assert_eq!(
            (
                state
                    .cursor()
                    .history_offset(),
                state
                    .cursor()
                    .position()
                    .y
            ),
            (0, 5)
        );
        state
            .selection_mut()
            .mode_mut()
            .rectangle = true;
        state
            .screen_mut()
            .set_selection(Some(Selection {
                hidden: false,
                rectangle: true,
                mode_keys: ModeKeys::Vi,
                start_x: 1,
                start_y: 0,
                end_x: 3,
                end_y: 5,
                clip_x: 0,
                cell: Cell::default(),
            }));
        assert!(!state.scrollbar_scroll(2));
        assert_eq!(
            state
                .cursor()
                .position()
                .x,
            3
        );
    }

    #[test]
    fn scroll_to_row_requires_enough_history_without_moving_the_state() {
        let mut grid = standalone_grid(8, 12, 0);
        grid.set_history_size(6);
        grid.set_height(6);
        let mut state = CopyModeState::default();
        state
            .cursor_mut()
            .restore_view(
                Point {
                    x: 0,
                    y: 3,
                },
                2,
            );
        assert_eq!(state.scroll_to_row(&grid, 1), Some((true, 2)));
        assert_eq!(state.scroll_to_row(&grid, 0), None);
        assert_eq!(state.scroll_to_row(&grid, 5), Some((false, 2)));
        assert_eq!(state.scroll_to_row(&grid, 3), None);
        assert_eq!(
            state
                .cursor()
                .position()
                .y,
            3
        );
    }

    #[test]
    fn refresh_preserves_the_top_row_or_follows_output_and_clamps_trimmed_history() {
        let (_core, mut state) = state::test_support::copy_state(8, 4);
        let mut grid = standalone_grid(8, 10, 0);
        grid.set_history_size(6);
        grid.set_height(4);
        state::test_support::install_backing(&mut state, &grid);
        state
            .cursor_mut()
            .restore_view(
                Point {
                    x: 0,
                    y: 1,
                },
                2,
            );
        let top = state.refresh_top();
        assert_eq!(top, 4);
        state.restore_after_refresh(3, false, false);
        assert_eq!(
            (
                state
                    .cursor()
                    .history_offset(),
                state
                    .cursor()
                    .position()
                    .y
            ),
            (3, 1)
        );
        state.restore_after_refresh(7, false, false);
        assert_eq!(
            (
                state
                    .cursor()
                    .history_offset(),
                state
                    .cursor()
                    .position()
                    .y
            ),
            (6, 0)
        );
        state.restore_after_refresh(top, true, true);
        assert_eq!(
            (
                state
                    .cursor()
                    .history_offset(),
                state
                    .cursor()
                    .position()
                    .x,
                state
                    .cursor()
                    .position()
                    .y
            ),
            (0, 0, 3)
        );
        assert_eq!(state.auto_refresh(true), Some(true));
        assert_eq!(state.auto_refresh(false), None);
        state
            .cursor_mut()
            .position_mut()
            .y = 2;
        assert_eq!(state.auto_refresh(true), Some(false));
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::StartSelection;
        assert_eq!(state.auto_refresh(true), None);
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::None;
        state
            .screen_mut()
            .set_selection(Some(Selection {
                hidden: true,
                rectangle: false,
                mode_keys: ModeKeys::Vi,
                start_x: 0,
                start_y: 0,
                end_x: 0,
                end_y: 0,
                clip_x: 0,
                cell: Cell::default(),
            }));
        assert_eq!(state.auto_refresh(true), None);
        state.scroll_to_offset(7);
        assert_eq!(state.refresh_top(), 0);
        assert_eq!(
            state
                .cursor()
                .history_offset(),
            6
        );
    }

    #[test]
    fn page_scroll_clamps_history_and_corrects_short_lines() {
        let (_core, mut state) = state::test_support::copy_state(8, 6);
        let mut grid = standalone_grid(8, 12, 0);
        grid.set_history_size(6);
        grid.set_height(6);
        state::test_support::install_backing(&mut state, &grid);
        state
            .cursor_mut()
            .restore_view(
                Point {
                    x: 3,
                    y: 2,
                },
                1,
            );
        assert!(state.page_scroll(true, false));
        assert_eq!(
            (
                state
                    .cursor()
                    .history_offset(),
                state
                    .cursor()
                    .position()
                    .y,
                state
                    .cursor()
                    .desired_column()
                    .0
            ),
            (5, 2, 3)
        );
        assert!(state.page_scroll(true, true));
        assert_eq!(
            (
                state
                    .cursor()
                    .history_offset(),
                state
                    .cursor()
                    .position()
                    .y
            ),
            (6, 0)
        );
        state.scroll_to_offset(1);
        state
            .cursor_mut()
            .position_mut()
            .y = 4;
        assert!(state.page_scroll(false, true));
        assert_eq!(
            (
                state
                    .cursor()
                    .history_offset(),
                state
                    .cursor()
                    .position()
                    .y
            ),
            (0, 5)
        );
    }

    #[test]
    fn scroll_lines_keeps_oversized_upward_repeat_unchanged() {
        let mut grid = standalone_grid(8, 12, 0);
        grid.set_history_size(6);
        grid.set_height(6);
        let (_core, mut state) = state::test_support::backed_state(&grid);
        state.scroll_to_offset(2);
        assert_eq!(state.scroll_lines(false, 7), 0);
        assert_eq!(
            state
                .cursor()
                .history_offset(),
            2
        );
        assert_eq!(state.scroll_lines(false, 6), 4);
        assert_eq!(
            state
                .cursor()
                .history_offset(),
            6
        );
        assert_eq!(state.scroll_lines(true, 9), 6);
        assert_eq!(
            state
                .cursor()
                .history_offset(),
            0
        );
    }
}
