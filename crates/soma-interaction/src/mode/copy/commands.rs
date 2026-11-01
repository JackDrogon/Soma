use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use soma_command::command_borrow::CommandBorrow;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::error::{ClientError, Error, Message};
use soma_kernel::mouse::mouse_button::{BUTTON_MASK, WHEEL_DOWN, WHEEL_UP};
use soma_kernel::option_choices::ModeKeys;
use soma_server::pane_mode;
use soma_ui::mode::copy::copy_mode_state::CopyModeState;
use soma_ui::mode::copy::copy_render_state::{window_copy_redraw_lines_ctx, window_copy_redraw_screen_ctx};
use soma_ui::mode::copy::copy_search::window_copy_clear_marks_ctx;
use soma_ui::mode::copy::mode::window_copy_mode_is_current;
use soma_ui::mode::descriptor::ModeCommandArgs;
use soma_ui::mode::id::ModeId;
use soma_ui::mode::mode_ctx::ModeCtx;
use soma_ui::mode::modes::Modes;
use soma_ui::status::status_line::status_message_plain;

use super::copy_argument_spec::{CopyArgumentSpec, parse_copy};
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
    name: &'static str,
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
    _cs: &mut CopyCommandContext<'_>,
) -> CopyCommandAction {
    CopyCommandAction::Cancel
}

// Keep each command's original argument template and handler together while
// turning the translated pointer table into immutable Rust metadata.
macro_rules! copy_commands {
    (
        $(
            CopyCommandSpec {
                command:
                $name:literal,minargs:
                $minargs:expr,maxargs:
                $maxargs:expr,args:
                $args:expr,flags:
                $flags:expr,clear:
                $clear:expr,f: Some($handler:ident $(,)?),
            },
        )*
    ) => {
        [$(CopyCommand {
            name: $name,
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
        command: "append-selection",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_append_selection),
    },
    CopyCommandSpec {
        command: "append-selection-and-cancel",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_append_selection_and_cancel),
    },
    CopyCommandSpec {
        command: "back-to-indentation",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_back_to_indentation),
    },
    CopyCommandSpec {
        command: "begin-selection",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_begin_selection),
    },
    CopyCommandSpec {
        command: "bottom-line",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_bottom_line),
    },
    CopyCommandSpec {
        command: "cancel",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_cancel,),
    },
    CopyCommandSpec {
        command: "clear-selection",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_clear_selection),
    },
    CopyCommandSpec {
        command: "copy-end-of-line",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "CP",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_end_of_line),
    },
    CopyCommandSpec {
        command: "copy-end-of-line-and-cancel",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "CP",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_end_of_line_and_cancel),
    },
    CopyCommandSpec {
        command: "copy-pipe-end-of-line",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "CP",
            lower: 0,
            upper: 2,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_end_of_line),
    },
    CopyCommandSpec {
        command: "copy-pipe-end-of-line-and-cancel",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "CP",
            lower: 0,
            upper: 2,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_end_of_line_and_cancel),
    },
    CopyCommandSpec {
        command: "copy-line",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "CP",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_line),
    },
    CopyCommandSpec {
        command: "copy-line-and-cancel",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "CP",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_line_and_cancel),
    },
    CopyCommandSpec {
        command: "copy-pipe-line",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "CP",
            lower: 0,
            upper: 2,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_line),
    },
    CopyCommandSpec {
        command: "copy-pipe-line-and-cancel",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "CP",
            lower: 0,
            upper: 2,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_line_and_cancel),
    },
    CopyCommandSpec {
        command: "copy-pipe-no-clear",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "CP",
            lower: 0,
            upper: 2,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_copy_pipe_no_clear),
    },
    CopyCommandSpec {
        command: "copy-pipe",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "CP",
            lower: 0,
            upper: 2,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe),
    },
    CopyCommandSpec {
        command: "copy-pipe-and-cancel",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "CP",
            lower: 0,
            upper: 2,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_and_cancel),
    },
    CopyCommandSpec {
        command: "copy-selection-no-clear",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "CP",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_copy_selection_no_clear),
    },
    CopyCommandSpec {
        command: "copy-pipe-output",
        minargs: 0,
        maxargs: 2,
        args: CopyArgumentSpec {
            template: "aCP",
            lower: 0,
            upper: 2,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_output),
    },
    CopyCommandSpec {
        command: "copy-output",
        minargs: 0,
        maxargs: 1,
        args: CopyArgumentSpec {
            template: "aCP",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_output),
    },
    CopyCommandSpec {
        command: "copy-selection",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "CP",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_selection),
    },
    CopyCommandSpec {
        command: "copy-selection-and-cancel",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "CP",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_selection_and_cancel),
    },
    CopyCommandSpec {
        command: "cursor-down",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_down),
    },
    CopyCommandSpec {
        command: "cursor-down-and-cancel",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_cursor_down_and_cancel),
    },
    CopyCommandSpec {
        command: "cursor-left",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_left),
    },
    CopyCommandSpec {
        command: "cursor-right",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_right),
    },
    CopyCommandSpec {
        command: "cursor-up",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_up),
    },
    CopyCommandSpec {
        command: "cursor-centre-vertical",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_centre_vertical),
    },
    CopyCommandSpec {
        command: "cursor-centre-horizontal",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_centre_horizontal),
    },
    CopyCommandSpec {
        command: "end-of-line",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_end_of_line),
    },
    CopyCommandSpec {
        command: "goto-line",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 1,
            upper: 1,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_goto_line),
    },
    CopyCommandSpec {
        command: "halfpage-down",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_halfpage_down),
    },
    CopyCommandSpec {
        command: "halfpage-down-and-cancel",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_halfpage_down_and_cancel),
    },
    CopyCommandSpec {
        command: "halfpage-up",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_halfpage_up),
    },
    CopyCommandSpec {
        command: "history-bottom",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_history_bottom),
    },
    CopyCommandSpec {
        command: "history-top",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_history_top),
    },
    CopyCommandSpec {
        command: "jump-again",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_again),
    },
    CopyCommandSpec {
        command: "jump-backward",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 1,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_backward),
    },
    CopyCommandSpec {
        command: "jump-forward",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 1,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_forward),
    },
    CopyCommandSpec {
        command: "jump-reverse",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_reverse),
    },
    CopyCommandSpec {
        command: "jump-to-backward",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 1,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_to_backward),
    },
    CopyCommandSpec {
        command: "jump-to-forward",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 1,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_to_forward),
    },
    CopyCommandSpec {
        command: "jump-to-mark",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_jump_to_mark),
    },
    CopyCommandSpec {
        command: "line-numbers-on",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_line_numbers_on),
    },
    CopyCommandSpec {
        command: "line-numbers-off",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_line_numbers_off),
    },
    CopyCommandSpec {
        command: "line-numbers-toggle",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_line_numbers_toggle),
    },
    CopyCommandSpec {
        command: "next-prompt",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "o",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_next_prompt),
    },
    CopyCommandSpec {
        command: "previous-prompt",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "o",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_previous_prompt),
    },
    CopyCommandSpec {
        command: "middle-line",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_middle_line),
    },
    CopyCommandSpec {
        command: "next-matching-bracket",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_next_matching_bracket),
    },
    CopyCommandSpec {
        command: "next-paragraph",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_paragraph),
    },
    CopyCommandSpec {
        command: "next-space",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_space),
    },
    CopyCommandSpec {
        command: "next-space-end",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_space_end),
    },
    CopyCommandSpec {
        command: "next-word",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_word),
    },
    CopyCommandSpec {
        command: "next-word-end",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_word_end),
    },
    CopyCommandSpec {
        command: "other-end",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_other_end),
    },
    CopyCommandSpec {
        command: "page-down",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_page_down),
    },
    CopyCommandSpec {
        command: "open-output",
        minargs: 0,
        maxargs: 1,
        args: CopyArgumentSpec {
            template: "a",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_open_output),
    },
    CopyCommandSpec {
        command: "open-selection",
        minargs: 0,
        maxargs: 1,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_open_selection),
    },
    CopyCommandSpec {
        command: "page-down-and-cancel",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_page_down_and_cancel),
    },
    CopyCommandSpec {
        command: "page-up",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_page_up),
    },
    CopyCommandSpec {
        command: "pipe-no-clear",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_pipe_no_clear),
    },
    CopyCommandSpec {
        command: "pipe",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_pipe,),
    },
    CopyCommandSpec {
        command: "pipe-and-cancel",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_pipe_and_cancel),
    },
    CopyCommandSpec {
        command: "previous-matching-bracket",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_previous_matching_bracket),
    },
    CopyCommandSpec {
        command: "pipe-output",
        minargs: 0,
        maxargs: 1,
        args: CopyArgumentSpec {
            template: "a",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_pipe_output),
    },
    CopyCommandSpec {
        command: "pipe-selection",
        minargs: 0,
        maxargs: 1,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_pipe),
    },
    CopyCommandSpec {
        command: "previous-paragraph",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_previous_paragraph),
    },
    CopyCommandSpec {
        command: "previous-space",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_previous_space),
    },
    CopyCommandSpec {
        command: "previous-word",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_previous_word),
    },
    CopyCommandSpec {
        command: "recentre-top-bottom",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_recentre_top_bottom),
    },
    CopyCommandSpec {
        command: "rectangle-on",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_on),
    },
    CopyCommandSpec {
        command: "rectangle-off",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_off),
    },
    CopyCommandSpec {
        command: "rectangle-toggle",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_toggle),
    },
    CopyCommandSpec {
        command: "refresh-on",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_on),
    },
    CopyCommandSpec {
        command: "refresh-off",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_off),
    },
    CopyCommandSpec {
        command: "refresh-now",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_now),
    },
    CopyCommandSpec {
        command: "refresh-toggle",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_toggle),
    },
    CopyCommandSpec {
        command: "scroll-bottom",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_bottom),
    },
    CopyCommandSpec {
        command: "scroll-down",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_scroll_down),
    },
    CopyCommandSpec {
        command: "scroll-down-and-cancel",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_down_and_cancel),
    },
    CopyCommandSpec {
        command: "scroll-exit-on",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_exit_on),
    },
    CopyCommandSpec {
        command: "scroll-exit-off",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_exit_off),
    },
    CopyCommandSpec {
        command: "scroll-exit-toggle",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_exit_toggle),
    },
    CopyCommandSpec {
        command: "scroll-middle",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_middle),
    },
    CopyCommandSpec {
        command: "scroll-to-mouse",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "e",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_scroll_to_mouse),
    },
    CopyCommandSpec {
        command: "scroll-top",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_top),
    },
    CopyCommandSpec {
        command: "scroll-up",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_scroll_up),
    },
    CopyCommandSpec {
        command: "search-again",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_again),
    },
    CopyCommandSpec {
        command: "search-backward",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward),
    },
    CopyCommandSpec {
        command: "search-backward-text",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward_text),
    },
    CopyCommandSpec {
        command: "search-backward-incremental",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 1,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward_incremental),
    },
    CopyCommandSpec {
        command: "search-forward",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward),
    },
    CopyCommandSpec {
        command: "search-forward-text",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward_text),
    },
    CopyCommandSpec {
        command: "search-forward-incremental",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 1,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward_incremental),
    },
    CopyCommandSpec {
        command: "search-reverse",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_reverse),
    },
    CopyCommandSpec {
        command: "select-line",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_select_line),
    },
    CopyCommandSpec {
        command: "select-output",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "a",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_select_output),
    },
    CopyCommandSpec {
        command: "select-word",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_select_word),
    },
    CopyCommandSpec {
        command: "selection-mode",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 1,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_selection_mode),
    },
    CopyCommandSpec {
        command: "set-mark",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_set_mark),
    },
    CopyCommandSpec {
        command: "start-of-line",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_start_of_line),
    },
    CopyCommandSpec {
        command: "stop-selection",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_stop_selection),
    },
    CopyCommandSpec {
        command: "toggle-position",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
            lower: 0,
            upper: 0,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_toggle_position),
    },
    CopyCommandSpec {
        command: "top-line",
        minargs: 0,
        maxargs: 0,
        args: CopyArgumentSpec {
            template: "",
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
            .as_bytes()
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
        pane_mode::reset_pane(command.server(), context.pane_key());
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
    use std::ptr;

    use bstr::ByteSlice;
    use soma_emulator::screen_write::screen_writer::ScreenWriter;
    use soma_format::format_tree::{FormatFlags, FormatTree};
    use soma_format::jobs::cache_identity::FormatTag;
    use soma_kernel::cell::Cell;
    use soma_kernel::geometry::Point;
    use soma_language::args::Args;
    use soma_language::argument_parse_spec::ArgumentParseSpec;
    use soma_text::utf8::utf8_char::Utf8Char;
    use soma_ui::mode::copy::mode::{WINDOW_COPY_MODE, window_copy_with_current_mode};

    use super::super::copy_render_state::{window_copy_set_line_numbers, window_copy_set_line_numbers_ctx};
    use super::super::interaction::{CopyCursorDrag, CopyLineNumberOverride, CopySelectionUnit};
    use super::super::scroll::window_copy_do_refresh;
    use super::*;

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
                ("append-selection", "", 0, false, CopyCommandClear::Always),
                ("begin-selection", "", 0, false, CopyCommandClear::Always),
                ("bottom-line", "", 0, true, CopyCommandClear::EmacsOnly),
                ("copy-end-of-line", "CP", 1, false, CopyCommandClear::Always),
                ("copy-pipe-end-of-line", "CP", 2, false, CopyCommandClear::Always),
                ("copy-output", "aCP", 1, false, CopyCommandClear::Always),
                ("copy-pipe-output", "aCP", 2, false, CopyCommandClear::Always),
                ("pipe-output", "a", 1, false, CopyCommandClear::Always),
                ("pipe-selection", "", 1, false, CopyCommandClear::Always),
                ("select-output", "a", 0, false, CopyCommandClear::Always),
                ("open-output", "a", 1, false, CopyCommandClear::Never),
                ("open-selection", "", 1, false, CopyCommandClear::Never),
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
        use soma_config::options::schema::{OptionKind, OptionScope};
        use soma_config::options::table::OPTIONS_TABLE;
        use soma_kernel::client_flags::ClientFlags;
        use soma_language::arg_string::ArgString;
        use soma_language::arg_value::ArgValue;
        use soma_mux::window::panes::Panes;
        use soma_mux::window::windows::Windows;
        use soma_server::{pane_create, pane_mode, window_lifecycle};
        use soma_test_harness::local_runtime;

        use super::*;
        use crate::test_fixtures::root::clients::register_test_client;
        use crate::test_fixtures::{CommandFixture, root};

        /// A registered copy pane with real mode dispatch, but no terminal client or PTY.
        fn with_copy_mode(run: impl FnOnce(&CommandFixture, &mut ModeCtx<'_>, &mut CopyCommandContext<'_>)) {
            local_runtime::run_local(|| async {
                let (core, _) = root::copy_state(8, 4);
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
                let window = window_lifecycle::create_window(core.server_borrow(), 8, 4, 0, 0);
                // Mode notifications release temporary pins; this unlinked fixture needs its own owner.
                Windows::new(mux).retain_window(window, b"copy command fixture");
                let pane_key = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
                mux.with_registry_and_screens_mut(|_, screens| {
                    let pane = screens
                        .get_mut(pane_key)
                        .unwrap();
                    core.ui_borrow()
                        .with_writer(|borrow| {
                            let mut writer = ScreenWriter::start(borrow, pane.base_mut());
                            for (column, byte) in b"abcdef"
                                .iter()
                                .copied()
                                .enumerate()
                            {
                                writer.set_cursor(Some(column as u32), Some(0));
                                writer.write_cell(&Cell {
                                    character: Utf8Char::from_byte(byte),
                                    ..Cell::default()
                                });
                            }
                            writer.finish();
                        });
                });
                let mut arguments = Args::default();
                assert!(crate::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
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
                pane_mode::reset_pane(core.server_borrow(), pane_key);
                window_lifecycle::release_window(core.server_borrow(), window, b"copy command fixture");
            })
            .unwrap();
        }

        #[test]
        fn viewport_steps_finish_before_scrollbar_effects() {
            use soma_deadline::deadline_kind::DeadlineKind;
            use soma_deadline::deadline_owner::DeadlineOwner;
            use soma_kernel::colour::colour::Colour;
            use soma_mux::mux_effects as soma_mux_mux_effects;
            use soma_mux::window::appearance::{ScrollbarMode, ScrollbarPosition};
            use soma_server::mux_effects;
            use soma_ui::mode::copy::copy_mode_state::CopyBacking;

            use super::super::super::copy_cursor::window_copy_scroll_to_ctx;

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
                let mut backing = CopyBacking::default();
                backing.init(
                    core.ui_borrow()
                        .screen_resources(),
                    8,
                    4,
                    4,
                );
                core.ui_borrow()
                    .with_writer(|borrow| {
                        let mut writer = ScreenWriter::start(borrow, &mut *backing);
                        for _ in 0..7 {
                            writer.linefeed(false, Colour::Default);
                        }
                        writer.finish();
                    });
                {
                    let mut data = command
                        .state()
                        .borrow_mut();
                    data.replace_backing(backing);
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
                let mut fx = soma_mux_mux_effects::MuxEffects::new();
                Panes::new(mux).hide_scrollbar(pane, &mut fx);
                mux_effects::flush(core.server_borrow(), &mut fx);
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
            use soma_emulator::input::parser::input_parser::InputOwner;
            use soma_emulator::input::parser::input_parser_handle::InputParserHandle;
            use soma_emulator::input::parser::pane;
            use soma_emulator::screen_write::target::WriterTarget;
            use soma_ui::mode::copy::copy_mode_state::CopyBacking;

            with_copy_mode(|core, context, command| {
                let server = core.server_borrow();
                let parser =
                    server.with_input(None, |input| InputParserHandle::new(input, InputOwner::default()));
                let owner = parser.owner();
                let parse_backing = |bytes: &[u8]| {
                    let mut backing = CopyBacking::default();
                    backing.init(
                        core.ui_borrow()
                            .screen_resources(),
                        8,
                        4,
                        0,
                    );
                    server.with_input(None, |input| {
                        input
                            .emulator()
                            .with_input_parser(owner, |parser| {
                                pane::input_parse_screen(
                                    input,
                                    parser,
                                    &mut *backing,
                                    None,
                                    WriterTarget::Detached,
                                    bytes,
                                );
                            })
                            .unwrap();
                    });
                    backing
                };
                let backing = parse_backing(b"\x1b]133;A\x07ab\x1b]133;C\x07cde\x1b]133;D;0\x07f");
                command
                    .state()
                    .borrow_mut()
                    .replace_backing(backing);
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
                let backing = parse_backing(
                    b"\r\x1b]133;A\x07ab\x1b]133;C\x07cde\x1b]133;D;0\x07f\x1b[3G\x1b]133;D;0\x07",
                );
                command
                    .state()
                    .borrow_mut()
                    .replace_backing(backing);
                server.with_input(None, |input| parser.release(input));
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
                    .find(|entry| entry.name == "cursor-left")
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
            use soma_kernel::model_key;

            use crate::test_fixtures::root::clients::{
                install_status_deadline_orders, register_test_client_with_session, session,
            };

            with_copy_mode(|core, context, command| {
                let clients = core.client_borrow();
                let is_read_only = |key: Option<model_key::ClientKey>| {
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
                    template: "",
                    lower: 1,
                    upper: 1,
                    cb: None,
                }
                .parse(&mut [ArgValue::from("send-keys"), ArgValue::from("begin-selection")], b"send-keys", b"")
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
                for words in [vec!["unknown-copy-command"], vec!["cursor-left", "-z"]] {
                    let mut values = vec![ArgValue::from("send-keys")];
                    values.extend(
                        words
                            .into_iter()
                            .map(ArgValue::from),
                    );
                    let arguments = ArgumentParseSpec {
                        template: "",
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
                for name in ["search-forward", "search-backward-text"] {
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
            use bstr::BString;
            use soma_format::format_tree::FormatTree;
            use soma_format::jobs::cache_identity::FormatTag;
            use soma_ui::mode::copy::interaction::SearchDirection;

            use crate::mode::copy::copy_search::window_copy_search_ctx;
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
                    let mut formats =
                        FormatTree::new(core.format_borrow(), None, None, FormatTag::None, Default::default());
                    formats.defaults_by_key(None, None, None, Some(context.pane_key()));
                    assert_eq!(formats.expand(b"#{search_count}:#{search_count_partial}"), b"1:0");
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
            use bstr::BString;
            use soma_format::format_tree::FormatTree;
            use soma_format::jobs::cache_identity::FormatTag;
            use soma_ui::mode::copy::copy_search::window_copy_search_marks_ctx;
            use soma_ui::mode::copy::interaction::SearchDirection;

            use crate::mode::copy::copy_search::window_copy_search_ctx;
            // Given
            with_copy_mode(|core, context, command| {
                for (text, regex, found, scanned) in [
                    (b"bc".as_slice(), false, true, true),
                    (b"zz", false, false, true),
                    (b"[", true, false, false),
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
                        let mut formats = FormatTree::new(
                            core.format_borrow(),
                            None,
                            None,
                            FormatTag::None,
                            Default::default(),
                        );
                        formats.defaults_by_key(None, None, None, Some(context.pane_key()));
                        assert_eq!(
                            formats.expand(b"#{search_count}:#{search_count_partial}"),
                            if found { b"1:0" } else { b"0:0" }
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
            use soma_language::catalogue::registration;

            // Given
            with_copy_mode(|_, context, command| {
                let entry = WINDOW_COPY_CMD_TABLE
                    .iter()
                    .find(|entry| entry.name == "search-forward")
                    .unwrap();
                for (text, expand, accepted, expected) in [
                    (b"raw\xff".as_slice(), false, true, b"raw\xff".as_slice()),
                    (b"", false, false, b"raw\xff"),
                    (b"#{copy_cursor_x}", true, true, b"0"),
                    (b"#{@missing}", true, false, b"0"),
                ] {
                    command
                        .state()
                        .borrow_mut()
                        .cursor_mut()
                        .position_mut()
                        .x = 0;
                    let mut arguments = Args::default();
                    if expand {
                        arguments.set(b'F', None, false);
                    }
                    let mut values = [
                        ArgValue::from("send-keys"),
                        ArgValue::String(ArgString::from(b"search-forward")),
                        ArgValue::String(ArgString::from(text)),
                    ];
                    let send_keys = registration::cmd_find(b"send-keys").unwrap();
                    let binding = send_keys
                        .args
                        .parse(&mut values, b"send-keys", b"")
                        .unwrap();
                    let parsed = parse_copy(
                        &binding,
                        entry.args,
                        entry
                            .name
                            .as_bytes(),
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
                        tree.defaults_by_key(None, None, None, Some(context.pane_key()));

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
                    ("line-numbers-off", b"0"),
                    ("line-numbers-on", b"1"),
                    ("line-numbers-toggle", b"0"),
                    ("line-numbers-toggle", b"1"),
                    ("line-numbers-off", b"0"),
                ] {
                    // When
                    let entry = WINDOW_COPY_CMD_TABLE
                        .iter()
                        .find(|entry| entry.name == name)
                        .unwrap();
                    assert_eq!((entry.handler)(context, command), CopyCommandAction::Nothing, "{name:?}");
                    let mut tree =
                        FormatTree::new(core.format_borrow(), None, None, FormatTag::None, FormatFlags::empty());
                    tree.defaults_by_key(None, None, None, Some(context.pane_key()));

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
                        core.ui_borrow()
                            .with_writer(|borrow| {
                                let mut writer = ScreenWriter::start(borrow, pane.base_mut());
                                writer.set_cursor(Some(0), Some(0));
                                writer.write_cell(&Cell {
                                    character: Utf8Char::from_byte(0xff),
                                    ..Cell::default()
                                });
                                writer.finish();
                            });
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
