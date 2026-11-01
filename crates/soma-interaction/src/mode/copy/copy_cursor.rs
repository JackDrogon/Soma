use std::cell::RefCell;

use bstr::{BStr, ByteSlice};
use soma_command::command_borrow::CommandBorrow;
use soma_config::options::option_owner::OptionOwner;
use soma_kernel::cell::CellFlags;
use soma_kernel::option_choices::ModeKeys;
use soma_mux::mux_effects as soma_mux_mux_effects;
use soma_mux::window::panes::Panes;
use soma_server::mux_effects;
use soma_ui::mode::copy::copy_cursor::{CopyMotion, CopyVerticalMove, window_copy_update_cursor_ctx};
use soma_ui::mode::copy::copy_mode_state::{CopyModeState, MatchingBracketMove};
use soma_ui::mode::copy::copy_render_state::{window_copy_redraw_lines_ctx, window_copy_redraw_screen_ctx};
use soma_ui::mode::copy::copy_search::window_copy_search_marks_ctx;
use soma_ui::mode::copy::interaction::{CopyCursorDrag, CopyRecentreTarget};
use soma_ui::mode::copy::mode::window_copy_mode_is_current;
use soma_ui::mode::mode_ctx::ModeCtx;

use super::commands::CopyCommandAction;
use super::copy_command_context::CopyCommandContext;
use super::copy_ctx::CopyCtx;
use super::copy_selection::{window_copy_update_selection_ctx, window_copy_update_selection_view_ctx};
use super::scroll::window_copy_scroll_lines;

/// Move to the logical line's first non-indentation cell and synchronize selection.
pub(super) fn window_copy_cmd_back_to_indentation(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    CopyCtx::new(command.command(), context).copy_motion(CopyMotion::Indentation, false);
    CopyCommandAction::Move
}

/// Select the bottom visible row before requesting a full redraw.
pub(super) fn window_copy_cmd_bottom_line(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    command
        .state()
        .borrow_mut()
        .move_to_visible_line(CopyRecentreTarget::Bottom);
    window_copy_update_selection_ctx(context, true, false);
    CopyCommandAction::Redraw
}

/// Apply downward cursor steps using the current command prefix.
pub(super) fn window_copy_cmd_cursor_down(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        window_copy_cursor_vertical(command.command(), context, false, false);
    }
    CopyCommandAction::Move
}

/// Cancel at the live-history boundary only after applying all requested steps.
pub(super) fn window_copy_cmd_cursor_down_and_cancel(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let repeat_count = context.prefix();
    let old_row = command
        .state()
        .borrow()
        .position()
        .y;
    for _ in 0..repeat_count {
        window_copy_cursor_vertical(command.command(), context, false, false);
    }
    let state = command
        .state()
        .borrow();
    if old_row
        == state
            .position()
            .y
        && state.history_offset() == 0
    {
        return CopyCommandAction::Cancel;
    }
    CopyCommandAction::Move
}

/// Acquire each prefixed left motion before drawing it.
pub(super) fn window_copy_cmd_cursor_left(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        CopyCtx::new(command.command(), context).copy_motion(CopyMotion::Left, false);
    }
    CopyCommandAction::Move
}

/// Allow full-row right motion only while a rectangular selection is active.
pub(super) fn window_copy_cmd_cursor_right(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        let rectangle_selection = {
            let state = command
                .state()
                .borrow();
            state
                .screen()
                .selection()
                .is_some()
                && state
                    .selection()
                    .mode()
                    .rectangle
        };
        CopyCtx::new(command.command(), context).copy_motion(
            CopyMotion::Right {
                all: rectangle_selection,
            },
            false,
        );
    }
    CopyCommandAction::Move
}

/// Apply upward cursor steps using the current command prefix.
pub(super) fn window_copy_cmd_cursor_up(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        window_copy_cursor_vertical(command.command(), context, true, false);
    }
    CopyCommandAction::Move
}

/// Move to half the pane height before synchronizing selection.
pub(super) fn window_copy_cmd_centre_vertical(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let middle_row = command
        .command()
        .mux()
        .with_registry(|registry| {
            registry
                .pane(context.pane_key())
                .expect("mode pane is registered")
                .size()
                .height
                / 2
        });
    let cursor_x = command
        .state()
        .borrow()
        .position()
        .x;
    window_copy_update_cursor_ctx(context, cursor_x, middle_row);
    window_copy_update_selection_ctx(context, true, false);
    CopyCommandAction::Redraw
}

/// Move to half the pane width before synchronizing selection.
pub(super) fn window_copy_cmd_centre_horizontal(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let middle_column = command
        .command()
        .mux()
        .with_registry(|registry| {
            registry
                .pane(context.pane_key())
                .expect("mode pane is registered")
                .size()
                .width
                / 2
        });
    let cursor_y = command
        .state()
        .borrow()
        .position()
        .y;
    window_copy_update_cursor_ctx(context, middle_column, cursor_y);
    window_copy_update_selection_ctx(context, true, false);
    CopyCommandAction::Redraw
}

/// Apply logical line-end motion under the active key convention.
pub(super) fn window_copy_cmd_end_of_line(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    window_copy_cursor_end_of_line(command.command(), context);
    CopyCommandAction::Move
}

/// Move to live output, then request a full redraw.
pub(super) fn window_copy_cmd_history_bottom(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    CopyCtx::new(command.command(), context).copy_history_edge(false);
    CopyCommandAction::Redraw
}

/// Move to oldest history, then request a full redraw.
pub(super) fn window_copy_cmd_history_top(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    CopyCtx::new(command.command(), context).copy_history_edge(true);
    CopyCommandAction::Redraw
}

/// Select the middle visible row before requesting a full redraw.
pub(super) fn window_copy_cmd_middle_line(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    command
        .state()
        .borrow_mut()
        .move_to_visible_line(CopyRecentreTarget::Middle);
    window_copy_update_selection_ctx(context, true, false);
    CopyCommandAction::Redraw
}

/// Repeat backward bracket matching with the Emacs previous-word fallback.
pub(super) fn window_copy_cmd_previous_matching_bracket(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let mut prefix = context.prefix();
    while prefix != 0 {
        let movement = {
            let data = cs
                .state()
                .borrow();
            let backing = data.backing();
            data.previous_matching_bracket(backing.grid())
        };
        match movement {
            MatchingBracketMove::Position(column, row) => {
                window_copy_scroll_to_ctx(cs.command(), context, column, row, 0)
            }
            MatchingBracketMove::PreviousWord => {
                window_copy_cursor_previous_word(cs.command(), context, b"}])".as_bstr(), true)
            }
            MatchingBracketMove::None => {}
            MatchingBracketMove::NextWordEnd | MatchingBracketMove::ViClosing(_, _) => {
                unreachable!("previous bracket search returned a forward movement")
            }
        }
        prefix -= 1;
    }
    CopyCommandAction::Move
}

/// Repeat forward bracket matching, preserving Vi's closing-bracket restoration rule.
pub(super) fn window_copy_cmd_next_matching_bracket(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let mut prefix = context.prefix();
    while prefix != 0 {
        let movement = {
            let data = cs
                .state()
                .borrow();
            let backing = data.backing();
            data.next_matching_bracket(backing.grid())
        };
        match movement {
            MatchingBracketMove::Position(column, row) => {
                window_copy_scroll_to_ctx(cs.command(), context, column, row, 0)
            }
            MatchingBracketMove::NextWordEnd => {
                window_copy_cursor_next_word_end(cs.command(), context, b"{[(".as_bstr(), false)
            }
            MatchingBracketMove::ViClosing(saved_column, saved_row) => {
                let (column, row) = {
                    let data = cs
                        .state()
                        .borrow();
                    let backing = data.backing();
                    (
                        data.position()
                            .x,
                        data.visible_row(
                            backing.grid(),
                            data.position()
                                .y,
                        ),
                    )
                };
                window_copy_scroll_to_ctx(cs.command(), context, column, row, 0);
                window_copy_cmd_previous_matching_bracket(context, cs);
                let still_on_closing = {
                    let data = cs
                        .state()
                        .borrow();
                    let backing = data.backing();
                    let grid = backing.grid();
                    let column = data
                        .position()
                        .x;
                    let row = data.visible_row(
                        grid,
                        data.position()
                            .y,
                    );
                    let cell = grid.cell(column, row);
                    cell.character
                        .len()
                        == 1
                        && !cell
                            .flags
                            .contains(CellFlags::PADDING)
                        && b"}])".contains(
                            &cell
                                .character
                                .first_byte(),
                        )
                };
                if still_on_closing {
                    window_copy_scroll_to_ctx(cs.command(), context, saved_column, saved_row, 0);
                }
                break;
            }
            MatchingBracketMove::None => {}
            MatchingBracketMove::PreviousWord => {
                unreachable!("next bracket search returned a backward movement")
            }
        }
        prefix -= 1;
    }
    CopyCommandAction::Move
}

/// Repeat forward paragraph motion by the command prefix.
pub(super) fn window_copy_cmd_next_paragraph(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        CopyCtx::new(command.command(), context).copy_paragraph(true);
    }
    CopyCommandAction::Move
}

/// Repeat whitespace-delimited word-start motion.
pub(super) fn window_copy_cmd_next_space(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        CopyCtx::new(command.command(), context).copy_motion(CopyMotion::NextWord(b"".as_bstr()), false);
    }
    CopyCommandAction::Move
}

/// Repeat whitespace-delimited word-end motion.
pub(super) fn window_copy_cmd_next_space_end(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        window_copy_cursor_next_word_end(command.command(), context, b"".as_bstr(), false);
    }
    CopyCommandAction::Move
}

/// Capture session separators before each repeated word-start motion.
pub(super) fn window_copy_cmd_next_word(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let repeat_count = context.prefix();
    let owner = OptionOwner::Session(
        command
            .session()
            .expect("word motion has a session"),
    );
    let separators = command
        .command()
        .formats()
        .options(owner)
        .string(b"word-separators");
    for _ in 0..repeat_count {
        CopyCtx::new(command.command(), context).copy_motion(CopyMotion::NextWord(separators.as_bstr()), false);
    }
    CopyCommandAction::Move
}

/// Capture session separators before repeated word-end motion.
pub(super) fn window_copy_cmd_next_word_end(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let repeat_count = context.prefix();
    let owner = OptionOwner::Session(
        command
            .session()
            .expect("word motion has a session"),
    );
    let separators = command
        .command()
        .formats()
        .options(owner)
        .string(b"word-separators");
    for _ in 0..repeat_count {
        window_copy_cursor_next_word_end(command.command(), context, separators.as_bstr(), false);
    }
    CopyCommandAction::Move
}

/// Repeat backward paragraph motion by the command prefix.
pub(super) fn window_copy_cmd_previous_paragraph(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        CopyCtx::new(command.command(), context).copy_paragraph(false);
    }
    CopyCommandAction::Move
}

/// Repeat backward whitespace-delimited word-start motion.
pub(super) fn window_copy_cmd_previous_space(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    for _ in 0..context.prefix() {
        window_copy_cursor_previous_word(command.command(), context, b"".as_bstr(), true);
    }
    CopyCommandAction::Move
}

/// Capture session separators before repeated backward word motion.
pub(super) fn window_copy_cmd_previous_word(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let repeat_count = context.prefix();
    let owner = OptionOwner::Session(
        command
            .session()
            .expect("word motion has a session"),
    );
    let separators = command
        .command()
        .formats()
        .options(owner)
        .string(b"word-separators");
    for _ in 0..repeat_count {
        window_copy_cursor_previous_word(command.command(), context, separators.as_bstr(), true);
    }
    CopyCommandAction::Move
}

/// Move to the logical line start and synchronize selection.
pub(super) fn window_copy_cmd_start_of_line(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    window_copy_cursor_start_of_line(command.command(), context);
    CopyCommandAction::Move
}

/// Select the top visible row before requesting a full redraw.
pub(super) fn window_copy_cmd_top_line(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    command
        .state()
        .borrow_mut()
        .move_to_visible_line(CopyRecentreTarget::Top);
    window_copy_update_selection_ctx(context, true, false);
    CopyCommandAction::Redraw
}

/// Ignore empty goto-line text, otherwise interpret it under the current numbering policy.
pub(super) fn window_copy_cmd_goto_line(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let arguments = command.wargs();
    let line = arguments
        .string(0)
        .expect("goto-line has one argument");
    if !line.is_empty() {
        CopyCtx::new(command.command(), context).copy_goto_line(line);
    }
    CopyCommandAction::Move
}

/// Move to the next prompt or, with `-o`, output-start row.
pub(super) fn window_copy_cmd_next_prompt(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let arguments = command.wargs();
    CopyCtx::new(command.command(), context).copy_prompt(true, arguments.flag_count(b'o') != 0);
    CopyCommandAction::Move
}

/// Move to the previous prompt or, with `-o`, output-start row.
pub(super) fn window_copy_cmd_previous_prompt(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    let arguments = command.wargs();
    CopyCtx::new(command.command(), context).copy_prompt(false, arguments.flag_count(b'o') != 0);
    CopyCommandAction::Move
}

/// Cycle recenter policy while preserving the absolute cursor and selection endpoints.
pub(super) fn window_copy_cmd_recentre_top_bottom(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    // Step 1: capture the old view before applying the selected recenter scroll.
    let (cursor_y, old_scroll, scroll_up, count) = {
        let mut data = command
            .state()
            .borrow_mut();
        let (scroll_up, count) = data.recentre_scroll();
        (
            data.position()
                .y,
            data.history_offset(),
            scroll_up,
            count,
        )
    };
    if count != 0 {
        window_copy_scroll_lines(command.command(), context, scroll_up, count);
    }
    // Step 2: restore the absolute cursor before projecting selection into the new viewport.
    command
        .state()
        .borrow_mut()
        .restore_recentred_cursor(cursor_y, old_scroll);
    window_copy_update_selection_view_ctx(context, false, false);
    CopyCommandAction::Redraw
}

/// Scroll to backing coordinates, rescanning and repainting only when requested.
pub(super) fn window_copy_scroll_to_ctx(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    column: u32,
    row: u32,
    no_redraw: i32,
) {
    // Step 1: update the model before scanning its new viewport.
    let state = context.state::<CopyModeState>();
    let (scroll_changed, search_regex) = {
        let mut data = state.borrow_mut();
        let scroll_changed = data.scroll_to(column, row);
        let search_regex = if no_redraw == 0 {
            data.search()
                .rescan_regex()
        } else {
            None
        };
        (scroll_changed, search_regex)
    };
    if let Some(search_regex) = search_regex {
        window_copy_search_marks_ctx(context, None, search_regex, true);
        if !window_copy_mode_is_current(context) {
            return;
        }
    }
    // Step 2: synchronize selection before exposing the scrollbar and repainting.
    window_copy_update_selection_ctx(context, true, false);
    if scroll_changed {
        let mut fx = soma_mux_mux_effects::MuxEffects::new();
        Panes::new(command.mux()).show_scrollbar(context.pane_key(), true, &mut fx);
        mux_effects::flush(command.server(), &mut fx);
    }
    if no_redraw == 0 {
        window_copy_redraw_screen_ctx(context);
    }
}

/// Acquire the start of a wrapped logical line.
pub(super) fn window_copy_cursor_start_of_line(command: CommandBorrow<'_>, context: &mut ModeCtx<'_>) {
    CopyCtx::new(command, context).copy_motion(CopyMotion::LineStart, false);
}

/// Acquire the logical line end under the active selection rules.
pub(super) fn window_copy_cursor_end_of_line(command: CommandBorrow<'_>, context: &mut ModeCtx<'_>) {
    CopyCtx::new(command, context).copy_motion(CopyMotion::LineEnd, false);
}

/// Move or scroll one row, preserving preferred columns and whole-line endpoints.
pub(super) fn window_copy_cursor_vertical(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    upward: bool,
    scroll_only: bool,
) {
    // Step 1: retain the active endpoint before compensating Vi scrolling.
    let vi_mode = ModeKeys::from(
        context
            .input()
            .options(context.window_owner())
            .number(b"mode-keys"),
    ) == ModeKeys::Vi;
    let state = context.state::<CopyModeState>();
    let (has_rectangle_selection, swap_end) = state
        .borrow_mut()
        .prepare_vertical_move(upward);
    if swap_end {
        CopyCtx::new(command, context).copy_other_end();
    }
    if scroll_only
        && vi_mode
        && state
            .borrow()
            .selection()
            .mode()
            .dragging
            == CopyCursorDrag::None
    {
        let cursor = state
            .borrow()
            .scroll_cursor(upward);
        if let Some((cursor_x, cursor_y)) = cursor {
            window_copy_update_cursor_ctx(context, cursor_x, cursor_y);
        }
    }
    // Step 2: apply the viewport-edge scroll or cursor move before selection repaint.
    let movement = state
        .borrow_mut()
        .vertical_move(upward, scroll_only, has_rectangle_selection);
    let needs_redraw = match movement {
        CopyVerticalMove::Scroll => {
            window_copy_scroll_lines(command, context, !upward, 1);
            scroll_only
        }
        CopyVerticalMove::Cursor(column, row) => {
            window_copy_update_cursor_ctx(context, column, row);
            window_copy_update_selection_ctx(context, true, false)
        }
    };
    if needs_redraw {
        let redraw = state
            .borrow()
            .vertical_redraw(upward);
        if let Some((start, count)) = redraw {
            window_copy_redraw_lines_ctx(context, start, count);
        }
    }
    // Step 3: correct short-line columns before enforcing the whole-line endpoint.
    if !has_rectangle_selection {
        let correction = {
            let data = state.borrow();
            let backing = data.backing();
            data.vertical_correction(backing.grid())
        };
        if let Some((cursor_x, cursor_y)) = correction {
            apply_vertical_cursor_correction(context, &state, cursor_x, cursor_y);
        }
    }
    let line_selection_cursor = {
        let data = state.borrow();
        let backing = data.backing();
        data.line_selection_cursor(backing.grid())
    };
    if let Some((cursor_x, cursor_y)) = line_selection_cursor {
        apply_vertical_cursor_correction(context, &state, cursor_x, cursor_y);
    }
}

/// Correct a vertical endpoint before conditionally repainting its selection row.
fn apply_vertical_cursor_correction(
    context: &mut ModeCtx<'_>,
    state: &RefCell<CopyModeState>,
    column: u32,
    row: u32,
) {
    window_copy_update_cursor_ctx(context, column, row);
    if window_copy_update_selection_ctx(context, true, false) {
        let row = state
            .borrow()
            .position()
            .y;
        window_copy_redraw_lines_ctx(context, row, 1);
    }
}

/// Acquire the next word end while optionally retaining unit anchors.
pub(super) fn window_copy_cursor_next_word_end(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    separators: &BStr,
    no_reset: bool,
) {
    CopyCtx::new(command, context).copy_motion(CopyMotion::NextWordEnd(separators), no_reset);
}

/// Acquire the previous word boundary under the starting-word rule.
pub(super) fn window_copy_cursor_previous_word(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    separators: &BStr,
    already: bool,
) {
    CopyCtx::new(command, context).copy_motion(
        CopyMotion::PreviousWord {
            separators,
            already,
        },
        false,
    );
}
