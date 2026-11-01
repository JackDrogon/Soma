use soma_ui::mode::copy::copy_jump::CopyJump;
use soma_ui::mode::mode_ctx::ModeCtx;

use super::commands::CopyCommandAction;
use super::copy_command_context::CopyCommandContext;
use super::copy_ctx::CopyCtx;

/// Repeats the saved jump without replacing its direction or target.
pub(super) fn window_copy_cmd_jump_again(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    CopyCtx::new(command.command(), context).copy_repeat_jump(command, false);
    CopyCommandAction::Move
}
/// Repeats the saved jump in reverse without replacing its direction or target.
pub(super) fn window_copy_cmd_jump_reverse(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    CopyCtx::new(command.command(), context).copy_repeat_jump(command, true);
    CopyCommandAction::Move
}
/// Saves the current cursor as a visible absolute mark.
pub(super) fn window_copy_cmd_set_mark(
    _context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    command
        .state()
        .borrow_mut()
        .set_mark();
    CopyCommandAction::Redraw
}
/// Remembers the argument's character and jumps backward by the prefix.
pub(super) fn window_copy_cmd_jump_backward(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    CopyCtx::new(command.command(), context).copy_start_jump(command, CopyJump::Backward);
    CopyCommandAction::Move
}
/// Remembers the argument's character and jumps forward by the prefix.
pub(super) fn window_copy_cmd_jump_forward(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    CopyCtx::new(command.command(), context).copy_start_jump(command, CopyJump::Forward);
    CopyCommandAction::Move
}
/// Remembers the argument's character and jumps just after backward matches.
pub(super) fn window_copy_cmd_jump_to_backward(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    CopyCtx::new(command.command(), context).copy_start_jump(command, CopyJump::ToBackward);
    CopyCommandAction::Move
}
/// Remembers the argument's character and jumps just before forward matches.
pub(super) fn window_copy_cmd_jump_to_forward(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    CopyCtx::new(command.command(), context).copy_start_jump(command, CopyJump::ToForward);
    CopyCommandAction::Move
}
/// Exchanges the cursor and mark before synchronizing selection and repainting.
pub(super) fn window_copy_cmd_jump_to_mark(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    CopyCtx::new(command.command(), context).copy_jump_to_mark();
    CopyCommandAction::Move
}
