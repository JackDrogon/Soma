use super::copy_argument_spec::CopyArgumentSpec;
use super::copy_argument_spec::parse_copy;
use super::copy_command_context::CopyCommandContext;
use super::copy_ctx::CopyCtx;
use super::copy_cursor::{
    window_copy_cmd_back_to_indentation, window_copy_cmd_bottom_line, window_copy_cmd_centre_horizontal,
    window_copy_cmd_centre_vertical, window_copy_cmd_cursor_down, window_copy_cmd_cursor_down_and_cancel,
    window_copy_cmd_cursor_left, window_copy_cmd_cursor_right, window_copy_cmd_cursor_up,
    window_copy_cmd_end_of_line, window_copy_cmd_goto_line, window_copy_cmd_history_bottom,
    window_copy_cmd_history_top, window_copy_cmd_middle_line, window_copy_cmd_next_matching_bracket,
    window_copy_cmd_next_paragraph, window_copy_cmd_next_prompt, window_copy_cmd_next_space,
    window_copy_cmd_next_space_end, window_copy_cmd_next_word, window_copy_cmd_next_word_end,
    window_copy_cmd_previous_matching_bracket, window_copy_cmd_previous_paragraph,
    window_copy_cmd_previous_prompt, window_copy_cmd_previous_space, window_copy_cmd_previous_word,
    window_copy_cmd_recentre_top_bottom, window_copy_cmd_start_of_line, window_copy_cmd_top_line,
};
use super::copy_jump::{
    window_copy_cmd_jump_again, window_copy_cmd_jump_backward, window_copy_cmd_jump_forward,
    window_copy_cmd_jump_reverse, window_copy_cmd_jump_to_backward, window_copy_cmd_jump_to_forward,
    window_copy_cmd_jump_to_mark, window_copy_cmd_set_mark,
};
use super::copy_output::{
    window_copy_cmd_append_selection, window_copy_cmd_append_selection_and_cancel,
    window_copy_cmd_copy_end_of_line, window_copy_cmd_copy_end_of_line_and_cancel, window_copy_cmd_copy_line,
    window_copy_cmd_copy_line_and_cancel, window_copy_cmd_copy_output, window_copy_cmd_copy_pipe,
    window_copy_cmd_copy_pipe_and_cancel, window_copy_cmd_copy_pipe_end_of_line,
    window_copy_cmd_copy_pipe_end_of_line_and_cancel, window_copy_cmd_copy_pipe_line,
    window_copy_cmd_copy_pipe_line_and_cancel, window_copy_cmd_copy_pipe_no_clear,
    window_copy_cmd_copy_pipe_output, window_copy_cmd_copy_selection, window_copy_cmd_copy_selection_and_cancel,
    window_copy_cmd_copy_selection_no_clear, window_copy_cmd_open_output, window_copy_cmd_open_selection,
    window_copy_cmd_pipe, window_copy_cmd_pipe_and_cancel, window_copy_cmd_pipe_no_clear,
    window_copy_cmd_pipe_output, window_copy_cmd_select_output,
};
use super::copy_render_state::{
    window_copy_cmd_line_numbers_off, window_copy_cmd_line_numbers_on, window_copy_cmd_line_numbers_toggle,
    window_copy_cmd_toggle_position,
};
use super::copy_search::{
    window_copy_cmd_search_again, window_copy_cmd_search_backward, window_copy_cmd_search_backward_incremental,
    window_copy_cmd_search_backward_text, window_copy_cmd_search_forward,
    window_copy_cmd_search_forward_incremental, window_copy_cmd_search_forward_text,
    window_copy_cmd_search_reverse,
};
use super::copy_selection::{
    window_copy_cmd_begin_selection, window_copy_cmd_clear_selection, window_copy_cmd_other_end,
    window_copy_cmd_rectangle_off, window_copy_cmd_rectangle_on, window_copy_cmd_rectangle_toggle,
    window_copy_cmd_select_line, window_copy_cmd_select_word, window_copy_cmd_selection_mode,
    window_copy_cmd_stop_selection,
};
use super::scroll::{
    window_copy_cmd_halfpage_down, window_copy_cmd_halfpage_down_and_cancel, window_copy_cmd_halfpage_up,
    window_copy_cmd_page_down, window_copy_cmd_page_down_and_cancel, window_copy_cmd_page_up,
    window_copy_cmd_refresh_now, window_copy_cmd_refresh_off, window_copy_cmd_refresh_on,
    window_copy_cmd_refresh_toggle, window_copy_cmd_scroll_bottom, window_copy_cmd_scroll_down,
    window_copy_cmd_scroll_down_and_cancel, window_copy_cmd_scroll_exit_off, window_copy_cmd_scroll_exit_on,
    window_copy_cmd_scroll_exit_toggle, window_copy_cmd_scroll_middle, window_copy_cmd_scroll_to_mouse,
    window_copy_cmd_scroll_top, window_copy_cmd_scroll_up,
};
use crate::command::CommandBorrow;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{ClientError, Error, Message};
use crate::kernel::mouse::mouse_button::{BUTTON_MASK, WHEEL_DOWN, WHEEL_UP};
use crate::kernel::option_choices::ModeKeys;
use crate::ui::mode::copy::CopyModeState;
use crate::ui::mode::copy::copy_render_state::{window_copy_redraw_lines_ctx, window_copy_redraw_screen_ctx};
use crate::ui::mode::copy::copy_search::window_copy_clear_marks_ctx;
use crate::ui::mode::copy::mode::window_copy_mode_is_current;
use crate::ui::mode::{ModeCtx, Modes, descriptor::ModeCommandArgs, id::ModeId};
use crate::ui::status::status_message_plain;
use std::cell::RefCell;
use std::ffi::CStr;
use std::rc::Rc;
use std::time::Duration;

/// Search-highlight clearing policy applied after a non-search command completes.
/// Mirrors `enum window_copy_cmd_clear`; Emacs-only clearing preserves Vi highlights.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CopyCommandClear {
    Always,
    Never,
    EmacsOnly,
}
impl CopyCommandClear {
    const WINDOW_COPY_CMD_CLEAR_ALWAYS: Self = Self::Always;
    const WINDOW_COPY_CMD_CLEAR_NEVER: Self = Self::Never;
    const WINDOW_COPY_CMD_CLEAR_EMACS_ONLY: Self = Self::EmacsOnly;
}
/// Immutable command metadata coupling argument grammar, read-only permission and completion policy.
/// Mirrors tmux's copy command table entry; handlers return the action consumed by the dispatcher.
pub(super) struct CopyCommand {
    name: &'static CStr,
    args: CopyArgumentSpec,
    readonly: bool,
    clear: CopyCommandClear,
    handler: fn(&mut ModeCtx<'_>, &mut CopyCommandContext<'_>) -> CopyCommandAction,
}

/// The command dispatcher’s remaining work after a copy-mode handler has performed its own side effects.
/// Mirrors `enum window_copy_cmd_action`; cancellation resets the mode, while redraw requests a full repaint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CopyCommandAction {
    /// Request no additional repaint after the handler's own drawing.
    Nothing,
    /// Repaint the position/header row; clearing search marks can promote this to a full redraw.
    Move,
    Redraw,
    Cancel,
}

pub(super) const WINDOW_COPY_DRAG_REPEAT_TIME: Duration = Duration::from_micros(50000);
pub(super) const WINDOW_COPY_REFRESH_INTERVAL: Duration = Duration::from_micros(50000);

/// Request mode cancellation by the dispatcher without changing state here.
/// Port of `window_copy_cmd_cancel()`.
pub(super) fn window_copy_cmd_cancel(
    _context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCommandAction::Cancel
}

// Keep each command's original argument template and handler together while
// turning the translated pointer table into immutable Rust metadata.
macro_rules! copy_commands {
    ($(
        CopyCommandSpec {
            command: $name:literal,
            minargs: $minargs:expr,
            maxargs: $maxargs:expr,
            args: $args:expr,
            flags: $flags:expr,
            clear: $clear:expr,
            f: Some($handler:ident $(,)?),
        },
    )*) => {
        [$(CopyCommand {
            name: match CStr::from_bytes_with_nul($name) {
                Ok(name) => name,
                Err(_) => panic!("copy command name must be NUL terminated"),
            },
            args: $args,
            readonly: $flags != 0,
            clear: $clear,
            handler: $handler,
        },)*]
    };
}

/// Fixed copy-mode command grammar, permissions and handler policy, in upstream lookup order.
/// Port of `window_copy_cmd_table`; this data table deliberately keeps each command's metadata together.
static WINDOW_COPY_CMD_TABLE: [CopyCommand; 106] = copy_commands![
    CopyCommandSpec {
        command: b"append-selection\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_append_selection),
    },
    CopyCommandSpec {
        command: b"append-selection-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_append_selection_and_cancel),
    },
    CopyCommandSpec {
        command: b"back-to-indentation\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_back_to_indentation),
    },
    CopyCommandSpec {
        command: b"begin-selection\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_begin_selection),
    },
    CopyCommandSpec {
        command: b"bottom-line\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_bottom_line),
    },
    CopyCommandSpec {
        command: b"cancel\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_cancel,),
    },
    CopyCommandSpec {
        command: b"clear-selection\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_clear_selection),
    },
    CopyCommandSpec {
        command: b"copy-end-of-line\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"CP",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_end_of_line),
    },
    CopyCommandSpec {
        command: b"copy-end-of-line-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"CP",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_end_of_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-pipe-end-of-line\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"CP",
            lower: 0,
            upper: 2,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_end_of_line),
    },
    CopyCommandSpec {
        command: b"copy-pipe-end-of-line-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"CP",
            lower: 0,
            upper: 2,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_end_of_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-line\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"CP",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_line),
    },
    CopyCommandSpec {
        command: b"copy-line-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"CP",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-pipe-line\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"CP",
            lower: 0,
            upper: 2,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_line),
    },
    CopyCommandSpec {
        command: b"copy-pipe-line-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"CP",
            lower: 0,
            upper: 2,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-pipe-no-clear\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"CP",
            lower: 0,
            upper: 2,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_copy_pipe_no_clear),
    },
    CopyCommandSpec {
        command: b"copy-pipe\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"CP",
            lower: 0,
            upper: 2,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe),
    },
    CopyCommandSpec {
        command: b"copy-pipe-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"CP",
            lower: 0,
            upper: 2,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-selection-no-clear\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"CP",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_copy_selection_no_clear),
    },
    CopyCommandSpec {
        command: b"copy-pipe-output\0",
        minargs: 0,
        maxargs: 2,
        args: CopyArgumentSpec {
            template: c"aCP",
            lower: 0,
            upper: 2,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_output),
    },
    CopyCommandSpec {
        command: b"copy-output\0",
        minargs: 0,
        maxargs: 1,
        args: CopyArgumentSpec {
            template: c"aCP",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_output),
    },
    CopyCommandSpec {
        command: b"copy-selection\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"CP",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_selection),
    },
    CopyCommandSpec {
        command: b"copy-selection-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"CP",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_selection_and_cancel),
    },
    CopyCommandSpec {
        command: b"cursor-down\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_down),
    },
    CopyCommandSpec {
        command: b"cursor-down-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_cursor_down_and_cancel),
    },
    CopyCommandSpec {
        command: b"cursor-left\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_left),
    },
    CopyCommandSpec {
        command: b"cursor-right\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_right),
    },
    CopyCommandSpec {
        command: b"cursor-up\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_up),
    },
    CopyCommandSpec {
        command: b"cursor-centre-vertical\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_centre_vertical),
    },
    CopyCommandSpec {
        command: b"cursor-centre-horizontal\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_centre_horizontal),
    },
    CopyCommandSpec {
        command: b"end-of-line\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_end_of_line),
    },
    CopyCommandSpec {
        command: b"goto-line\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 1,
            upper: 1,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_goto_line),
    },
    CopyCommandSpec {
        command: b"halfpage-down\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_halfpage_down),
    },
    CopyCommandSpec {
        command: b"halfpage-down-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_halfpage_down_and_cancel),
    },
    CopyCommandSpec {
        command: b"halfpage-up\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_halfpage_up),
    },
    CopyCommandSpec {
        command: b"history-bottom\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_history_bottom),
    },
    CopyCommandSpec {
        command: b"history-top\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_history_top),
    },
    CopyCommandSpec {
        command: b"jump-again\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_again),
    },
    CopyCommandSpec {
        command: b"jump-backward\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 1,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_backward),
    },
    CopyCommandSpec {
        command: b"jump-forward\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 1,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_forward),
    },
    CopyCommandSpec {
        command: b"jump-reverse\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_reverse),
    },
    CopyCommandSpec {
        command: b"jump-to-backward\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 1,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_to_backward),
    },
    CopyCommandSpec {
        command: b"jump-to-forward\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 1,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_to_forward),
    },
    CopyCommandSpec {
        command: b"jump-to-mark\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_jump_to_mark),
    },
    CopyCommandSpec {
        command: b"line-numbers-on\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_line_numbers_on),
    },
    CopyCommandSpec {
        command: b"line-numbers-off\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_line_numbers_off),
    },
    CopyCommandSpec {
        command: b"line-numbers-toggle\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_line_numbers_toggle),
    },
    CopyCommandSpec {
        command: b"next-prompt\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"o",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_next_prompt),
    },
    CopyCommandSpec {
        command: b"previous-prompt\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"o",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_previous_prompt),
    },
    CopyCommandSpec {
        command: b"middle-line\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_middle_line),
    },
    CopyCommandSpec {
        command: b"next-matching-bracket\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_next_matching_bracket),
    },
    CopyCommandSpec {
        command: b"next-paragraph\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_paragraph),
    },
    CopyCommandSpec {
        command: b"next-space\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_space),
    },
    CopyCommandSpec {
        command: b"next-space-end\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_space_end),
    },
    CopyCommandSpec {
        command: b"next-word\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_word),
    },
    CopyCommandSpec {
        command: b"next-word-end\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_word_end),
    },
    CopyCommandSpec {
        command: b"other-end\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_other_end),
    },
    CopyCommandSpec {
        command: b"page-down\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_page_down),
    },
    CopyCommandSpec {
        command: b"open-output\0",
        minargs: 0,
        maxargs: 1,
        args: CopyArgumentSpec {
            template: c"a",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_open_output),
    },
    CopyCommandSpec {
        command: b"open-selection\0",
        minargs: 0,
        maxargs: 1,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_open_selection),
    },
    CopyCommandSpec {
        command: b"page-down-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_page_down_and_cancel),
    },
    CopyCommandSpec {
        command: b"page-up\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_page_up),
    },
    CopyCommandSpec {
        command: b"pipe-no-clear\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_pipe_no_clear),
    },
    CopyCommandSpec {
        command: b"pipe\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_pipe,),
    },
    CopyCommandSpec {
        command: b"pipe-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_pipe_and_cancel),
    },
    CopyCommandSpec {
        command: b"previous-matching-bracket\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_previous_matching_bracket),
    },
    CopyCommandSpec {
        command: b"pipe-output\0",
        minargs: 0,
        maxargs: 1,
        args: CopyArgumentSpec {
            template: c"a",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_pipe_output),
    },
    CopyCommandSpec {
        command: b"pipe-selection\0",
        minargs: 0,
        maxargs: 1,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_pipe),
    },
    CopyCommandSpec {
        command: b"previous-paragraph\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_previous_paragraph),
    },
    CopyCommandSpec {
        command: b"previous-space\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_previous_space),
    },
    CopyCommandSpec {
        command: b"previous-word\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_previous_word),
    },
    CopyCommandSpec {
        command: b"recentre-top-bottom\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_recentre_top_bottom),
    },
    CopyCommandSpec {
        command: b"rectangle-on\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_on),
    },
    CopyCommandSpec {
        command: b"rectangle-off\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_off),
    },
    CopyCommandSpec {
        command: b"rectangle-toggle\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_toggle),
    },
    CopyCommandSpec {
        command: b"refresh-on\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_on),
    },
    CopyCommandSpec {
        command: b"refresh-off\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_off),
    },
    CopyCommandSpec {
        command: b"refresh-now\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_now),
    },
    CopyCommandSpec {
        command: b"refresh-toggle\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_toggle),
    },
    CopyCommandSpec {
        command: b"scroll-bottom\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_bottom),
    },
    CopyCommandSpec {
        command: b"scroll-down\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_scroll_down),
    },
    CopyCommandSpec {
        command: b"scroll-down-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_down_and_cancel),
    },
    CopyCommandSpec {
        command: b"scroll-exit-on\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_exit_on),
    },
    CopyCommandSpec {
        command: b"scroll-exit-off\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_exit_off),
    },
    CopyCommandSpec {
        command: b"scroll-exit-toggle\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_exit_toggle),
    },
    CopyCommandSpec {
        command: b"scroll-middle\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_middle),
    },
    CopyCommandSpec {
        command: b"scroll-to-mouse\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"e",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_scroll_to_mouse),
    },
    CopyCommandSpec {
        command: b"scroll-top\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_top),
    },
    CopyCommandSpec {
        command: b"scroll-up\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_scroll_up),
    },
    CopyCommandSpec {
        command: b"search-again\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_again),
    },
    CopyCommandSpec {
        command: b"search-backward\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward),
    },
    CopyCommandSpec {
        command: b"search-backward-text\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward_text),
    },
    CopyCommandSpec {
        command: b"search-backward-incremental\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 1,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward_incremental),
    },
    CopyCommandSpec {
        command: b"search-forward\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward),
    },
    CopyCommandSpec {
        command: b"search-forward-text\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward_text),
    },
    CopyCommandSpec {
        command: b"search-forward-incremental\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 1,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward_incremental),
    },
    CopyCommandSpec {
        command: b"search-reverse\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_reverse),
    },
    CopyCommandSpec {
        command: b"select-line\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_select_line),
    },
    CopyCommandSpec {
        command: b"select-output\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"a",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_select_output),
    },
    CopyCommandSpec {
        command: b"select-word\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_select_word),
    },
    CopyCommandSpec {
        command: b"selection-mode\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_selection_mode),
    },
    CopyCommandSpec {
        command: b"set-mark\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_set_mark),
    },
    CopyCommandSpec {
        command: b"start-of-line\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_start_of_line),
    },
    CopyCommandSpec {
        command: b"stop-selection\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_stop_selection),
    },
    CopyCommandSpec {
        command: b"toggle-position\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_toggle_position),
    },
    CopyCommandSpec {
        command: b"top-line\0",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: c"",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_top_line),
    },
];
pub(super) const WINDOW_COPY_CMD_FLAG_READONLY: u32 = 0x1;
/// Resolve a copy command, enforce read-only permission, parse arguments and apply its completion action.
/// Port of `window_copy_command()`. Mouse movement precedes dispatch; callbacks may replace the mode.
/// Empty input is ignored, denied commands display an error, and unknown or malformed commands do not run a handler.
/// For a still-current mode, clear highlights by policy, reset the repeat prefix, then cancel or redraw.
///
/// # Panics
/// Panics if a nonempty argument list cannot supply its command string, violating the argument contract.
pub(crate) fn window_copy_mode_command(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    arguments: ModeCommandArgs<'_>,
) {
    // Step 1: apply a non-wheel mouse position before lookup, since handlers use the moved cursor.
    let state = context.state::<CopyModeState>();
    let mut mouse = arguments.mouse;
    let original_arguments = arguments.arguments;
    if original_arguments.count() == 0 {
        return;
    }
    let command_name = original_arguments
        .string(0)
        .expect("nonempty argument list has a command");
    if let Some(mouse) = mouse.as_deref_mut()
        && mouse.valid
        && !matches!(mouse.button & BUTTON_MASK, WHEEL_UP | WHEEL_DOWN)
    {
        CopyCtx::new(command, context).move_mouse(mouse);
        if !window_copy_mode_is_current(context) {
            return;
        }
    }
    // Step 2: check permission before parsing and keep the parsed owner alive through the handler.
    let mut action = CopyCommandAction::Move;
    let mut clear = CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER;
    for entry in &WINDOW_COPY_CMD_TABLE {
        if entry
            .name
            .to_bytes()
            != command_name
        {
            continue;
        }
        let readonly = command
            .clients()
            .with_clients(|clients| {
                arguments
                    .client
                    .and_then(|key| clients.client(key))
                    .is_some_and(|client| {
                        client
                            .flags()
                            .intersects(ClientFlags::READ_ONLY)
                    })
            });
        if readonly && !entry.readonly {
            let error = Error::from(ClientError::ConnectionReadOnly);
            status_message_plain(command.ui(), arguments.client, |message| message.bytes(&error.message()));
            return;
        }
        // Parsing stays after mouse/read-only checks; handlers still borrow the binding's flags.
        let parsed = match parse_copy(original_arguments, entry.args, command_name) {
            Ok(parsed) => parsed,
            Err(_) => break,
        };
        let mut cs = CopyCommandContext::new(
            command,
            ModeCommandArgs {
                mouse,
                ..arguments
            },
            &parsed,
            Rc::clone(&state),
        );
        clear = entry.clear;
        action = (entry.handler)(context, &mut cs);
        break;
    }
    if !window_copy_mode_is_current(context) {
        return;
    }
    // Step 3: finish only the original mode, after handler arguments have been released.
    finish_copy_command(command, context, &state, command_name, clear, action);
}

/// Apply highlight policy and the dispatcher action after a handler's parsed arguments are dropped.
/// The caller has checked that this instance is still current; no state borrow spans redraw callbacks.
/// Completion phase of `window_copy_command()`, preserving prefix reset before cancellation or repaint.
fn finish_copy_command(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    state: &RefCell<CopyModeState>,
    command_name: &[u8],
    mut clear: CopyCommandClear,
    mut action: CopyCommandAction,
) {
    let has_search_marks = state
        .borrow()
        .search()
        .has_marks();
    if !command_name.starts_with(b"search-") && has_search_marks {
        let keys = ModeKeys::from(
            context
                .input()
                .options(context.window_owner())
                .number(b"mode-keys"),
        );
        if clear == CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY && keys == ModeKeys::Vi {
            clear = CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER;
        }
        if clear != CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER {
            window_copy_clear_marks_ctx(context);
            let mut state = state.borrow_mut();
            state
                .search_mut()
                .clear_origin();
        }
        if action == CopyCommandAction::Move {
            action = CopyCommandAction::Redraw;
        }
    }
    context.set_prefix(1);
    if action == CopyCommandAction::Cancel {
        crate::server::pane_mode::reset_pane(command.server(), context.pane_key());
    } else if action == CopyCommandAction::Redraw {
        window_copy_redraw_screen_ctx(context);
    } else if action == CopyCommandAction::Move {
        window_copy_redraw_lines_ctx(context, 0, 1);
    }
}

/// Run a callback against a known live copy/view mode, returning its result without retaining a state borrow.
/// The caller must supply a live mode ID; disappearance during dispatch violates that lifecycle contract.
pub(super) fn window_copy_dispatch<T>(
    command: CommandBorrow<'_>,
    mode_id: ModeId,
    callback: impl FnOnce(&mut ModeCtx<'_>) -> T,
) -> T {
    Modes::new(command.ui())
        .with_mode(mode_id, callback)
        .expect("copy mode disappeared during dispatch")
}

#[cfg(test)]
mod tests {
    use super::super::copy_render_state::{window_copy_set_line_numbers, window_copy_set_line_numbers_ctx};
    use super::super::copy_search::window_copy_search_ctx;
    use super::super::interaction::{
        CopyCursorDrag, CopyLineNumberOverride, CopySelectionUnit, SearchDirection,
    };
    use super::super::scroll::window_copy_do_refresh;
    use super::*;
    use crate::format::{FormatFlags, FormatTag, FormatTree};
    use crate::kernel::cell::Cell;
    use crate::kernel::geometry::Point;
    use crate::language::{Args, ArgumentParseSpec};
    use crate::text::utf8::Utf8Char;
    use crate::ui::mode::copy::copy_search::window_copy_search_marks_ctx;
    use crate::ui::mode::copy::mode::{WINDOW_COPY_MODE, window_copy_with_current_mode};
    use crate::ui::mode::copy::test_support;
    use bstr::{BString, ByteSlice};
    use std::ptr;

    mod metadata {
        use super::*;

        /// Given the command table, when reading argument and clear policies, then translated defaults stay intact.
        #[test]
        fn argument_limits_and_clear_policies_match_the_command_contract() {
            // Given
            assert_eq!(
                [
                    CopyCommandAction::Nothing as u32,
                    CopyCommandAction::Move as u32,
                    CopyCommandAction::Redraw as u32,
                    CopyCommandAction::Cancel as u32
                ],
                [0, 1, 2, 3]
            );
            assert_eq!(WINDOW_COPY_CMD_TABLE.len(), 106);
            for (name, template, upper, readonly, clear) in [
                (c"append-selection", c"", 0, false, CopyCommandClear::Always),
                (c"begin-selection", c"", 0, false, CopyCommandClear::Always),
                (c"bottom-line", c"", 0, true, CopyCommandClear::EmacsOnly),
                (c"copy-end-of-line", c"CP", 1, false, CopyCommandClear::Always),
                (c"copy-pipe-end-of-line", c"CP", 2, false, CopyCommandClear::Always),
                (c"copy-output", c"aCP", 1, false, CopyCommandClear::Always),
                (c"copy-pipe-output", c"aCP", 2, false, CopyCommandClear::Always),
                (c"pipe-output", c"a", 1, false, CopyCommandClear::Always),
                (c"pipe-selection", c"", 1, false, CopyCommandClear::Always),
                (c"select-output", c"a", 0, false, CopyCommandClear::Always),
                (c"open-output", c"a", 1, false, CopyCommandClear::Never),
                (c"open-selection", c"", 1, false, CopyCommandClear::Never),
            ] {
                // When
                let entry = WINDOW_COPY_CMD_TABLE
                    .iter()
                    .find(|entry| entry.name == name)
                    .unwrap();
                // Then
                assert_eq!(
                    entry
                        .args
                        .template,
                    template,
                    "{name:?}"
                );
                assert_eq!(
                    (
                        entry
                            .args
                            .lower,
                        entry
                            .args
                            .upper
                    ),
                    (0, upper),
                    "{name:?}"
                );
                assert_eq!(entry.readonly, readonly, "{name:?}");
                assert!(entry.clear == clear, "{name:?} clear policy changed");
            }
        }
    }

    mod handlers {
        use super::*;
        use crate::app::core::CoreState;
        use crate::client::test_support::register_test_client;
        use crate::config::options::{OPTIONS_TABLE, OptionKind, OptionScope};
        use crate::kernel::client_flags::ClientFlags;
        use crate::language::{ArgString, ArgValue};
        use crate::mux::window::{Panes, Windows};

        /// A registered copy pane with real mode dispatch, but no terminal client or PTY.
        fn with_copy_mode(run: impl FnOnce(&CoreState, &mut ModeCtx<'_>, &mut CopyCommandContext)) {
            // Cursor redraws arm the window offset deadline, which needs a Tokio timer.
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("copy mode runtime");
            let _entered = runtime.enter();
            let (core, _) = test_support::copy_state(8, 4);
            let mux = core.mux_borrow();
            let globals = mux.globals();
            for definition in OPTIONS_TABLE {
                if definition.kind == OptionKind::Command {
                    continue;
                }
                if definition
                    .scope
                    .contains(OptionScope::SERVER)
                {
                    globals
                        .global_options()
                        .borrow_mut()
                        .set_default(definition, None);
                } else if definition
                    .scope
                    .contains(OptionScope::WINDOW)
                {
                    globals
                        .global_window_options()
                        .borrow_mut()
                        .set_default(definition, None);
                } else {
                    globals
                        .global_session_options()
                        .borrow_mut()
                        .set_default(definition, None);
                }
            }
            let window = crate::server::window_lifecycle::create_window(core.server_borrow(), 8, 4, 0, 0);
            // Mode notifications release temporary pins; this unlinked fixture needs its own owner.
            Windows::new(mux).retain_window(window, b"copy command fixture");
            let pane_key =
                crate::server::pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
            mux.with_registry_and_screens_mut(|_, screens| {
                let pane = screens
                    .get_mut(pane_key)
                    .unwrap();
                for (column, byte) in b"abcdef"
                    .iter()
                    .copied()
                    .enumerate()
                {
                    pane.base_mut()
                        .grid_mut()
                        .set_cell(
                            column as u32,
                            0,
                            &Cell {
                                character: Utf8Char::from_byte(byte),
                                ..Cell::default()
                            },
                        );
                }
            });
            let mut arguments = Args::default();
            assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                pane_key,
                Some(pane_key),
                &WINDOW_COPY_MODE,
                None,
                None,
                Some(&mut arguments)
            ));
            window_copy_with_current_mode(core.ui_borrow(), pane_key, |context| {
                let parsed = Args::default();
                let mut command = CopyCommandContext::new(
                    core.command_borrow(),
                    ModeCommandArgs {
                        client: None,
                        session: None,
                        winlink: None,
                        arguments: &arguments,
                        mouse: None,
                    },
                    &parsed,
                    context.state::<CopyModeState>(),
                );
                run(&core, context, &mut command);
            })
            .expect("fixture mode remains live");
            crate::server::pane_mode::reset_pane(core.server_borrow(), pane_key);
            crate::server::window_lifecycle::release_window(
                core.server_borrow(),
                window,
                b"copy command fixture",
            );
        }

        #[test]
        fn viewport_steps_finish_before_scrollbar_effects() {
            use super::super::super::copy_cursor::window_copy_scroll_to_ctx;
            use crate::emulator::test_support::grid::standalone_grid;
            use crate::mux::window::{ScrollbarMode, ScrollbarPosition};
            use crate::runtime::{DeadlineKind, DeadlineOwner};

            with_copy_mode(|core, context, command| {
                let mux = core.mux_borrow();
                let pane = context.pane_key();
                let window_key = context.window_key();
                mux.with_registry_mut(|registry| {
                    let window = registry
                        .window_mut(window_key)
                        .unwrap();
                    window.set_scrollbar(ScrollbarMode::AutoHide, ScrollbarPosition::Right);
                });
                let mut grid = standalone_grid(8, 8, 0);
                grid.set_history_size(4);
                grid.set_height(4);
                {
                    let mut data = command
                        .state()
                        .borrow_mut();
                    test_support::install_backing(&mut data, &grid);
                    // Row 1 is above the bottom view, so C's `py < sy` branch moves to the oldest history row.
                    assert!(data.scroll_to(2, 1));
                    assert_eq!(data.history_offset(), 4);
                }
                assert!(
                    !mux.deadlines()
                        .is_armed(DeadlineOwner::Pane(pane), DeadlineKind::PaneScrollbar)
                );
                mux.with_registry(|registry| {
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    assert!(
                        !pane
                            .scrollbar_facts()
                            .visible
                    );
                });

                // An unchanged target must not show the scrollbar; a new viewport shows it after the pure step.
                window_copy_scroll_to_ctx(core.command_borrow(), context, 2, 1, 1);
                assert!(
                    !mux.deadlines()
                        .is_armed(DeadlineOwner::Pane(pane), DeadlineKind::PaneScrollbar)
                );
                window_copy_scroll_to_ctx(core.command_borrow(), context, 2, 7, 1);
                assert_eq!(
                    command
                        .state()
                        .borrow()
                        .history_offset(),
                    0
                );
                assert!(
                    mux.deadlines()
                        .is_armed(DeadlineOwner::Pane(pane), DeadlineKind::PaneScrollbar)
                );
                mux.with_registry(|registry| {
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    assert!(
                        pane.scrollbar_facts()
                            .visible
                    );
                });

                // Page commands retain their unconditional show even at the oldest history boundary.
                assert!(
                    command
                        .state()
                        .borrow_mut()
                        .scroll_to(2, 1)
                );
                let mut fx = crate::mux::MuxEffects::new();
                Panes::new(mux).hide_scrollbar(pane, &mut fx);
                crate::server::mux_effects::flush(core.server_borrow(), &mut fx);
                assert!(!CopyCtx::new(core.command_borrow(), context).copy_page(true, false, false));
                assert_eq!(
                    command
                        .state()
                        .borrow()
                        .history_offset(),
                    4
                );
                assert!(
                    mux.deadlines()
                        .is_armed(DeadlineOwner::Pane(pane), DeadlineKind::PaneScrollbar)
                );
            });
        }

        #[test]
        fn select_output_uses_exclusive_endpoints_and_ignores_empty_ranges() {
            with_copy_mode(|_, context, command| {
                {
                    let mut data = command
                        .state()
                        .borrow_mut();
                    let grid = data
                        .backing_mut()
                        .grid_mut();
                    grid.line_mut(0)
                        .start_prompt(0);
                    grid.line_mut(0)
                        .start_output(2);
                    grid.line_mut(0)
                        .end_output(5, 0);
                }
                assert!(window_copy_cmd_select_output(context, command) == CopyCommandAction::Redraw);
                let data = command
                    .state()
                    .borrow();
                assert_eq!(
                    data.selection()
                        .start(),
                    Point {
                        x: 2,
                        y: 0
                    }
                );
                assert_eq!(
                    data.selection()
                        .end(),
                    Point {
                        x: 5,
                        y: 0
                    }
                );
                assert_eq!(data.output_bytes(false), Some(b"cde".to_vec()));
                drop(data);
                command
                    .state()
                    .borrow_mut()
                    .backing_mut()
                    .grid_mut()
                    .line_mut(0)
                    .end_output(2, 0);
                assert!(window_copy_cmd_select_output(context, command) == CopyCommandAction::Nothing);
                assert_eq!(
                    command
                        .state()
                        .borrow()
                        .selection()
                        .end(),
                    Point {
                        x: 5,
                        y: 0
                    }
                );
                assert!(window_copy_cmd_open_selection(context, command) == CopyCommandAction::Nothing);
                assert!(window_copy_cmd_open_output(context, command) == CopyCommandAction::Nothing);
            });
        }

        /// Given a copy cursor at column four, when left is repeated twice, then the table moves it to two.
        #[test]
        fn cursor_handler_honours_repeat_count() {
            // Given
            with_copy_mode(|_, context, command| {
                command
                    .state()
                    .borrow_mut()
                    .cursor_mut()
                    .position_mut()
                    .x = 4;
                context.set_prefix(2);
                let entry = WINDOW_COPY_CMD_TABLE
                    .iter()
                    .find(|entry| entry.name == c"cursor-left")
                    .unwrap();
                // When
                let action = (entry.handler)(context, command);
                // Then
                assert_eq!(action, CopyCommandAction::Move);
                assert_eq!(
                    command
                        .state()
                        .borrow()
                        .position()
                        .x,
                    2
                );
            });
        }

        /// Given a copy command with a client, when its drag starts and ends, then the command tracks the tty state.
        #[test]
        fn dragging_follows_the_client_tty() {
            with_copy_mode(|core, context, command| {
                // Given
                assert!(!command.is_dragging(context));
                let client = register_test_client(core, b"copy-drag");
                let arguments = Args::default();
                let command = CopyCommandContext::new(
                    core.command_borrow(),
                    ModeCommandArgs {
                        client: Some(client),
                        session: None,
                        winlink: None,
                        arguments: &arguments,
                        mouse: None,
                    },
                    &arguments,
                    Rc::clone(command.state()),
                );
                assert!(!command.is_dragging(context));

                // When / Then
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        let client = clients
                            .client_mut(client)
                            .unwrap();
                        client
                            .tty_mut()
                            .note_drag(
                                0,
                                Point {
                                    x: 2,
                                    y: 1,
                                },
                            );
                    });
                assert!(command.is_dragging(context));
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .tty_mut()
                            .end_drag();
                    });
                assert!(!command.is_dragging(context));
            });
        }

        #[test]
        fn dispatcher_reads_live_permissions_before_running_the_handler() {
            use crate::client::test_support::{
                install_status_deadline_orders, register_test_client_with_session, session,
            };

            with_copy_mode(|core, context, command| {
                let clients = core.client_borrow();
                let is_read_only = |key: Option<crate::kernel::model_key::ClientKey>| {
                    clients.with_clients(|clients| {
                        key.and_then(|key| clients.client(key))
                            .is_some_and(|client| {
                                client
                                    .flags()
                                    .contains(ClientFlags::READ_ONLY)
                            })
                    })
                };
                assert!(!is_read_only(None));
                let session = session(core, b"copy-readonly");
                let client = register_test_client_with_session(core, b"copy-readonly", session);
                install_status_deadline_orders(core, client);
                assert!(!is_read_only(Some(client)));
                clients.with_clients_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::READ_ONLY, ClientFlags::empty());
                });
                assert!(is_read_only(Some(client)));
                let arguments = ArgumentParseSpec {
                    template: c"",
                    lower: 1,
                    upper: 1,
                    cb: None,
                }
                .parse(
                    &mut [ArgValue::from(c"send-keys"), ArgValue::from(c"begin-selection")],
                    b"send-keys",
                    b"",
                )
                .unwrap();
                context.set_prefix(3);
                window_copy_mode_command(
                    core.command_borrow(),
                    context,
                    ModeCommandArgs {
                        client: Some(client),
                        session: Some(session),
                        winlink: None,
                        arguments: &arguments,
                        mouse: None,
                    },
                );
                assert_eq!(context.prefix(), 3);
                {
                    let state = command
                        .state()
                        .borrow();
                    assert!(
                        state
                            .screen()
                            .selection()
                            .is_none()
                    );
                }
                core.ui_borrow()
                    .with_client_view(client, |client| {
                        assert_eq!(client.message_string(), Some(b"client is read-only".as_bstr()));
                    })
                    .unwrap();
                clients.with_clients_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::empty(), ClientFlags::READ_ONLY);
                });
                window_copy_mode_command(
                    core.command_borrow(),
                    context,
                    ModeCommandArgs {
                        client: Some(client),
                        session: Some(session),
                        winlink: None,
                        arguments: &arguments,
                        mouse: None,
                    },
                );
                assert_eq!(context.prefix(), 1);
                let state = command
                    .state()
                    .borrow();
                assert!(
                    state
                        .screen()
                        .selection()
                        .is_some()
                );
            });
        }

        #[test]
        fn dispatcher_ignores_unknown_and_malformed_commands_without_changing_arguments() {
            with_copy_mode(|core, context, command| {
                command
                    .state()
                    .borrow_mut()
                    .cursor_mut()
                    .position_mut()
                    .x = 3;
                for words in [vec![c"unknown-copy-command"], vec![c"cursor-left", c"-z"]] {
                    let mut values = vec![ArgValue::from(c"send-keys")];
                    values.extend(
                        words
                            .into_iter()
                            .map(ArgValue::from),
                    );
                    let arguments = ArgumentParseSpec {
                        template: c"",
                        lower: 1,
                        upper: u32::MAX,
                        cb: None,
                    }
                    .parse(&mut values, b"send-keys", b"")
                    .unwrap();
                    let before = arguments.print(
                        core.mux_borrow()
                            .widths(),
                    );
                    context.set_prefix(3);
                    window_copy_mode_command(
                        core.command_borrow(),
                        context,
                        ModeCommandArgs {
                            client: None,
                            session: None,
                            winlink: None,
                            arguments: &arguments,
                            mouse: None,
                        },
                    );
                    assert_eq!(context.prefix(), 1);
                    assert_eq!(
                        command
                            .state()
                            .borrow()
                            .position()
                            .x,
                        3
                    );
                    assert_eq!(
                        arguments.print(
                            core.mux_borrow()
                                .widths()
                        ),
                        before
                    );
                }
            });
        }

        /// Given a word selection in motion, when stopped, then the unit and drag reset without cancelling.
        #[test]
        fn stopping_selection_resets_drag_and_unit() {
            // Given
            with_copy_mode(|_, context, command| {
                command
                    .state()
                    .borrow_mut()
                    .selection_mut()
                    .mode_mut()
                    .unit = CopySelectionUnit::Word;
                // When
                let action = window_copy_cmd_stop_selection(context, command);
                // Then
                let state = command
                    .state()
                    .borrow();
                assert_eq!(action, CopyCommandAction::Move);
                assert_eq!(
                    state
                        .selection()
                        .mode()
                        .unit,
                    CopySelectionUnit::Char
                );
                assert_eq!(
                    state
                        .selection()
                        .mode()
                        .dragging,
                    CopyCursorDrag::None
                );
            });
        }

        /// Given no search argument, when either direction is requested, then search state stays unchanged.
        #[test]
        fn missing_search_argument_leaves_search_off() {
            // Given
            with_copy_mode(|_, context, command| {
                for name in [c"search-forward", c"search-backward-text"] {
                    let entry = WINDOW_COPY_CMD_TABLE
                        .iter()
                        .find(|entry| entry.name == name)
                        .unwrap();
                    // When
                    let action = (entry.handler)(context, command);
                    // Then
                    assert_eq!(action, CopyCommandAction::Move);
                    assert_eq!(
                        command
                            .state()
                            .borrow()
                            .search()
                            .last_search(),
                        None
                    );
                }
            });
        }

        /// Given copy text and both search directions, when searching, then cursor placement and pane history agree.
        #[test]
        fn search_directions_preserve_cursor_and_regex_history() {
            // Given
            with_copy_mode(|core, context, command| {
                for (text, regex, direction, start, expected) in [
                    (b"bc".as_slice(), false, SearchDirection::Forward, 0, 3),
                    (b"bc", false, SearchDirection::Backward, 5, 1),
                    (b"b[cd]", true, SearchDirection::Forward, 0, 3),
                    (b"bc", true, SearchDirection::Forward, 0, 3),
                ] {
                    {
                        let mut state = command
                            .state()
                            .borrow_mut();
                        state
                            .search_mut()
                            .replace_text(Some(BString::from(text)));
                        state
                            .cursor_mut()
                            .position_mut()
                            .x = start;
                    }
                    // When
                    let found = window_copy_search_ctx(core.command_borrow(), context, direction, regex);
                    // Then
                    assert!(found, "text={text:?}, direction={direction:?}");
                    let state = command
                        .state()
                        .borrow();
                    assert_eq!(
                        state
                            .position()
                            .x,
                        expected,
                        "text={text:?}, direction={direction:?}"
                    );
                    assert_eq!(
                        state
                            .search()
                            .counts(),
                        (Some(1), false)
                    );
                    core.ui_borrow()
                        .with_pane_ui(context.pane_key(), |ui| {
                            assert_eq!(ui.search(), (Some(text.as_bstr()), text == b"b[cd]"));
                        });
                }
            });
        }

        /// Given valid, absent and invalid patterns, when searching and rescanning, then failures clear only marks.
        #[test]
        fn search_and_mark_failures_preserve_text() {
            // Given
            with_copy_mode(|core, context, command| {
                for (text, regex, found, scanned, count) in [
                    (b"bc".as_slice(), false, true, true, Some(1)),
                    (b"zz", false, false, true, Some(0)),
                    (b"[", true, false, false, None),
                ] {
                    command
                        .state()
                        .borrow_mut()
                        .search_mut()
                        .replace_text(Some(BString::from(text)));
                    // When
                    assert_eq!(
                        window_copy_search_ctx(core.command_borrow(), context, SearchDirection::Forward, regex),
                        found,
                        "text={text:?}"
                    );
                    assert_eq!(
                        window_copy_search_marks_ctx(context, None, regex, false),
                        scanned,
                        "text={text:?}"
                    );
                    // Then
                    let state = command
                        .state()
                        .borrow();
                    assert_eq!(
                        state
                            .search()
                            .text(),
                        Some(text.as_bstr())
                    );
                    if scanned {
                        assert_eq!(
                            state
                                .search()
                                .counts(),
                            (count, false)
                        );
                    } else {
                        assert!(
                            !state
                                .search()
                                .has_marks()
                        );
                    }
                }
            });
        }

        /// Given literal and format-expanded arguments, when accepted, then empty input keeps the remembered search.
        #[test]
        fn expanded_search_accepts_only_nonempty_arguments() {
            // Given
            with_copy_mode(|_, context, command| {
                let entry = WINDOW_COPY_CMD_TABLE
                    .iter()
                    .find(|entry| entry.name == c"search-forward")
                    .unwrap();
                for (text, expand, accepted, expected) in [
                    (b"raw\xff".as_slice(), false, true, b"raw\xff".as_slice()),
                    (b"", false, false, b"raw\xff"),
                    (b"#{copy_cursor_x}", true, true, b"0"),
                    (b"#{@missing}", true, false, b"0"),
                ] {
                    let mut arguments = Args::default();
                    if expand {
                        arguments.set(b'F', None, false);
                    }
                    let mut values = [
                        ArgValue::from(c"send-keys"),
                        ArgValue::String(ArgString::from(b"search-forward")),
                        ArgValue::String(ArgString::from(text)),
                    ];
                    let send_keys = crate::command::table::cmd_find(b"send-keys").unwrap();
                    let binding = send_keys
                        .args
                        .parse(&mut values, b"send-keys", b"")
                        .unwrap();
                    let parsed = parse_copy(
                        &binding,
                        entry.args,
                        entry
                            .name
                            .to_bytes(),
                    )
                    .unwrap();
                    let expanded_command = CopyCommandContext::new(
                        command.command(),
                        ModeCommandArgs {
                            client: None,
                            session: None,
                            winlink: None,
                            arguments: &arguments,
                            mouse: None,
                        },
                        &parsed,
                        command
                            .state()
                            .clone(),
                    );
                    // When
                    assert_eq!(expanded_command.expand_search_string(context), accepted, "text={text:?}");
                    // Then
                    assert_eq!(
                        command
                            .state()
                            .borrow()
                            .search()
                            .text(),
                        Some(expected.as_bstr())
                    );
                }
            });
        }

        /// Given line numbers disabled by configuration, when forced and cleared, then the override stays explicit.
        #[test]
        fn line_number_enable_and_force_preserve_override_policy() {
            // Given
            with_copy_mode(|core, context, command| {
                let window = context.window_key();
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        registry
                            .window_mut(window)
                            .unwrap()
                            .options_mut()
                            .set_number(b"copy-mode-line-numbers", 0);
                    });
                for (enabled, force, expected) in [
                    (true, false, CopyLineNumberOverride::Configured),
                    (true, true, CopyLineNumberOverride::Forced),
                    (false, true, CopyLineNumberOverride::Off),
                ] {
                    // When
                    window_copy_set_line_numbers_ctx(context, enabled, force);
                    // Then
                    assert_eq!(
                        command
                            .state()
                            .borrow()
                            .line_numbers(),
                        expected
                    );
                }
            });
        }

        /// Given each configured line-number mode, when the public setter enables and disables it,
        /// then configuration is respected and the format boundary remains a decimal boolean.
        #[test]
        fn public_line_number_setter_respects_configuration_and_format_bytes() {
            // Given
            with_copy_mode(|core, context, command| {
                let window = context.window_key();
                for configured in 0..=4 {
                    core.mux_borrow()
                        .with_registry_mut(|registry| {
                            let window = registry
                                .window_mut(window)
                                .unwrap();
                            window
                                .options_mut()
                                .set_number(b"copy-mode-line-numbers", configured);
                        });
                    for enabled in [true, false, true] {
                        // When
                        window_copy_set_line_numbers(core.command_borrow(), context.pane_key(), enabled);
                        let mut tree = FormatTree::new(
                            core.format_borrow(),
                            None,
                            None,
                            FormatTag::None,
                            FormatFlags::empty(),
                        );
                        tree.add_pane_mode_defaults(context.pane_key());

                        // Then
                        let expected = if enabled && configured != 0 { b"1" } else { b"0" };
                        assert_eq!(
                            tree.expand(b"#{copy_line_numbers}"),
                            expected.as_slice(),
                            "configured={configured}, enabled={enabled}"
                        );
                        let expected_override = if enabled {
                            CopyLineNumberOverride::Configured
                        } else {
                            CopyLineNumberOverride::Off
                        };
                        assert_eq!(
                            command
                                .state()
                                .borrow()
                                .line_numbers(),
                            expected_override
                        );
                    }
                }
            });
        }

        /// Given line numbers disabled by configuration, when on, off and toggle are dispatched,
        /// then enabling forces them on and formats expose exactly zero or one.
        #[test]
        fn line_number_commands_force_toggle_and_clear_visible_numbers() {
            // Given
            with_copy_mode(|core, context, command| {
                let window = context.window_key();
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        let window = registry
                            .window_mut(window)
                            .unwrap();
                        window
                            .options_mut()
                            .set_number(b"copy-mode-line-numbers", 0);
                    });
                for (name, expected) in [
                    (c"line-numbers-off", b"0"),
                    (c"line-numbers-on", b"1"),
                    (c"line-numbers-toggle", b"0"),
                    (c"line-numbers-toggle", b"1"),
                    (c"line-numbers-off", b"0"),
                ] {
                    // When
                    let entry = WINDOW_COPY_CMD_TABLE
                        .iter()
                        .find(|entry| entry.name == name)
                        .unwrap();
                    assert_eq!((entry.handler)(context, command), CopyCommandAction::Nothing, "{name:?}");
                    let mut tree =
                        FormatTree::new(core.format_borrow(), None, None, FormatTag::None, FormatFlags::empty());
                    tree.add_pane_mode_defaults(context.pane_key());

                    // Then
                    assert_eq!(tree.expand(b"#{copy_line_numbers}"), expected.as_slice());
                }
            });
        }

        /// Given the bottom of history, when scroll-down-and-cancel runs, then cancellation is explicit.
        #[test]
        fn cancel_handlers_return_cancel_at_the_history_bottom() {
            // Given
            with_copy_mode(|_, context, command| {
                // When / Then
                assert_eq!(window_copy_cmd_cancel(context, command), CopyCommandAction::Cancel);
                assert_eq!(window_copy_cmd_scroll_down_and_cancel(context, command), CopyCommandAction::Cancel);
                assert_eq!(window_copy_cmd_page_down_and_cancel(context, command), CopyCommandAction::Cancel);
            });
        }

        /// Given changed source output, when refreshed, then the copy backing shows the new raw byte.
        #[test]
        fn refresh_reads_the_registered_source_and_keeps_the_backing_address() {
            // Given
            with_copy_mode(|core, context, command| {
                let backing_address = {
                    let data = command
                        .state()
                        .borrow();
                    ptr::from_ref(&**data.backing())
                };
                core.mux_borrow()
                    .with_registry_and_screens_mut(|_, screens| {
                        let pane = screens
                            .get_mut(context.pane_key())
                            .unwrap();
                        pane.base_mut()
                            .grid_mut()
                            .set_cell(
                                0,
                                0,
                                &Cell {
                                    character: Utf8Char::from_byte(0xff),
                                    ..Cell::default()
                                },
                            );
                    });

                // When
                window_copy_do_refresh(context, false);

                // Then
                let data = command
                    .state()
                    .borrow();
                assert_eq!(
                    data.backing()
                        .grid()
                        .cell(0, 0)
                        .character
                        .first_byte(),
                    0xff
                );
                assert_eq!(ptr::from_ref(&**data.backing()), backing_address);
            });
        }
    }
}
