use std::cell::RefCell;

use bstr::{BString, ByteSlice};
use soma_command::command_borrow::CommandBorrow;
use soma_emulator::screen::screen::Screen;
use soma_emulator::screen_write::message_units::screen_write_strlen;
use soma_emulator::screen_write::screen_writer::ScreenWriter;
use soma_kernel::cell::GRID_DEFAULT_CELL;
use soma_kernel::option_choices::ModeKeys;
use soma_platform::log::log_bytes::LogBytes;
use soma_text::c_string::c_string_bytes;
use soma_ui::mode::copy::copy_mode_state::CopyModeState;
use soma_ui::mode::copy::copy_render_state::window_copy_redraw_screen_ctx;
use soma_ui::mode::copy::copy_search::{
    CopySearch, initial_search_target, position_search_cursor, window_copy_clear_marks_ctx,
};
use soma_ui::mode::copy::copy_search_pattern::CopySearchPattern;
use soma_ui::mode::copy::interaction::{CopySearchOrJump, SearchDirection};
use soma_ui::mode::copy::mode::window_copy_mode_is_current;
use soma_ui::mode::mode_ctx::ModeCtx;

use super::commands::CopyCommandAction;
use super::copy_command_context::CopyCommandContext;
use super::copy_cursor::window_copy_scroll_to_ctx;

/// Expands search text before remembering repeat policy and applying the command prefix.
fn run_search_command(
    context: &mut ModeCtx<'_>,
    command: &CopyCommandContext<'_>,
    direction: SearchDirection,
    regex: bool,
) -> CopyCommandAction {
    let repetitions = context.prefix();
    if !command.expand_search_string(context) {
        return CopyCommandAction::Move;
    }
    let kind = if direction == SearchDirection::Forward {
        CopySearchOrJump::SearchDown
    } else {
        CopySearchOrJump::SearchUp
    };
    let ready = command
        .state()
        .borrow_mut()
        .search_mut()
        .begin_search(kind, regex);
    if ready {
        for _ in 0..repetitions {
            window_copy_search_ctx(command.command(), context, direction, regex);
        }
    }
    CopyCommandAction::Move
}

/// Repeats only remembered searches, optionally reversing the saved direction.
fn repeat_last_search(
    context: &mut ModeCtx<'_>,
    command: &CopyCommandContext<'_>,
    reverse: bool,
) -> CopyCommandAction {
    let repetitions = context.prefix();
    let (direction, regex) = {
        let state = command
            .state()
            .borrow();
        let search = state.search();
        let direction = match (search.last_search(), reverse) {
            (Some((_, CopySearchOrJump::SearchUp, _)), false)
            | (Some((_, CopySearchOrJump::SearchDown, _)), true) => SearchDirection::Backward,
            (Some((_, CopySearchOrJump::SearchDown, _)), false)
            | (Some((_, CopySearchOrJump::SearchUp, _)), true) => SearchDirection::Forward,
            _ => return CopyCommandAction::Move,
        };
        (direction, search.regex())
    };
    for _ in 0..repetitions {
        window_copy_search_ctx(command.command(), context, direction, regex);
    }
    CopyCommandAction::Move
}

/// Restores the incremental origin before interpreting the direction prefix and running literal search.
fn run_incremental_search(
    context: &mut ModeCtx<'_>,
    command: &CopyCommandContext<'_>,
    direction: SearchDirection,
) -> CopyCommandAction {
    // Step 1: decode the argument before updating the incremental origin.
    let argument = command
        .wargs()
        .string(0)
        .expect("incremental search has one argument");
    let (prefix, text) = match argument.split_first() {
        Some((&prefix, text)) => (prefix, text),
        None => (0, b"".as_slice()),
    };
    let name = if direction == SearchDirection::Forward {
        "window_copy_cmd_search_forward_incremental"
    } else {
        "window_copy_cmd_search_backward_incremental"
    };
    soma_platform::log_debug!("{name}: {}", LogBytes::new(argument));
    let vi_mode = ModeKeys::from(
        context
            .input()
            .options(context.window_owner())
            .number(b"mode-keys"),
    ) == ModeKeys::Vi;
    let restored_origin = {
        let mut state = command
            .state()
            .borrow_mut();
        let changed = state
            .search()
            .text()
            .is_some_and(|previous| previous != text);
        state.prepare_incremental_search(changed, vi_mode)
    };
    let action = if restored_origin {
        CopyCommandAction::Redraw
    } else {
        CopyCommandAction::Move
    };
    if text.is_empty() {
        window_copy_clear_marks_ctx(context);
        return CopyCommandAction::Redraw;
    }
    // Step 2: retain the old search direction until the new search actually runs.
    let direction = match prefix {
        b'=' => direction,
        b'+' => SearchDirection::Forward,
        b'-' => SearchDirection::Backward,
        _ => return action,
    };
    {
        let mut state = command
            .state()
            .borrow_mut();
        let previous_direction = state
            .search()
            .direction();
        let kind = if direction == SearchDirection::Forward {
            CopySearchOrJump::SearchDown
        } else {
            CopySearchOrJump::SearchUp
        };
        state
            .search_mut()
            .remember_search(BString::from(c_string_bytes(text)), kind, previous_direction, false);
    }
    if !window_copy_search_ctx(command.command(), context, direction, false) {
        return CopyCommandAction::Redraw;
    }
    action
}

/// Repeats the saved search direction.
pub(super) fn window_copy_cmd_search_again(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    repeat_last_search(context, command, false)
}
/// Repeats the opposite saved search direction.
pub(super) fn window_copy_cmd_search_reverse(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    repeat_last_search(context, command, true)
}
/// Starts backward regular-expression search.
pub(super) fn window_copy_cmd_search_backward(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    run_search_command(context, command, SearchDirection::Backward, true)
}
/// Starts backward literal search.
pub(super) fn window_copy_cmd_search_backward_text(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    run_search_command(context, command, SearchDirection::Backward, false)
}
/// Starts forward regular-expression search.
pub(super) fn window_copy_cmd_search_forward(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    run_search_command(context, command, SearchDirection::Forward, true)
}
/// Starts forward literal search.
pub(super) fn window_copy_cmd_search_forward_text(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    run_search_command(context, command, SearchDirection::Forward, false)
}
/// Interprets incremental search with backward as its default direction.
pub(super) fn window_copy_cmd_search_backward_incremental(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    run_incremental_search(context, command, SearchDirection::Backward)
}
/// Interprets incremental search with forward as its default direction.
pub(super) fn window_copy_cmd_search_forward_incremental(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    run_incremental_search(context, command, SearchDirection::Forward)
}

/// Remembers search policy, renders its pattern, then applies matching and cursor placement.
pub(super) fn window_copy_search_ctx(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    direction: SearchDirection,
    regex: bool,
) -> bool {
    // Step 1: commit direction and scan policy before constructing the pattern screen.
    let ui = command.ui();
    let formats = command.formats();
    let state = context.state::<CopyModeState>();
    let search = {
        let data = state.borrow();
        data.search()
            .text()
            .expect("search text initialized")
            .to_owned()
    };
    let regex = regex
        && search
            .iter()
            .any(|byte| b"^$*+()?[].\\".contains(byte));
    let same_search = ui
        .with_pane_ui(context.pane_key(), |ui| ui.search() == (Some(search.as_bstr()), regex))
        .unwrap_or(false);
    let Some(visible_only) = state
        .borrow_mut()
        .search_mut()
        .prepare_search(direction, same_search)
    else {
        return false;
    };
    ui.with_pane_ui_mut(context.pane_key(), |ui| {
        if ui.search() != (Some(search.as_bstr()), regex) {
            ui.set_search(Some(search.clone()), regex);
        }
    });
    // Step 2: render text once for consistent literal and regex cell widths.
    let search_width = screen_write_strlen(formats.widths(), |out| out.bytes(&search)) as u32;
    if search_width == 0 {
        return false;
    }
    let mut search_screen = Screen::default();
    search_screen.init(ui.screen_resources(), search_width, 1, 0);
    ui.with_writer(|borrow| {
        let mut writer = ScreenWriter::start(borrow, &mut search_screen);
        writer.nputs_bytes(-1, &GRID_DEFAULT_CELL, &search);
        writer.finish();
    });
    let owner = context.window_owner();
    let wrap_search = formats
        .options(owner)
        .number(b"wrap-search")
        != 0;
    let mode_keys = ModeKeys::from(
        formats
            .options(owner)
            .number(b"mode-keys"),
    );
    let Some(mut pattern) = CopySearchPattern::new(search_screen.grid(), &search, regex) else {
        window_copy_redraw_screen_ctx(context);
        return false;
    };
    // Step 3: keep the pattern alive until matching and cursor placement have completed.
    search_with_pattern(
        command,
        context,
        &state,
        &mut pattern,
        (direction, mode_keys),
        visible_only,
        wrap_search,
    )
}

/// Applies matching, mark generation, overlap retry and final key-mode cursor placement in order.
fn search_with_pattern(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    state: &RefCell<CopyModeState>,
    pattern: &mut CopySearchPattern<'_>,
    (direction, mode_keys): (SearchDirection, ModeKeys),
    visible_only: bool,
    wrap_search: bool,
) -> bool {
    // Step 1: even a miss updates full-history counts when requested.
    let forward = direction == SearchDirection::Forward;
    let (end_line, target) = initial_search_target(&state.borrow(), pattern, forward, mode_keys, wrap_search);
    let Some((found_column, found_row)) = target else {
        if !visible_only {
            state
                .borrow_mut()
                .scan_backing_search_marks(pattern, false);
        }
        window_copy_redraw_screen_ctx(context);
        return false;
    };
    window_copy_scroll_to_ctx(command, context, found_column, found_row, 1);
    if !window_copy_mode_is_current(context) {
        return true;
    }
    state
        .borrow_mut()
        .scan_backing_search_marks(pattern, visible_only);
    if !window_copy_mode_is_current(context) {
        return true;
    }
    // Step 2: skip overlapping highlight identities before final cursor placement.
    let overlap_target = {
        let data = state.borrow();
        let backing = data.backing();
        let grid = backing.grid();
        let search = data.search();
        let position = data.position();
        let offset = data.history_offset();
        let mut column = position.x;
        let mut row = grid.history_size() - offset + position.y;
        let current_mark = CopySearch::mark_index(grid, offset, column, row);
        let overlapping = match current_mark {
            Some(index) if forward && index > 0 && search.has_marks() => {
                search.marks_cover(index as usize - 1..=index as usize)
            }
            _ => false,
        };
        if overlapping {
            search.move_after_search_mark(grid, offset, &mut column, &mut row, wrap_search);
            pattern.jump(grid, (column, row), end_line, forward, wrap_search)
        } else {
            None
        }
    };
    if let Some((overlap_column, overlap_row)) = overlap_target {
        window_copy_scroll_to_ctx(command, context, overlap_column, overlap_row, 1);
        if !window_copy_mode_is_current(context) {
            return true;
        }
    }
    // Step 3: set the count index at the match start and apply the key-mode cursor convention.
    position_search_cursor(&mut state.borrow_mut(), forward, mode_keys, wrap_search);
    window_copy_redraw_screen_ctx(context);
    true
}
