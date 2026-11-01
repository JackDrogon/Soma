use soma_command::command_borrow::CommandBorrow;
use soma_kernel::model_key::PaneKey;
use soma_ui::mode::copy::copy_mode_state::CopyModeState;
use soma_ui::mode::copy::copy_render_state::window_copy_redraw_screen_ctx;
use soma_ui::mode::copy::interaction::{CopyLineNumberMode, CopyLineNumberOverride};
use soma_ui::mode::copy::mode::{WINDOW_COPY_MODE, window_copy_with_current_mode};
use soma_ui::mode::mode_ctx::ModeCtx;
use soma_ui::mode::modes::Modes;

use super::commands::CopyCommandAction;
use super::copy_command_context::CopyCommandContext;

/// Toggles position-header visibility before requesting a full repaint.
pub(super) fn window_copy_cmd_toggle_position(
    _context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let mut state = command
        .state()
        .borrow_mut();
    let hide = !state.hides_position();
    state.set_hide_position(hide);
    CopyCommandAction::Redraw
}

/// Forces line numbers on, even when configuration disables them.
pub(super) fn window_copy_cmd_line_numbers_on(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    window_copy_set_line_numbers_ctx(context, true, true);
    CopyCommandAction::Nothing
}

/// Overrides configured line numbers off.
pub(super) fn window_copy_cmd_line_numbers_off(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    window_copy_set_line_numbers_ctx(context, false, false);
    CopyCommandAction::Nothing
}

/// Toggles effective line-number visibility, forcing configured-off numbering when enabled.
pub(super) fn window_copy_cmd_line_numbers_toggle(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let enabled = !command
        .state()
        .borrow()
        .line_numbers_active(
            context
                .input()
                .options(context.window_owner()),
        );
    window_copy_set_line_numbers_ctx(context, enabled, true);
    CopyCommandAction::Nothing
}

/// Applies a nonforcing override only to a pane's current copy mode.
pub fn window_copy_set_line_numbers(command: CommandBorrow<'_>, pane: PaneKey, enabled: bool) {
    if !Modes::new(command.ui()).is_current(pane, &WINDOW_COPY_MODE) {
        return;
    }
    window_copy_with_current_mode(command.ui(), pane, |context| {
        window_copy_set_line_numbers_ctx(context, enabled, false)
    });
}

/// Commits a changed line-number override before repainting without a state borrow.
pub(super) fn window_copy_set_line_numbers_ctx(context: &mut ModeCtx<'_>, enabled: bool, force: bool) {
    // Step 1: resolve the requested override against the live configuration.
    let input = context.input();
    let owner = context.window_owner();
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let active = data.line_numbers_active(input.options(owner));
    let line_numbers = if !enabled {
        CopyLineNumberOverride::Off
    } else if force
        && input
            .options(owner)
            .number(b"copy-mode-line-numbers")
            == CopyLineNumberMode::Off as i64
    {
        CopyLineNumberOverride::Forced
    } else {
        CopyLineNumberOverride::Configured
    };
    if data.line_numbers() == line_numbers && active == enabled {
        return;
    }
    // Step 2: release the read borrow before mutation and reentrant rendering.
    drop(data);
    state
        .borrow_mut()
        .set_line_numbers(line_numbers);
    window_copy_redraw_screen_ctx(context);
}
