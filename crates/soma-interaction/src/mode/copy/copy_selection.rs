use bstr::{BStr, ByteSlice};
use soma_command::command_borrow::CommandBorrow;
use soma_config::options::option_owner::OptionOwner;
use soma_deadline::deadline_kind::DeadlineKind;
use soma_emulator::grid::grid_reader::GridReader;
use soma_emulator::grid::line::LineFlags;
use soma_kernel::geometry::Point;
use soma_kernel::model_key::{ClientKey, PaneKey};
use soma_kernel::mouse::MouseEvent;
use soma_kernel::option_choices::ModeKeys;
use soma_tty::client_tty::tty::DragAction;
use soma_ui::mode::copy::copy_cursor::window_copy_update_cursor_ctx;
use soma_ui::mode::copy::copy_mode_state::CopyModeState;
use soma_ui::mode::copy::copy_render_state::{window_copy_redraw_lines_ctx, window_copy_redraw_screen_ctx};
use soma_ui::mode::copy::copy_selection::{
    CopySelection, window_copy_clear_selection_ctx, window_copy_set_selection_ctx,
};
use soma_ui::mode::copy::interaction::{CopyCursorDrag, CopyLineSelection, CopySelectionUnit};
use soma_ui::mode::copy::mode::window_copy_mode_is_current;
use soma_ui::mode::id::ModeId;
use soma_ui::mode::kind::ModeKind;
use soma_ui::mode::mode_ctx::ModeCtx;
use soma_ui::mode::modes::Modes;

use super::commands::{CopyCommandAction, window_copy_dispatch};
use super::copy_command_context::CopyCommandContext;
use super::copy_ctx::CopyCtx;
use super::copy_cursor::{
    window_copy_cursor_end_of_line, window_copy_cursor_next_word_end, window_copy_cursor_previous_word,
    window_copy_cursor_start_of_line, window_copy_cursor_vertical, window_copy_scroll_to_ctx,
};
use super::mode::window_copy_arm_deadline_ctx;

/// Rearms edge scrolling before applying the next vertical step to a current mode.
pub(super) fn window_copy_handle_drag_deadline(command: CommandBorrow<'_>, context: &mut ModeCtx<'_>) {
    if !window_copy_mode_is_current(context) {
        return;
    }
    let state = context.state::<CopyModeState>();
    let direction = {
        let data = state.borrow();
        CopySelection::drag_edge(
            data.position()
                .y,
            data.screen()
                .grid()
                .height(),
        )
    };
    if let Some(upward) = direction {
        window_copy_arm_deadline_ctx(context, DeadlineKind::CopyDrag);
        window_copy_cursor_vertical(command, context, upward, true);
    }
}

/// Starts mouse dragging or anchors a new keyboard character selection.
pub(super) fn window_copy_cmd_begin_selection(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let command = command_state.command();
    let client = command_state.client();
    if let Some(mouse) = command_state
        .mouse_mut()
        .as_deref_mut()
    {
        window_copy_start_drag(command, client, mouse);
        return CopyCommandAction::Move;
    }
    {
        let mut state = command_state
            .state()
            .borrow_mut();
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::None;
        state
            .selection_mut()
            .mode_mut()
            .unit = CopySelectionUnit::Char;
    }
    window_copy_start_selection_ctx(context);
    CopyCommandAction::Redraw
}

/// Stops dragging while retaining the visible selection and rectangular policy.
pub(super) fn window_copy_cmd_stop_selection(
    _context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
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
    state
        .selection_mut()
        .mode_mut()
        .unit = CopySelectionUnit::Char;
    CopyCommandAction::Move
}

/// Clears selection before requesting a full redraw.
pub(super) fn window_copy_cmd_clear_selection(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Redraw
}

/// Swaps character-selection endpoints for odd repeat counts only.
pub(super) fn window_copy_cmd_other_end(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let repeat = context.prefix();
    command_state
        .state()
        .borrow_mut()
        .selection_mut()
        .mode_mut()
        .unit = CopySelectionUnit::Char;
    if !repeat.is_multiple_of(2) {
        CopyCtx::new(command_state.command(), context).copy_other_end();
    }
    CopyCommandAction::Move
}

/// Interprets a selection-unit name and captures session separators before word synchronization.
pub(super) fn window_copy_cmd_selection_mode(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let arguments = command_state.wargs();
    let selection_mode = arguments.string(0);
    if selection_mode.is_none()
        || selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"char"))
        || selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"c"))
    {
        command_state
            .state()
            .borrow_mut()
            .selection_mut()
            .mode_mut()
            .unit = CopySelectionUnit::Char;
        return CopyCommandAction::Move;
    }
    if selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"word"))
        || selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"w"))
    {
        let command = command_state.command();
        let formats = command.formats();
        let owner = OptionOwner::Session(
            command_state
                .session()
                .expect("word selection has a session"),
        );
        let separators = formats
            .options(owner)
            .string(b"word-separators");
        let mut data = command_state
            .state()
            .borrow_mut();
        data.selection_mut()
            .set_word_separators(separators);
        data.selection_mut()
            .mode_mut()
            .unit = CopySelectionUnit::Word;
        drop(data);
        return change_selection_unit(context, command_state, CopySelectionUnit::Word);
    }
    if selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"line"))
        || selection_mode.is_some_and(|value| value.eq_ignore_ascii_case(b"l"))
    {
        return change_selection_unit(context, command_state, CopySelectionUnit::Line);
    }
    CopyCommandAction::Move
}

/// Applies unit-change geometry before projecting the resulting selection.
fn change_selection_unit(
    context: &mut ModeCtx<'_>,
    command: &CopyCommandContext<'_>,
    unit: CopySelectionUnit,
) -> CopyCommandAction {
    let vi_mode = ModeKeys::from(
        context
            .input()
            .options(context.window_owner())
            .number(b"mode-keys"),
    ) == ModeKeys::Vi;
    let update = command
        .state()
        .borrow_mut()
        .select_unit(unit, vi_mode);
    let Some(update) = update else {
        return CopyCommandAction::Move;
    };
    if let Some((column, row)) = update.cursor {
        window_copy_scroll_to_ctx(command.command(), context, column, row, 1);
    }
    if update.update_selection {
        window_copy_set_selection_ctx(context, false, unit == CopySelectionUnit::Word);
    }
    CopyCommandAction::Redraw
}

/// Enables rectangular selection after clearing directional line policy.
pub(super) fn window_copy_cmd_rectangle_on(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    command_state
        .state()
        .borrow_mut()
        .selection_mut()
        .mode_mut()
        .line = CopyLineSelection::None;
    CopyCtx::new(command_state.command(), context).copy_rectangle(true);
    CopyCommandAction::Move
}
/// Disables rectangular selection after clearing directional line policy.
pub(super) fn window_copy_cmd_rectangle_off(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    command_state
        .state()
        .borrow_mut()
        .selection_mut()
        .mode_mut()
        .line = CopyLineSelection::None;
    CopyCtx::new(command_state.command(), context).copy_rectangle(false);
    CopyCommandAction::Move
}
/// Toggles rectangular selection after clearing directional line policy.
pub(super) fn window_copy_cmd_rectangle_toggle(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let enabled = {
        let mut state = command_state
            .state()
            .borrow_mut();
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::None;
        !state
            .selection()
            .mode()
            .rectangle
    };
    CopyCtx::new(command_state.command(), context).copy_rectangle(enabled);
    CopyCommandAction::Move
}

/// Captures logical-line anchors before extending selection by the command prefix.
pub(super) fn window_copy_cmd_select_line(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let mut prefix = context.prefix();
    // Step 1: retain the absolute anchor before moving to the line beginning.
    {
        let mut data = command_state
            .state()
            .borrow_mut();
        let position = data.position();
        let backing = data.backing();
        let absolute_row = data.visible_row(backing.grid(), position.y);
        data.selection_mut()
            .begin_unit(
                CopySelectionUnit::Line,
                Point {
                    x: position.x,
                    y: absolute_row,
                },
            );
    }
    window_copy_cursor_start_of_line(command_state.command(), context);
    // Step 2: preserve logical-line reset boundaries around selection-start effects.
    {
        let mut data = command_state
            .state()
            .borrow_mut();
        let position = data.position();
        let backing = data.backing();
        let absolute_row = data.visible_row(backing.grid(), position.y);
        let selection = data.selection_mut();
        *selection.original_start_mut() = Point {
            x: position.x,
            y: absolute_row,
        };
        selection
            .original_end_mut()
            .y = selection
            .original_start()
            .y;
    }
    window_copy_start_selection_ctx(context);
    window_copy_cursor_end_of_line(command_state.command(), context);
    {
        let mut data = command_state
            .state()
            .borrow_mut();
        let backing = data.backing();
        let absolute_row = data.visible_row(
            backing.grid(),
            data.position()
                .y,
        );
        let line_length = backing
            .grid()
            .line_length(absolute_row);
        *data
            .selection_mut()
            .original_end_mut() = Point {
            x: line_length,
            y: absolute_row,
        };
    }
    // Step 3: extend only after saving the first line's boundaries.
    while prefix > 1 {
        window_copy_cursor_vertical(command_state.command(), context, false, false);
        window_copy_cursor_end_of_line(command_state.command(), context);
        prefix -= 1;
    }
    CopyCommandAction::Redraw
}

/// Captures separators and original word endpoints before extending a word selection.
pub(super) fn window_copy_cmd_select_word(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    // Step 1: install separators before selection synchronization can read them.
    let command = command_state.command();
    let formats = command.formats();
    let owner = OptionOwner::Session(
        command_state
            .session()
            .expect("word selection has a session"),
    );
    let separators = formats
        .options(owner)
        .string(b"word-separators");
    {
        let mut data = command_state
            .state()
            .borrow_mut();
        let position = data.position();
        let backing = data.backing();
        let absolute_row = data.visible_row(backing.grid(), position.y);
        data.selection_mut()
            .begin_unit(
                CopySelectionUnit::Word,
                Point {
                    x: position.x,
                    y: absolute_row,
                },
            );
        data.selection_mut()
            .set_word_separators(separators.clone());
    }
    // Step 2: retain the word beginning before selection-start and word-end movement.
    window_copy_cursor_previous_word(command_state.command(), context, separators.as_bstr(), false);
    let (column, row) = {
        let mut data = command_state
            .state()
            .borrow_mut();
        let position = data.position();
        let backing = data.backing();
        let row = data.visible_row(backing.grid(), position.y);
        *data
            .selection_mut()
            .original_start_mut() = Point {
            x: position.x,
            y: row,
        };
        (position.x, row)
    };
    window_copy_start_selection_ctx(context);
    advance_word_selection(context, command_state, (column, row), separators.as_bstr());
    // Step 3: clamp the anchor in upstream row-then-column order.
    {
        let mut data = command_state
            .state()
            .borrow_mut();
        let position = data.position();
        let backing = data.backing();
        let absolute_row = data.visible_row(backing.grid(), position.y);
        let selection = data.selection_mut();
        *selection.original_end_mut() = Point {
            x: position.x,
            y: absolute_row,
        };
        let end = selection.original_end();
        let anchor = selection.anchor();
        if anchor.y > end.y {
            *selection.anchor_mut() = end;
        } else if anchor.x > end.x {
            selection
                .anchor_mut()
                .x = end.x;
        }
    }
    CopyCommandAction::Redraw
}

/// Distinguishes a one-cell word from a longer word before moving its endpoint.
fn advance_word_selection(
    context: &mut ModeCtx<'_>,
    command: &CopyCommandContext<'_>,
    (column, row): (u32, u32),
    separators: &BStr,
) {
    let (next_word_end, cursor_y) = {
        let data = command
            .state()
            .borrow();
        let backing = data.backing();
        let grid = backing.grid();
        let mut next_column = column + 1;
        let mut next_row = row;
        if grid
            .line(next_row)
            .flags()
            .contains(LineFlags::WRAPPED)
            && next_column > grid.width() - 1
        {
            next_column = 0;
            next_row += 1;
        }
        (
            column >= grid.line_length(row) || grid.in_set(next_column, next_row, GridReader::WHITESPACE) == 0,
            data.position()
                .y,
        )
    };
    if next_word_end {
        window_copy_cursor_next_word_end(command.command(), context, separators, true);
        return;
    }
    window_copy_update_cursor_ctx(context, column, cursor_y);
    if window_copy_update_selection_ctx(context, true, true) {
        let cursor_y = command
            .state()
            .borrow()
            .position()
            .y;
        window_copy_redraw_lines_ctx(context, cursor_y, 1);
    }
}

/// Anchors selection before resolving its styled display projection.
pub(super) fn window_copy_start_selection_ctx(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    state
        .borrow_mut()
        .start_selection();
    window_copy_set_selection_ctx(context, true, false);
}

/// Synchronizes existing selection, repainting word units after projection.
pub(super) fn window_copy_update_selection_ctx(
    context: &mut ModeCtx<'_>,
    may_redraw: bool,
    no_reset: bool,
) -> bool {
    let state = context.state::<CopyModeState>();
    let has_selection = {
        let data = state.borrow();
        data.screen()
            .selection()
            .is_some()
            || data
                .selection()
                .mode()
                .line
                != CopyLineSelection::None
    };
    if !has_selection {
        return false;
    }
    let changed = window_copy_set_selection_ctx(context, may_redraw, no_reset);
    if may_redraw
        && state
            .borrow()
            .selection()
            .mode()
            .unit
            == CopySelectionUnit::Word
    {
        window_copy_redraw_screen_ctx(context);
    }
    changed
}

/// Reprojects stopped selections while retaining their absolute endpoints across viewport changes.
pub(super) fn window_copy_update_selection_view_ctx(
    context: &mut ModeCtx<'_>,
    may_redraw: bool,
    no_reset: bool,
) -> bool {
    let state = context.state::<CopyModeState>();
    let (dragging, endpoints) = {
        let data = state.borrow();
        (
            data.selection()
                .mode()
                .dragging
                != CopyCursorDrag::None,
            (
                data.selection()
                    .start(),
                data.selection()
                    .end(),
            ),
        )
    };
    if dragging {
        return window_copy_update_selection_ctx(context, may_redraw, no_reset);
    }
    let changed = window_copy_update_selection_ctx(context, may_redraw, true);
    if !window_copy_mode_is_current(context) {
        return changed;
    }
    state
        .borrow_mut()
        .selection_mut()
        .restore_endpoints(endpoints.0, endpoints.1);
    changed
}

/// Resolves the current copy/view instance for mouse input.
pub(super) fn mouse_target_mode(command: CommandBorrow<'_>, pane: PaneKey) -> Option<ModeId> {
    command
        .ui()
        .with_pane_ui(pane, |ui| {
            let descriptor = ui.current_mode_descriptor()?;
            if !matches!(descriptor.kind(), ModeKind::Copy | ModeKind::View) {
                return None;
            }
            ui.current_mode_id()
        })
        .flatten()
}

/// Installs TTY drag actions before starting selection and applying the initial update.
pub fn window_copy_start_drag(command: CommandBorrow<'_>, client: Option<ClientKey>, mouse: &mut MouseEvent) {
    // Step 1: resolve the target before installing client actions.
    let Some(client) = client else {
        return;
    };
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
        Some((
            pane.model_key(),
            mouse_target_mode(command, pane.model_key())?,
            pane.mouse_position(mouse, true)?,
        ))
    });
    let Some((pane, mode_id, (column, row))) = target else {
        return;
    };
    // Step 2: end the client borrow before reentrant mode output.
    command
        .clients()
        .with_clients_mut(|clients| {
            let client = clients
                .client_mut(client)
                .expect("drag client is registered");
            client
                .tty_mut()
                .set_drag_update(Some(DragAction::CopyUpdate));
            client
                .tty_mut()
                .set_drag_release(Some(DragAction::CopyRelease));
        });
    Modes::new(command.ui()).with_mode(mode_id, |context| {
        CopyCtx::new(command, context).copy_start_drag(column, row);
    });
    window_copy_drag_update_for_pane(command, pane, mouse);
}

/// Disarms the resolved target's old edge deadline even when mouse coordinates are unusable.
fn window_copy_drag_update_for_pane(command: CommandBorrow<'_>, pane: PaneKey, mouse: &MouseEvent) {
    let mux = command.mux();
    let target = mux.with_registry(|registry| {
        let pane = registry.pane(pane)?;
        Some((mouse_target_mode(command, pane.model_key())?, pane.mouse_position(mouse, false)))
    });
    let Some((mode, position)) = target else {
        return;
    };
    mux.deadlines()
        .disarm(mode.deadline_owner(), DeadlineKind::CopyDrag);
    let Some((column, row)) = position else {
        return;
    };
    Modes::new(command.ui())
        .with_mode(mode, |context| CopyCtx::new(command, context).copy_drag_update(column, row));
}

/// Routes mouse movement to the target copy/view pane without retaining a registry borrow.
pub(crate) fn window_copy_drag_update(command: CommandBorrow<'_>, _client: ClientKey, mouse: &MouseEvent) {
    let target = command
        .mux()
        .with_registry(|registry| {
            registry
                .targets()
                .mouse_pane_target(mouse)
        });
    let Some((pane, _, _)) = target else {
        return;
    };
    window_copy_drag_update_for_pane(command, pane, mouse);
}

/// Applies the final gutter-aware update before stopping selection drag and disarming its deadline.
pub(crate) fn window_copy_drag_release(command: CommandBorrow<'_>, _client: ClientKey, mouse: &MouseEvent) {
    let mux = command.mux();
    let formats = command.formats();
    let target = mux.with_registry(|registry| {
        registry
            .targets()
            .mouse_pane_target(mouse)
    });
    let Some((pane, _, _)) = target else {
        return;
    };
    let mode = mouse_target_mode(command, pane);
    let Some(mode) = mode else {
        return;
    };
    window_copy_dispatch(command, mode, |context| {
        let state = context.state::<CopyModeState>();
        let line_numbers_active = state
            .borrow()
            .line_numbers_active(formats.options(context.window_owner()));
        if line_numbers_active {
            window_copy_drag_update_for_pane(command, pane, mouse);
            if !window_copy_mode_is_current(context) {
                return;
            }
        }
        state
            .borrow_mut()
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::None;
        mux.deadlines()
            .disarm(mode.deadline_owner(), DeadlineKind::CopyDrag);
    });
}

#[cfg(test)]
mod tests {
    mod mouse_mode_target {
        use soma_kernel::pane_id::PaneId;
        use soma_language::args::Args;
        use soma_ui::mode::copy::mode::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE};

        use super::super::*;
        use crate::test_fixtures::root::PaneFixture;

        #[test]
        fn copy_and_view_targets_disappear_on_reset() {
            use soma_runtime::runtime_startup;
            use soma_server::pane_mode;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            for descriptor in [&WINDOW_COPY_MODE, &WINDOW_VIEW_MODE] {
                assert_eq!(mouse_target_mode(core.command_borrow(), pane), None);
                let mut arguments = Args::default();
                assert!(crate::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                    pane,
                    Some(pane),
                    descriptor,
                    None,
                    None,
                    Some(&mut arguments)
                ));
                let target = mouse_target_mode(core.command_borrow(), pane);
                assert!(target.is_some(), "copy/view mode has no mouse target");
                pane_mode::reset_pane(core.server_borrow(), pane);
                assert_eq!(mouse_target_mode(core.command_borrow(), pane), None);
            }
        }

        #[test]
        fn installed_actions_resolve_the_mouse_target_and_replacement_mode_on_each_dispatch() {
            use soma_runtime::runtime_startup;
            use soma_server::pane_mode;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            fixture.parse(b"abcdefghij\r\nabcdefghij");
            let core = fixture.core();
            let pane = fixture.pane();
            let client = core
                .client_borrow()
                .with_clients(|clients| clients.client_keys()[0]);
            let mut mouse = core
                .mux_borrow()
                .with_registry(|registry| {
                    let session = registry
                        .first_session_key()
                        .unwrap();
                    let session = registry
                        .session(session)
                        .unwrap();
                    let link = registry
                        .winlink(
                            session
                                .current_key()
                                .unwrap(),
                        )
                        .unwrap();
                    let window = link
                        .window_key()
                        .unwrap();
                    MouseEvent {
                        valid: true,
                        session_id: Some(session.id()),
                        window_id: Some(
                            registry
                                .window(window)
                                .unwrap()
                                .id(),
                        ),
                        pane_id: Some(
                            registry
                                .pane(pane)
                                .unwrap()
                                .id(),
                        ),
                        x: 1,
                        y: 1,
                        ..MouseEvent::default()
                    }
                });
            let mut args = Args::default();
            assert!(crate::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                Some(pane),
                &WINDOW_COPY_MODE,
                None,
                None,
                Some(&mut args)
            ));
            window_copy_start_drag(core.command_borrow(), Some(client), &mut mouse);
            let (update, release) = core
                .client_borrow()
                .with_clients(|clients| {
                    let tty = clients
                        .client(client)
                        .unwrap()
                        .tty();
                    (
                        tty.drag_update()
                            .unwrap(),
                        tty.drag_release()
                            .unwrap(),
                    )
                });
            assert_eq!(update, DragAction::CopyUpdate);
            assert_eq!(release, DragAction::CopyRelease);
            let previous = mouse_target_mode(core.command_borrow(), pane).unwrap();
            pane_mode::reset_pane(core.server_borrow(), pane);
            assert!(crate::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                Some(pane),
                &WINDOW_COPY_MODE,
                None,
                None,
                Some(&mut args)
            ));
            let current = mouse_target_mode(core.command_borrow(), pane).unwrap();
            assert_ne!(current, previous);
            let state = Modes::new(core.ui_borrow())
                .with_mode(current, |context| context.state::<CopyModeState>())
                .unwrap();
            {
                let mut data = state.borrow_mut();
                data.selection_mut()
                    .mode_mut()
                    .dragging = CopyCursorDrag::EndSelection;
            }
            mouse.x = 5;
            window_copy_drag_update(core.command_borrow(), client, &mouse);
            assert_eq!(
                state
                    .borrow()
                    .position(),
                Point {
                    x: 5,
                    y: 1
                }
            );
            let missing = MouseEvent {
                pane_id: Some(PaneId::new(u32::MAX)),
                ..mouse
            };
            window_copy_drag_release(core.command_borrow(), client, &missing);
            {
                let data = state.borrow();
                assert_eq!(
                    data.selection()
                        .mode()
                        .dragging,
                    CopyCursorDrag::EndSelection
                );
            }
            window_copy_drag_release(core.command_borrow(), client, &mouse);
            let data = state.borrow();
            assert_eq!(
                data.selection()
                    .mode()
                    .dragging,
                CopyCursorDrag::None
            );
        }
    }
}
