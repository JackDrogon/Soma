use soma_command::command_borrow::CommandBorrow;
use soma_deadline::deadline_kind::DeadlineKind;
use soma_kernel::model_key::PaneKey;
use soma_kernel::option_choices::ModeKeys;
use soma_mux::window::panes::Panes;
use soma_mux::window::windows::Windows;
use soma_mux::{mux_effects as soma_mux_mux_effects, window};
use soma_server::{mux_effects, pane_mode, pane_selection};
use soma_ui::mode::copy::copy_mode_state::CopyModeState;
use soma_ui::mode::copy::copy_render_state::{window_copy_cursor_line_active, window_copy_redraw_screen_ctx};
use soma_ui::mode::copy::copy_search::window_copy_search_marks_ctx;
use soma_ui::mode::copy::copy_view::scrollbar_overlay_visible;
use soma_ui::mode::copy::mode::{
    window_copy_mode_is_current, window_copy_size_changed_ctx, window_copy_with_current_mode,
};
use soma_ui::mode::copy::scroll::{scroll_copy_mode_screen, scroll_copy_pane};
use soma_ui::mode::mode_ctx::ModeCtx;

use super::commands::{CopyCommandAction, window_copy_dispatch};
use super::copy_command_context::CopyCommandContext;
use super::copy_ctx::CopyCtx;
use super::copy_cursor::window_copy_cursor_vertical;
use super::copy_selection::window_copy_update_selection_view_ctx;
use super::interaction::{CopyCursorDrag, CopyLineNumberMode, CopyLineSelection};
use super::mode::{window_copy_arm_deadline_ctx, window_copy_sync_backing_ctx};

/// Apply a scrollbar drag to a registered pane's current copy/view mode after making that pane active.
/// No current mode is a no-op; the current descriptor must support copy state. Mouse rows include the
/// client view offset, and `scroll_exit` can reset the mode at live output without selection.
/// Port of `window_copy_scroll()` and `window_copy_scroll1()`.
pub fn window_copy_scroll(
    command: CommandBorrow<'_>,
    pane: PaneKey,
    slider_mouse_position: i32,
    mouse_y: u32,
    tty_y_offset: u32,
    scroll_exit: bool,
) {
    let mux = command.mux();
    let ui = command.ui();
    let target = mux.with_registry(|registry| {
        let pane = registry
            .pane(pane)
            .expect("scrollbar pane is registered");
        Some((
            ui.with_pane_ui(pane.model_key(), |ui| ui.current_mode_id())
                .flatten()?,
            pane.window_key()
                .expect("scrollbar pane has a window"),
        ))
    });
    let Some((mode_id, window)) = target else { return };
    Windows::new(mux).redraw_active_switch(window, pane);
    pane_selection::set_active_pane(command.server(), window, pane, false);
    window_copy_dispatch(command, mode_id, |context| {
        CopyCtx::new(command, context).copy_scrollbar(slider_mouse_position, mouse_y, tty_y_offset, scroll_exit)
    });
}

/// Scroll a live copy/view pane toward older output by a full page or a half page for nonzero `half_page`.
/// Requires a current copy/view instance; updates selection, search marks, scrollbar and drawing.
/// Port of `window_copy_pageup()`.
pub fn window_copy_pageup(command: CommandBorrow<'_>, pane: PaneKey, half_page: i32) {
    window_copy_with_current_mode(command.ui(), pane, |context| {
        CopyCtx::new(command, context).copy_page(true, half_page != 0, false)
    })
    .expect("copy mode pane has no current mode");
}
/// Scroll a live copy/view pane toward newer output, using a half page for nonzero `half_page`.
/// Requires a current instance; nonzero `scroll_exit` resets it upon reaching live output with no selection.
/// Otherwise updates selection, search marks, scrollbar and drawing. Port of `window_copy_pagedown()`.
pub fn window_copy_pagedown(command: CommandBorrow<'_>, pane: PaneKey, half_page: i32, scroll_exit: i32) {
    let exit_mode = window_copy_with_current_mode(command.ui(), pane, |context| {
        CopyCtx::new(command, context).copy_page(false, half_page != 0, scroll_exit != 0)
    })
    .expect("copy mode pane has no current mode");
    if exit_mode {
        pane_mode::reset_pane(command.server(), pane);
    }
}
/// Scroll the viewport to place the current absolute cursor on `target_row`, if sufficient history exists.
/// Scrolls before adjusting the visible cursor and selection view; reentrant mode replacement returns
/// `Move` without further state access, otherwise requests full redraw. Port of `window_copy_cmd_scroll_to()`.
pub(super) fn window_copy_cmd_scroll_to(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
    target_row: u32,
) -> CopyCommandAction {
    let scroll = {
        let state = command_state
            .state()
            .borrow();
        // SAFETY: the mode owns the backing screen throughout this state borrow.
        let backing = state.backing();
        state.scroll_to_row(backing.grid(), target_row)
    };
    if let Some((delete_lines, count)) = scroll {
        window_copy_scroll_lines(command_state.command(), context, delete_lines, count);
        if !window_copy_mode_is_current(context) {
            return CopyCommandAction::Move;
        }
        let mut data = command_state
            .state()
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
/// Place the absolute cursor on the bottom display row by scrolling, if available history allows it.
/// Delegates selection and redraw decisions to the scroll-to handler. Port of `window_copy_cmd_scroll_bottom()`.
pub(super) fn window_copy_cmd_scroll_bottom(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let bottom = {
        let state = command_state
            .state()
            .borrow();
        state
            .screen()
            .grid()
            .height()
            - 1
    };
    window_copy_cmd_scroll_to(context, command_state, bottom)
}
/// Place the absolute cursor on the middle display row by scrolling, if available history allows it.
/// Delegates selection and redraw decisions to the scroll-to handler. Port of `window_copy_cmd_scroll_middle()`.
pub(super) fn window_copy_cmd_scroll_middle(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let middle = {
        let state = command_state
            .state()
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
/// Read the registered client's slider grab/view offset and apply this command's mouse-row drag.
/// Requires client and mouse arguments; `-e` allows exit at live output without selection.
/// Activates the pane and updates scrolling/drawing through dispatch. Port of `window_copy_cmd_scroll_to_mouse()`.
pub(super) fn window_copy_cmd_scroll_to_mouse(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let command = command_state.command();
    let scroll_exit = command_state
        .wargs()
        .flag_count(b'e')
        != 0;
    let (grab_position, tty_y_offset) = command
        .clients()
        .with_clients(|clients| {
            let client = clients
                .client(
                    command_state
                        .client()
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
        .mouse()
        .as_ref()
        .expect("scrollbar command has a mouse event")
        .y;
    window_copy_scroll(command, context.pane_key(), grab_position, mouse_y, tty_y_offset, scroll_exit);
    CopyCommandAction::Move
}
/// Place the absolute cursor on the top display row by scrolling, if available history allows it.
/// Delegates selection and redraw decisions to the scroll-to handler. Port of `window_copy_cmd_scroll_top()`.
pub(super) fn window_copy_cmd_scroll_top(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    window_copy_cmd_scroll_to(context, command_state, 0)
}
/// Repeat half-page downward scrolling with the mode's scroll-exit policy.
/// Returns `Cancel` on live output without selection when exit is enabled, otherwise `Move` after drawing.
/// Port of `window_copy_cmd_halfpage_down()`.
pub(super) fn window_copy_cmd_halfpage_down(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        let scroll_exit = command_state
            .state()
            .borrow()
            .scroll_exit();
        if CopyCtx::new(command_state.command(), context).copy_page(false, true, scroll_exit) {
            return CopyCommandAction::Cancel;
        }
    }
    CopyCommandAction::Move
}
/// Repeat half-page downward scrolling with exit forced on, cancelling at live output without selection.
/// Otherwise updates drawing and returns `Move`. Port of `window_copy_cmd_halfpage_down_and_cancel()`.
pub(super) fn window_copy_cmd_halfpage_down_and_cancel(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        if CopyCtx::new(command.command(), context).copy_page(false, true, true) {
            return CopyCommandAction::Cancel;
        }
    }
    CopyCommandAction::Move
}
/// Repeat half-page upward scrolling by the prefix, clamping history and updating selection/drawing.
/// Never requests cancellation. Port of `window_copy_cmd_halfpage_up()`.
pub(super) fn window_copy_cmd_halfpage_up(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        CopyCtx::new(command.command(), context).copy_page(true, true, false);
    }
    CopyCommandAction::Move
}
/// Repeat full-page downward scrolling with the mode's scroll-exit policy.
/// Returns `Cancel` on live output without selection when exit is enabled, otherwise `Move` after drawing.
/// Port of `window_copy_cmd_page_down()`.
pub(super) fn window_copy_cmd_page_down(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        let scroll_exit = command_state
            .state()
            .borrow()
            .scroll_exit();
        if CopyCtx::new(command_state.command(), context).copy_page(false, false, scroll_exit) {
            return CopyCommandAction::Cancel;
        }
    }
    CopyCommandAction::Move
}
/// Repeat full-page downward scrolling with exit forced on, cancelling at live output without selection.
/// Otherwise updates drawing and returns `Move`. Port of `window_copy_cmd_page_down_and_cancel()`.
pub(super) fn window_copy_cmd_page_down_and_cancel(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        if CopyCtx::new(command.command(), context).copy_page(false, false, true) {
            return CopyCommandAction::Cancel;
        }
    }
    CopyCommandAction::Move
}
/// Repeat full-page upward scrolling by the prefix, clamping history and updating selection/drawing.
/// Never requests cancellation. Port of `window_copy_cmd_page_up()`.
pub(super) fn window_copy_cmd_page_up(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        CopyCtx::new(command.command(), context).copy_page(true, false, false);
    }
    CopyCommandAction::Move
}
/// Enable mode-local cancellation when eligible downward scrolling reaches live output.
/// Does not scroll immediately; returns `Move`. Port of `window_copy_cmd_scroll_exit_on()`.
pub(super) fn window_copy_cmd_scroll_exit_on(
    _context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    command_state
        .state()
        .borrow_mut()
        .set_scroll_exit(true);
    CopyCommandAction::Move
}
/// Disable mode-local cancellation on reaching live output without changing the viewport.
/// Returns `Move`. Port of `window_copy_cmd_scroll_exit_off()`.
pub(super) fn window_copy_cmd_scroll_exit_off(
    _context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    command_state
        .state()
        .borrow_mut()
        .set_scroll_exit(false);
    CopyCommandAction::Move
}
/// Flip the mode-local scroll-exit policy without changing the viewport.
/// Returns `Move`. Port of `window_copy_cmd_scroll_exit_toggle()`.
pub(super) fn window_copy_cmd_scroll_exit_toggle(
    _context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let mut state = command_state
        .state()
        .borrow_mut();
    let exit = !state.scroll_exit();
    state.set_scroll_exit(exit);
    CopyCommandAction::Move
}
/// Scroll toward live output by the prefix, respecting scroll-exit and mouse-selection state.
/// At the boundary returns `Nothing` or eligible `Cancel`; a fixed selection stops cursor/line dragging
/// and scrolls directly, returning `Nothing` after its own drawing. Other paths use vertical steps.
/// Port of `window_copy_cmd_scroll_down()`.
pub(super) fn window_copy_cmd_scroll_down(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let repeat = context.prefix();
    {
        let state = command_state
            .state()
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
    let is_dragging = command_state.is_dragging(context);
    if command_state
        .state()
        .borrow()
        .screen()
        .selection()
        .is_some()
        && !is_dragging
    {
        {
            let mut state = command_state
                .state()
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
        window_copy_scroll_lines(command_state.command(), context, true, repeat);
        return CopyCommandAction::Nothing;
    }
    for _ in 0..repeat {
        window_copy_cursor_vertical(command_state.command(), context, false, true);
    }
    let state = command_state
        .state()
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
/// Scroll toward live output by the prefix and request cancellation once its offset reaches zero.
/// A fixed, non-mouse-dragged selection instead clears dragging/line mode and scrolls directly, returning
/// `Nothing` without that cancellation check. Port of `window_copy_cmd_scroll_down_and_cancel()`.
pub(super) fn window_copy_cmd_scroll_down_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let repeat = context.prefix();
    let is_dragging = command_state.is_dragging(context);
    if command_state
        .state()
        .borrow()
        .screen()
        .selection()
        .is_some()
        && !is_dragging
    {
        {
            let mut state = command_state
                .state()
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
        window_copy_scroll_lines(command_state.command(), context, true, repeat);
        return CopyCommandAction::Nothing;
    }
    for _ in 0..repeat {
        window_copy_cursor_vertical(command_state.command(), context, false, true);
    }
    if command_state
        .state()
        .borrow()
        .history_offset()
        == 0
    {
        return CopyCommandAction::Cancel;
    }
    CopyCommandAction::Move
}
/// Scroll toward older history by the prefix, returning `Nothing` if already at its oldest boundary.
/// A fixed selection clears cursor/line dragging and uses direct scrolling; other paths use vertical steps
/// with selection and drawing updates. Port of `window_copy_cmd_scroll_up()`.
pub(super) fn window_copy_cmd_scroll_up(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let repeat = context.prefix();
    let at_history_top = {
        let state = command_state
            .state()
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
    let is_dragging = command_state.is_dragging(context);
    if command_state
        .state()
        .borrow()
        .screen()
        .selection()
        .is_some()
        && !is_dragging
    {
        {
            let mut state = command_state
                .state()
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
        window_copy_scroll_lines(command_state.command(), context, false, repeat);
        return CopyCommandAction::Nothing;
    }
    for _ in 0..repeat {
        window_copy_cursor_vertical(command_state.command(), context, true, true);
    }
    CopyCommandAction::Move
}
/// Refresh from a registered source pane, preserving the absolute top row or following the live bottom.
/// Attempts incremental same-pane synchronization before cloning; cross-pane copies trim blank trailing rows.
/// Restores the viewport, commits source counters, then invalidates/redraws size-dependent state.
/// Port of `window_copy_do_refresh()`.
pub(super) fn window_copy_do_refresh(context: &mut ModeCtx<'_>, follow: bool) {
    let ui = context.ui();
    let source = context
        .source_pane_key()
        .expect("copy mode has a source pane");
    let trim = source != context.pane_key();
    let vi_mode = ModeKeys::from(
        ui.formats()
            .options(context.window_owner())
            .number(b"mode-keys"),
    ) == ModeKeys::Vi;
    let state = context.state::<CopyModeState>();
    let scroll_from_top = state
        .borrow_mut()
        .refresh_top();
    if !window_copy_sync_backing_ctx(context) {
        let screens = ui
            .mux()
            .screens();
        screens
            .with_pane(source, |source| {
                let mut data = state.borrow_mut();
                let (backing, _) = data.clone_backing(ui.screen_resources(), source.base(), trim, false);
                data.replace_backing(backing);
            })
            .expect("copy source screens are registered");
    }
    let screens = ui
        .mux()
        .screens();
    screens
        .with_pane(source, |source| {
            let mut data = state.borrow_mut();
            data.restore_after_refresh(scroll_from_top, follow, vi_mode);
            data.sync_snapshot(
                source
                    .base()
                    .grid(),
            );
        })
        .expect("copy source screens are registered");
    window_copy_size_changed_ctx(context);
}

/// Rearm the instance's refresh deadline only while automatic refresh is enabled.
/// Requires installed state with its allocated refresh order. Port of `window_copy_refresh_arm()`.
pub(super) fn window_copy_refresh_arm(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    if state
        .borrow()
        .refresh_pending()
    {
        window_copy_arm_deadline_ctx(context, DeadlineKind::CopyRefresh);
    }
}

/// Allow automatic/manual refresh only for copy mode reading its own pane, not view mode or another pane.
/// Reads installed state without mutation. Port of `window_copy_refresh_allowed()`.
pub(super) fn window_copy_refresh_allowed(context: &ModeCtx<'_>) -> bool {
    let state = context.state::<CopyModeState>();
    let is_copy_mode = !state
        .borrow()
        .is_view_mode();
    is_copy_mode && context.source_pane_key() == Some(context.pane_key())
}

/// Handle refresh expiry only for a current instance with refresh enabled.
/// Unseen output refreshes only without selection/dragging; refresh and drawing precede clearing unseen
/// changes and setting pane redraw. Enabled refresh is rearmed even when output is deferred.
/// Port of `window_copy_refresh_timer()`.
pub(super) fn window_copy_handle_refresh_deadline(context: &mut ModeCtx<'_>) {
    /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
    if !window_copy_mode_is_current(context) {
        return;
    }
    let state = context.state::<CopyModeState>();
    let unseen_changes = context
        .ui()
        .mux()
        .with_registry(|registry| {
            let pane = registry
                .pane(context.pane_key())
                .expect("mode pane disappeared during refresh");
            pane.flags()
                .contains(window::flags::PaneFlags::UNSEENCHANGES)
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
            .ui()
            .mux()
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(context.pane_key())
                    .expect("mode pane disappeared during refresh");
                let mux = context
                    .ui()
                    .mux();
                mux.screens()
                    .mark_redraw(context.pane_key());
                pane.remove_flags(window::flags::PaneFlags::UNSEENCHANGES);
            });
    }
    window_copy_refresh_arm(context);
}
/// Enable and arm automatic refresh once for an eligible same-pane copy instance.
/// Ineligible or already-enabled instances are unchanged. Port of `window_copy_refresh_start()`.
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
/// Disable automatic refresh before disarming this instance's refresh deadline.
/// Requires installed copy/view state; does not repaint or change the viewport. Port of `window_copy_refresh_stop()`.
pub(super) fn window_copy_refresh_stop(context: &mut ModeCtx<'_>) {
    context
        .state::<CopyModeState>()
        .borrow_mut()
        .finish_refresh();
    let ui = context.ui();
    let owner = context
        .id()
        .deadline_owner();
    ui.mux()
        .deadlines()
        .disarm(owner, DeadlineKind::CopyRefresh);
}
/// Refresh an eligible same-pane copy immediately using the current output-following policy.
/// Clears unseen changes after refreshing and requests full redraw; ineligible modes return `Nothing`.
/// Port of `window_copy_cmd_refresh_now()`.
pub(super) fn window_copy_cmd_refresh_now(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    if !window_copy_refresh_allowed(context) {
        return CopyCommandAction::Nothing;
    }
    let follow = command_state
        .state()
        .borrow()
        .refresh_follows_output();
    window_copy_do_refresh(context, follow);
    context
        .ui()
        .mux()
        .with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(context.pane_key())
                .expect("mode pane disappeared during refresh");
            pane.remove_flags(window::flags::PaneFlags::UNSEENCHANGES);
        });
    CopyCommandAction::Redraw
}
/// Enable automatic refresh when eligible and return the movement action without refreshing immediately.
/// Port of `window_copy_cmd_refresh_on()`.
pub(super) fn window_copy_cmd_refresh_on(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    window_copy_refresh_start(context);
    CopyCommandAction::Move
}
/// Disable and disarm automatic refresh, then return the movement action without changing backing content.
/// Port of `window_copy_cmd_refresh_off()`.
pub(super) fn window_copy_cmd_refresh_off(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    window_copy_refresh_stop(context);
    CopyCommandAction::Move
}
/// Toggle automatic refresh using its eligibility check on enable and deadline cancellation on disable.
/// Does not refresh immediately; returns `Move`. Port of `window_copy_cmd_refresh_toggle()`.
pub(super) fn window_copy_cmd_refresh_toggle(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let refresh_active = command_state
        .state()
        .borrow()
        .refresh_pending();
    if refresh_active {
        window_copy_refresh_stop(context);
    } else {
        window_copy_refresh_start(context);
    }
    CopyCommandAction::Move
}

/// Scroll available backing rows toward live output (`delete_lines`) or history and update visible content.
/// Zero applied rows is a no-op. Shows the scrollbar, rescans search marks, checks reentrant replacement,
/// then updates selection before drawing. Styling may require full repaint; otherwise inserts/deletes
/// display lines, writes exposed/selection rows and restores the cursor before scrollbar redraw.
/// Port of `window_copy_scroll_up()` and `window_copy_scroll_down()`.
pub(super) fn window_copy_scroll_lines(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    delete_lines: bool,
    count: u32,
) {
    // Step 1: clamp scrolling before changing marks or selection; zero applied rows have no effects.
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
    // Step 2: show the scrollbar and rescan before synchronizing the selection's viewport projection.
    let formats = command.formats();
    let mut fx = soma_mux_mux_effects::MuxEffects::new();
    Panes::new(command.mux()).show_scrollbar(context.pane_key(), true, &mut fx);
    mux_effects::flush(command.server(), &mut fx);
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
        let position = data.position();
        let screen = data.screen();
        (
            data.cursor_offset(
                backing.grid(),
                formats.options(owner),
                position.x,
                screen
                    .grid()
                    .width(),
            ),
            position.y,
            screen
                .selection()
                .is_some(),
            data.line_numbers_active(formats.options(owner)),
            data.line_number_mode(formats.options(owner)),
        )
    };
    // Step 3: repaint fully for moving styles, otherwise scroll the selected output surface in place.
    if window_copy_cursor_line_active(formats.options(owner))
        || line_numbers_active && line_number_mode != CopyLineNumberMode::Absolute
    {
        window_copy_redraw_screen_ctx(context);
        return;
    }
    let draw_mode_screen = line_numbers_active || scrollbar_overlay_visible(context);
    if draw_mode_screen {
        scroll_copy_mode_screen(
            context,
            &state,
            delete_lines,
            count,
            screen_height,
            selection_active,
            (cursor_x, cursor_y),
        );
        return;
    }
    scroll_copy_pane(context, delete_lines, count, screen_height, selection_active, (cursor_x, cursor_y));
}

#[cfg(test)]
mod tests {
    mod scrollbar {
        /// Redraw reads the current copy viewport at each draw, not the base extent or a scene snapshot.
        #[test]
        fn redraw_reads_the_live_copy_offset() {
            use soma_emulator::grid::grid::GridFlags;
            use soma_language::args::Args;
            use soma_mux::window::appearance::{ScrollbarMode, ScrollbarPosition};
            use soma_runtime::runtime_startup;
            use soma_server::{layout_fix, pane_mode};
            use soma_ui::mode::copy::mode::WINDOW_COPY_MODE;
            use soma_ui::redraw::screen_redraw::ScreenRedraw;

            use crate::mode::copy::scroll::window_copy_pageup;
            use crate::mode::entry::ModeEntry;
            use crate::test_fixtures::root::PaneFixture;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let pane = fixture.pane();
            let window = core
                .mux_borrow()
                .with_registry_mut(|models| {
                    let window = models
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    models
                        .window_mut(window)
                        .unwrap()
                        .set_scrollbar(ScrollbarMode::On, ScrollbarPosition::Right);
                    window
                });
            layout_fix::fix_panes(core.server_borrow(), window, None);
            core.mux_borrow()
                .screens()
                .with_pane_mut(pane, |screens| {
                    let grid = screens
                        .base_mut()
                        .grid_mut();
                    grid.set_history_limit(20);
                    grid.insert_grid_flags(GridFlags::HISTORY);
                });
            fixture.parse(b"0\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n9\r\n10\r\n11\r\n12\r\n13\r\n14");
            let client = core
                .client_borrow()
                .with_clients(|clients| clients.client_keys()[0]);
            let redraw = || {
                ScreenRedraw::new(core.ui_borrow()).pane_scrollbar(client, pane);
                core.ui_borrow()
                    .with_pane_ui(pane, |ui| ui.scrollbar_slider())
                    .unwrap()
            };
            assert_eq!(redraw(), (4, 1));

            let mut arguments = Args::default();
            assert!(ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                Some(pane),
                &WINDOW_COPY_MODE,
                None,
                None,
                Some(&mut arguments),
            ));
            assert_eq!(redraw(), (4, 1));
            window_copy_pageup(core.command_borrow(), pane, 0);
            assert_eq!(redraw(), (2, 1));
            window_copy_pageup(core.command_borrow(), pane, 0);
            assert_eq!(redraw(), (1, 1));
            pane_mode::reset_pane(core.server_borrow(), pane);
            assert_eq!(redraw(), (4, 1));
        }
    }

    /// C format.c:1310,1335,1360 reads the live base/copy/view mode; window-copy.c:1076 uses display coordinates.
    #[test]
    fn mouse_text_reads_mode_and_scroll_changes_after_tree_construction() {
        use std::rc::Rc;

        use bstr::BString;
        use soma_emulator::grid::grid::GridFlags;
        use soma_emulator::screen_write::screen_writer::ScreenWriter;
        use soma_format::format_tree::FormatTree;
        use soma_format::jobs::cache_identity::FormatTag;
        use soma_kernel::cell::Cell;
        use soma_kernel::colour::colour::Colour;
        use soma_kernel::key_event::KeyEvent;
        use soma_kernel::mouse::MouseEvent;
        use soma_language::args::Args;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_state::{QueueState, QueueStateFlags};
        use soma_runtime::runtime_startup;
        use soma_server::pane_mode;
        use soma_text::utf8::utf8_char::Utf8Char;
        use soma_ui::mode::clock::clock_mode::WINDOW_CLOCK_MODE;
        use soma_ui::mode::copy::copy_mode_state::CopyModeState;
        use soma_ui::mode::copy::mode::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE, window_copy_add};
        use soma_ui::mode::modes::Modes;

        use crate::mode::copy::scroll::{window_copy_pagedown, window_copy_pageup};
        use crate::mode::entry::ModeEntry;
        use crate::test_fixtures;
        use crate::test_fixtures::root::clients;

        fn field(tree: &mut FormatTree<'_>, expression: &[u8]) -> Option<BString> {
            let value = tree.expand(expression);
            (!value.is_empty()).then_some(value)
        }
        fn mouse_line(tree: &mut FormatTree<'_>) -> Option<BString> {
            field(tree, b"#{mouse_line}")
        }
        let format_cb_mouse_word = |tree: &mut FormatTree<'_>| field(tree, b"#{mouse_word}");
        let format_cb_mouse_line = mouse_line;
        let format_cb_mouse_hyperlink = |tree: &mut FormatTree<'_>| field(tree, b"#{mouse_hyperlink}");

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let core = test_fixtures::test_core();
        test_fixtures::initialize_options(core.mux_borrow());
        let ui = core.ui_borrow();
        let mux = core.mux_borrow();
        let session = clients::session(&core, b"mouse-text");
        let link = test_fixtures::link_window(core.server_borrow(), session, 0, b"mouse-text");
        let globals = mux.globals();
        globals
            .global_session_options()
            .borrow_mut()
            .set_string(b"word-separators", b" ", false);
        let (pane, session_id) = mux.with_registry(|registry| {
            let window = registry
                .winlink(link)
                .unwrap()
                .window_key()
                .unwrap();
            (
                registry
                    .window(window)
                    .unwrap()
                    .active_key()
                    .unwrap(),
                registry
                    .session(session)
                    .unwrap()
                    .id(),
            )
        });
        let mouse = MouseEvent {
            valid: true,
            session_id: Some(session_id),
            x: 2,
            y: 1,
            ..MouseEvent::default()
        };
        // The queue and the format constructor share the event-bearing state, as real command dispatch does.
        let state = Rc::new(QueueState::new(
            None,
            Some(&KeyEvent {
                m: mouse,
                ..KeyEvent::default()
            }),
            QueueStateFlags::empty(),
        ));
        let list = test_fixtures::catalogue_list(core.client_borrow(), &[b"wait-for", b"mouse"]);
        let item = core
            .client_borrow()
            .admission()
            .append(None, cmdq_get_command(list, Some(Rc::clone(&state))));
        let formats_for = |mouse| {
            state
                .event_mut()
                .m = mouse;
            let mut tree =
                FormatTree::new(core.format_borrow(), None, Some(item), FormatTag::None, Default::default());
            tree.defaults_by_key(None, Some(session), Some(link), Some(pane));
            tree
        };
        let mut tree = formats_for(mouse);
        tree.add_callback(b"saved_mouse_line", format_cb_mouse_line);

        mux.with_registry_and_screens_mut(|_, screens| {
            let screen = screens
                .get_mut(pane)
                .unwrap()
                .base_mut();
            let history_link = screen
                .hyperlinks()
                .unwrap()
                .put(b"https://history/", None);
            screen
                .grid_mut()
                .set_history_limit(20);
            screen
                .grid_mut()
                .insert_grid_flags(GridFlags::HISTORY);
            let base_link = screen
                .hyperlinks()
                .unwrap()
                .put(b"https://base/", None);
            ui.with_writer(|borrow| {
                let mut writer = ScreenWriter::start(borrow, screen);
                writer.cursor_move(Some(0), Some(1), false);
                for &byte in b"history-\xff" {
                    writer.write_cell(&Cell {
                        character: Utf8Char::from_byte(byte),
                        link: history_link,
                        ..Cell::default()
                    });
                }
                writer.cursor_move(Some(0), Some(23), false);
                writer.linefeed(false, Colour::Default);
                writer.linefeed(false, Colour::Default);
                writer.cursor_move(Some(0), Some(1), false);
                let bytes = b"base-\xfe";
                for &byte in bytes {
                    writer.write_cell(&Cell {
                        character: Utf8Char::from_byte(byte),
                        link: base_link,
                        ..Cell::default()
                    });
                }
                writer.finish();
            });
        });
        assert_eq!(format_cb_mouse_word(&mut tree), Some(b"base-\xfe".into()));
        assert_eq!(format_cb_mouse_line(&mut tree), Some(b"base-\xfe".into()));
        assert_eq!(format_cb_mouse_hyperlink(&mut tree), Some(b"https://base/".into()));

        let mut arguments = Args::default();
        assert!(ModeEntry::new(core.command_borrow()).set_pane(
            pane,
            Some(pane),
            &WINDOW_COPY_MODE,
            None,
            None,
            Some(&mut arguments)
        ));
        window_copy_pageup(core.command_borrow(), pane, 0);
        assert_eq!(format_cb_mouse_word(&mut tree), Some(b"history-\xff".into()));
        assert_eq!(format_cb_mouse_line(&mut tree), Some(b"history-\xff".into()));
        Modes::new(ui).with_current(pane, |context| {
            let state = context.state::<CopyModeState>();
            let data = state.borrow();
            assert_eq!(data.history_offset(), 2);
            let display = data.screen();
            assert_eq!(
                display
                    .grid()
                    .history_size(),
                0
            );
        });
        // The display already contains the scrolled row; applying the backing offset again is incorrect.
        assert_eq!(format_cb_mouse_hyperlink(&mut tree), Some(b"https://history/".into()));
        assert_eq!(tree.expand(b"#{mouse_hyperlink}"), b"https://history/");
        assert_eq!(field(&mut tree, b"#{saved_mouse_line}"), Some(b"history-\xff".into()));
        let mut other_row = formats_for(MouseEvent {
            y: 2,
            ..mouse
        });
        assert_eq!(format_cb_mouse_word(&mut other_row), None);
        assert_eq!(format_cb_mouse_line(&mut other_row), None);
        assert_eq!(format_cb_mouse_hyperlink(&mut other_row), None);
        assert_eq!(other_row.expand(b"#{mouse_word}|#{mouse_line}|#{mouse_hyperlink}"), b"||");
        window_copy_pagedown(core.command_borrow(), pane, 0, 0);
        assert_eq!(format_cb_mouse_line(&mut tree), Some(b"base-\xfe".into()));
        assert_eq!(field(&mut tree, b"#{saved_mouse_line}"), Some(b"history-\xff".into()));

        pane_mode::reset_pane(core.server_borrow(), pane);
        assert!(ModeEntry::new(core.command_borrow()).set_pane(pane, None, &WINDOW_VIEW_MODE, None, None, None));
        for row in 0..26 {
            window_copy_add(ui, pane, false, |message| write!(message, "view-{row:02}"));
        }
        window_copy_pagedown(core.command_borrow(), pane, 0, 0);
        assert_eq!(format_cb_mouse_line(&mut tree), Some(b"view-03".into()));
        window_copy_pageup(core.command_borrow(), pane, 0);
        assert_eq!(format_cb_mouse_word(&mut tree), Some(b"view-01".into()));
        assert_eq!(format_cb_mouse_line(&mut tree), Some(b"view-01".into()));
        assert_eq!(format_cb_mouse_hyperlink(&mut tree), None);

        pane_mode::reset_pane(core.server_borrow(), pane);
        assert!(ModeEntry::new(core.command_borrow()).set_pane(
            pane,
            None,
            &WINDOW_CLOCK_MODE,
            None,
            None,
            None
        ));
        assert_eq!(format_cb_mouse_word(&mut tree), None);
        assert_eq!(format_cb_mouse_line(&mut tree), None);
        assert_eq!(format_cb_mouse_hyperlink(&mut tree), None);
        pane_mode::reset_pane(core.server_borrow(), pane);
        for event in [
            MouseEvent {
                valid: false,
                ..mouse
            },
            MouseEvent {
                x: 80,
                ..mouse
            },
        ] {
            let mut tree = formats_for(event);
            assert_eq!(format_cb_mouse_word(&mut tree), None);
            assert_eq!(format_cb_mouse_line(&mut tree), None);
            assert_eq!(format_cb_mouse_hyperlink(&mut tree), None);
        }
        test_fixtures::drain_global_queue(Rc::clone(&core));
    }
}
