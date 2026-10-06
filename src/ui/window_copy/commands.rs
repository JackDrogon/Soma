use super::*;
use crate::error::{ClientError, Error, Message};
use crate::format::{FormatFlags, FormatTag};
use crate::terminal::tty_keys::mouse_button::{BUTTON_MASK, WHEEL_DOWN, WHEEL_UP};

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
pub(super) struct CopyCommandContext<'a> {
    args: &'a Args,
    pub(super) wargs: Args,
    pub(super) mouse: Option<&'a mut MouseEvent>,
    pub(super) client: Option<crate::mux::model::ClientKey>,
    pub(super) session: Option<SessionKey>,
    winlink: Option<crate::mux::model::WinLinkKey>,
    pub(super) state: Rc<RefCell<CopyModeState>>,
}

impl CopyCommandContext<'_> {
    pub(super) fn is_dragging(&self, core: &CoreState) -> bool {
        core.with_registry(|registry| {
            self.client
                .and_then(|key| registry.client(key))
                .is_some_and(|client| {
                    client
                        .tty()
                        .is_dragging()
                })
        })
    }

    pub(super) fn expanded_output(&self, context: &ModeCtx<'_>, pipe: bool) -> CopyOutput {
        let arguments = &self.wargs;
        let session = self.session;
        let set_paste = arguments.flag_count(b'P') == 0;
        let set_clipboard = arguments.flag_count(b'C') == 0;
        let expand = |format: &BStr| {
            let mut tree = FormatTree::new(context.core(), None, None, FormatTag::None, FormatFlags::empty());
            tree.defaults_by_key(self.client, self.session, self.winlink, Some(context.pane_key()));
            tree.expand(format)
        };
        let prefix_argument = if pipe && arguments.count() == 2 {
            arguments.string(1)
        } else if !pipe && arguments.count() == 1 {
            arguments.string(0)
        } else {
            None
        };
        let prefix = prefix_argument.map(expand);
        let command = if pipe && session.is_some() {
            match arguments.string(0) {
                Some(value) if !value.is_empty() => Some(expand(value)),
                _ => None,
            }
        } else {
            None
        };
        CopyOutput::new(prefix, command, session, set_paste, set_clipboard)
    }

    pub(super) fn expand_search_string(&self, context: &ModeCtx<'_>) -> bool {
        let arguments = &self.wargs;
        let Some(search) = arguments.string(0) else {
            return false;
        };
        if search.is_empty() {
            return false;
        }
        let original_arguments = self.args;
        let search = if original_arguments.flag_count(b'F') != 0 {
            let mut tree = FormatTree::new(context.core(), None, None, FormatTag::None, FormatFlags::empty());
            tree.defaults_by_key(None, None, None, Some(context.pane_key()));
            let expanded = tree.expand(search);
            if expanded.is_empty() {
                return false;
            }
            BString::from(c_string_bytes(&expanded))
        } else {
            BString::from(c_string_bytes(search))
        };
        self.state
            .borrow_mut()
            .search_mut()
            .replace_text(Some(search));
        true
    }
}
pub(super) struct CopyCommand {
    name: &'static CStr,
    args: ArgumentParseSpec,
    readonly: bool,
    clear: CopyCommandClear,
    handler: fn(&mut ModeCtx<'_>, &mut CopyCommandContext<'_>) -> CopyCommandAction,
}
pub(super) const WINDOW_COPY_SEARCH_TIMEOUT: Duration = Duration::from_micros(10000);
pub(super) const WINDOW_COPY_SEARCH_ALL_TIMEOUT: Duration = Duration::from_micros(200);
pub(super) const WINDOW_COPY_SEARCH_MAX_LINE: u32 = 2000;
pub(super) const WINDOW_COPY_DRAG_REPEAT_TIME: Duration = Duration::from_micros(50000);
pub(super) const WINDOW_COPY_REFRESH_INTERVAL: Duration = Duration::from_micros(50000);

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

static WINDOW_COPY_CMD_TABLE: [CopyCommand; 99] = copy_commands![
    CopyCommandSpec {
        command: b"append-selection\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_append_selection),
    },
    CopyCommandSpec {
        command: b"append-selection-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_append_selection_and_cancel),
    },
    CopyCommandSpec {
        command: b"back-to-indentation\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_back_to_indentation),
    },
    CopyCommandSpec {
        command: b"begin-selection\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_begin_selection),
    },
    CopyCommandSpec {
        command: b"bottom-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_bottom_line),
    },
    CopyCommandSpec {
        command: b"cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_cancel,),
    },
    CopyCommandSpec {
        command: b"clear-selection\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_clear_selection),
    },
    CopyCommandSpec {
        command: b"copy-end-of-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_end_of_line),
    },
    CopyCommandSpec {
        command: b"copy-end-of-line-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_end_of_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-pipe-end-of-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0,
            upper: 2,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_end_of_line),
    },
    CopyCommandSpec {
        command: b"copy-pipe-end-of-line-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0,
            upper: 2,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_end_of_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_line),
    },
    CopyCommandSpec {
        command: b"copy-line-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-pipe-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0,
            upper: 2,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_line),
    },
    CopyCommandSpec {
        command: b"copy-pipe-line-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0,
            upper: 2,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-pipe-no-clear\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0,
            upper: 2,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_copy_pipe_no_clear),
    },
    CopyCommandSpec {
        command: b"copy-pipe\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0,
            upper: 2,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe),
    },
    CopyCommandSpec {
        command: b"copy-pipe-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0,
            upper: 2,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-selection-no-clear\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_copy_selection_no_clear),
    },
    CopyCommandSpec {
        command: b"copy-selection\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_selection),
    },
    CopyCommandSpec {
        command: b"copy-selection-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_selection_and_cancel),
    },
    CopyCommandSpec {
        command: b"cursor-down\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_down),
    },
    CopyCommandSpec {
        command: b"cursor-down-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_cursor_down_and_cancel),
    },
    CopyCommandSpec {
        command: b"cursor-left\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_left),
    },
    CopyCommandSpec {
        command: b"cursor-right\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_right),
    },
    CopyCommandSpec {
        command: b"cursor-up\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_up),
    },
    CopyCommandSpec {
        command: b"cursor-centre-vertical\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_centre_vertical),
    },
    CopyCommandSpec {
        command: b"cursor-centre-horizontal\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_centre_horizontal),
    },
    CopyCommandSpec {
        command: b"end-of-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_end_of_line),
    },
    CopyCommandSpec {
        command: b"goto-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1,
            upper: 1,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_goto_line),
    },
    CopyCommandSpec {
        command: b"halfpage-down\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_halfpage_down),
    },
    CopyCommandSpec {
        command: b"halfpage-down-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_halfpage_down_and_cancel),
    },
    CopyCommandSpec {
        command: b"halfpage-up\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_halfpage_up),
    },
    CopyCommandSpec {
        command: b"history-bottom\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_history_bottom),
    },
    CopyCommandSpec {
        command: b"history-top\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_history_top),
    },
    CopyCommandSpec {
        command: b"jump-again\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_again),
    },
    CopyCommandSpec {
        command: b"jump-backward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_backward),
    },
    CopyCommandSpec {
        command: b"jump-forward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_forward),
    },
    CopyCommandSpec {
        command: b"jump-reverse\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_reverse),
    },
    CopyCommandSpec {
        command: b"jump-to-backward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_to_backward),
    },
    CopyCommandSpec {
        command: b"jump-to-forward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_to_forward),
    },
    CopyCommandSpec {
        command: b"jump-to-mark\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_jump_to_mark),
    },
    CopyCommandSpec {
        command: b"line-numbers-on\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_line_numbers_on),
    },
    CopyCommandSpec {
        command: b"line-numbers-off\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_line_numbers_off),
    },
    CopyCommandSpec {
        command: b"line-numbers-toggle\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_line_numbers_toggle),
    },
    CopyCommandSpec {
        command: b"next-prompt\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"o",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_next_prompt),
    },
    CopyCommandSpec {
        command: b"previous-prompt\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"o",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_previous_prompt),
    },
    CopyCommandSpec {
        command: b"middle-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_middle_line),
    },
    CopyCommandSpec {
        command: b"next-matching-bracket\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_next_matching_bracket),
    },
    CopyCommandSpec {
        command: b"next-paragraph\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_paragraph),
    },
    CopyCommandSpec {
        command: b"next-space\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_space),
    },
    CopyCommandSpec {
        command: b"next-space-end\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_space_end),
    },
    CopyCommandSpec {
        command: b"next-word\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_word),
    },
    CopyCommandSpec {
        command: b"next-word-end\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_word_end),
    },
    CopyCommandSpec {
        command: b"other-end\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_other_end),
    },
    CopyCommandSpec {
        command: b"page-down\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_page_down),
    },
    CopyCommandSpec {
        command: b"page-down-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_page_down_and_cancel),
    },
    CopyCommandSpec {
        command: b"page-up\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_page_up),
    },
    CopyCommandSpec {
        command: b"pipe-no-clear\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_pipe_no_clear),
    },
    CopyCommandSpec {
        command: b"pipe\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_pipe,),
    },
    CopyCommandSpec {
        command: b"pipe-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_pipe_and_cancel),
    },
    CopyCommandSpec {
        command: b"previous-matching-bracket\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_previous_matching_bracket),
    },
    CopyCommandSpec {
        command: b"previous-paragraph\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_previous_paragraph),
    },
    CopyCommandSpec {
        command: b"previous-space\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_previous_space),
    },
    CopyCommandSpec {
        command: b"previous-word\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_previous_word),
    },
    CopyCommandSpec {
        command: b"recentre-top-bottom\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_recentre_top_bottom),
    },
    CopyCommandSpec {
        command: b"rectangle-on\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_on),
    },
    CopyCommandSpec {
        command: b"rectangle-off\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_off),
    },
    CopyCommandSpec {
        command: b"rectangle-toggle\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_toggle),
    },
    CopyCommandSpec {
        command: b"refresh-on\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_on),
    },
    CopyCommandSpec {
        command: b"refresh-off\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_off),
    },
    CopyCommandSpec {
        command: b"refresh-now\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_now),
    },
    CopyCommandSpec {
        command: b"refresh-toggle\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_toggle),
    },
    CopyCommandSpec {
        command: b"scroll-bottom\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_bottom),
    },
    CopyCommandSpec {
        command: b"scroll-down\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_scroll_down),
    },
    CopyCommandSpec {
        command: b"scroll-down-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_down_and_cancel),
    },
    CopyCommandSpec {
        command: b"scroll-exit-on\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_exit_on),
    },
    CopyCommandSpec {
        command: b"scroll-exit-off\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_exit_off),
    },
    CopyCommandSpec {
        command: b"scroll-exit-toggle\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_exit_toggle),
    },
    CopyCommandSpec {
        command: b"scroll-middle\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_middle),
    },
    CopyCommandSpec {
        command: b"scroll-to-mouse\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"e",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_scroll_to_mouse),
    },
    CopyCommandSpec {
        command: b"scroll-top\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_top),
    },
    CopyCommandSpec {
        command: b"scroll-up\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_scroll_up),
    },
    CopyCommandSpec {
        command: b"search-again\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_again),
    },
    CopyCommandSpec {
        command: b"search-backward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward),
    },
    CopyCommandSpec {
        command: b"search-backward-text\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward_text),
    },
    CopyCommandSpec {
        command: b"search-backward-incremental\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward_incremental),
    },
    CopyCommandSpec {
        command: b"search-forward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward),
    },
    CopyCommandSpec {
        command: b"search-forward-text\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward_text),
    },
    CopyCommandSpec {
        command: b"search-forward-incremental\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward_incremental),
    },
    CopyCommandSpec {
        command: b"search-reverse\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_reverse),
    },
    CopyCommandSpec {
        command: b"select-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_select_line),
    },
    CopyCommandSpec {
        command: b"select-word\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_select_word),
    },
    CopyCommandSpec {
        command: b"selection-mode\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 1,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_selection_mode),
    },
    CopyCommandSpec {
        command: b"set-mark\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_set_mark),
    },
    CopyCommandSpec {
        command: b"start-of-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_start_of_line),
    },
    CopyCommandSpec {
        command: b"stop-selection\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: 0,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_stop_selection),
    },
    CopyCommandSpec {
        command: b"toggle-position\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_toggle_position),
    },
    CopyCommandSpec {
        command: b"top-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: 0,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_top_line),
    },
];
pub(super) const WINDOW_COPY_CMD_FLAG_READONLY: u32 = 0x1;
pub(super) fn window_copy_mode_command(context: &mut ModeCtx<'_>, arguments: ModeCommandArgs<'_>) {
    let state = context.state::<CopyModeState>();
    let mut mouse = arguments.mouse;
    let original_arguments = arguments.arguments;
    if original_arguments.count() == 0 {
        return;
    }
    let command = original_arguments
        .string(0)
        .expect("nonempty argument list has a command");
    if let Some(mouse) = mouse.as_deref_mut()
        && mouse.valid
        && !matches!(mouse.button & BUTTON_MASK, WHEEL_UP | WHEEL_DOWN)
    {
        CopyCtx::new(context).move_mouse(mouse);
        if !window_copy_mode_is_current(context) {
            return;
        }
    }
    let mut action = CopyCommandAction::Move;
    let mut clear = CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER;
    for entry in &WINDOW_COPY_CMD_TABLE {
        if entry
            .name
            .to_bytes()
            != command
        {
            continue;
        }
        let readonly = context
            .core()
            .with_registry(|registry| {
                arguments
                    .client
                    .and_then(|key| registry.client(key))
                    .is_some_and(|client| {
                        client
                            .flags()
                            .intersects(crate::app::server_client::ClientFlags::READ_ONLY)
                    })
            });
        if readonly && !entry.readonly {
            let error = Error::from(ClientError::ConnectionReadOnly);
            status_message_plain(context.core(), arguments.client, |message| message.bytes(&error.message()));
            return;
        }
        // Mode commands borrow the binding's original Args; handlers still read its flags.
        let mut values = original_arguments
            .values()
            .to_vec();
        let parsed = match entry
            .args
            .parse(&mut values, command, b"")
        {
            Ok(parsed) => parsed,
            Err(_) => break,
        };
        let mut cs = CopyCommandContext {
            args: original_arguments,
            wargs: parsed,
            mouse,
            client: arguments.client,
            session: arguments.session,
            winlink: arguments.winlink,
            state: Rc::clone(&state),
        };
        clear = entry.clear;
        action = (entry.handler)(context, &mut cs);
        break;
    }
    if !window_copy_mode_is_current(context) {
        return;
    }
    let has_search_marks = state
        .borrow()
        .search()
        .has_marks();
    if !command.starts_with(b"search-") && has_search_marks {
        let keys = ModeKeys::from(option_number(context.core(), context.window_owner(), b"mode-keys"));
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
        context
            .core()
            .modes()
            .reset_pane(context.pane_key());
    } else if action == CopyCommandAction::Redraw {
        window_copy_redraw_screen_ctx(context);
    } else if action == CopyCommandAction::Move {
        window_copy_redraw_lines_ctx(context, 0, 1);
    }
}

pub(super) fn window_copy_dispatch<T>(
    core: &CoreState,
    mode_id: ModeId,
    callback: impl FnOnce(&mut ModeCtx<'_>) -> T,
) -> T {
    core.modes()
        .with_mode(mode_id, callback)
        .expect("copy mode disappeared during dispatch")
}

#[cfg(test)]
mod tests {
    use super::*;

    mod metadata {
        use super::*;

        /// Given the command table, when reading argument and clear policies, then translated defaults stay intact.
        #[test]
        fn argument_limits_and_clear_policies_match_the_command_contract() {
            // Given
            assert_eq!(WINDOW_COPY_CMD_TABLE.len(), 99);
            for (name, template, upper, readonly, clear) in [
                (c"append-selection", c"", 0, false, CopyCommandClear::Always),
                (c"begin-selection", c"", 0, false, CopyCommandClear::Always),
                (c"bottom-line", c"", 0, true, CopyCommandClear::EmacsOnly),
                (c"copy-end-of-line", c"CP", 1, false, CopyCommandClear::Always),
                (c"copy-pipe-end-of-line", c"CP", 2, false, CopyCommandClear::Always),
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
                assert!(
                    entry
                        .args
                        .cb
                        .is_none(),
                    "{name:?} unexpectedly parses special arguments"
                );
                assert_eq!(entry.readonly, readonly, "{name:?}");
                assert!(entry.clear == clear, "{name:?} clear policy changed");
            }
        }
    }

    mod handlers {
        use super::*;
        use crate::command::arguments::{ArgString, ArgValue};
        use crate::config::options::{OPTIONS_TABLE, OptionKind, OptionScope};

        /// A registered copy pane with real mode dispatch, but no terminal client or PTY.
        fn with_copy_mode(run: impl FnOnce(&mut ModeCtx<'_>, &mut CopyCommandContext)) {
            // Cursor redraws arm the window offset deadline, which needs a Tokio timer.
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("copy mode runtime");
            let _entered = runtime.enter();
            let (core, _) = state::test_support::copy_state(8, 4);
            for definition in OPTIONS_TABLE {
                if definition.kind == OptionKind::Command {
                    continue;
                }
                if definition
                    .scope
                    .contains(OptionScope::SERVER)
                {
                    core.global_options()
                        .borrow_mut()
                        .set_default(&core, definition);
                } else if definition
                    .scope
                    .contains(OptionScope::WINDOW)
                {
                    core.global_window_options()
                        .borrow_mut()
                        .set_default(&core, definition);
                } else {
                    core.global_session_options()
                        .borrow_mut()
                        .set_default(&core, definition);
                }
            }
            let window = core
                .windows()
                .create_window(8, 4, 0, 0);
            // Mode notifications release temporary pins; this unlinked fixture needs its own owner.
            core.windows()
                .retain_window(window, b"copy command fixture");
            let pane_key = core
                .panes()
                .add(window, None, 0, Default::default());
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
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
            assert!(
                core.modes()
                    .set_pane(pane_key, Some(pane_key), &WINDOW_COPY_MODE, None, None, Some(&mut arguments))
            );
            window_copy_with_current_mode(&core, pane_key, |context| {
                let mut command = CopyCommandContext {
                    args: &arguments,
                    wargs: Args::default(),
                    mouse: None,
                    client: None,
                    session: None,
                    winlink: None,
                    state: context.state::<CopyModeState>(),
                };
                run(context, &mut command);
            })
            .expect("fixture mode remains live");
            core.modes()
                .reset_pane(pane_key);
            core.windows()
                .release_window(window, b"copy command fixture");
        }

        /// Given a copy cursor at column four, when left is repeated twice, then the table moves it to two.
        #[test]
        fn cursor_handler_honours_repeat_count() {
            // Given
            with_copy_mode(|context, command| {
                command
                    .state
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
                        .state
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
            with_copy_mode(|context, command| {
                // Given
                let core = context.core();
                let client = crate::app::server_client::test_support::register_test_client(core, b"copy-drag");
                command.client = Some(client);
                assert!(!command.is_dragging(core));

                // When / Then
                core.with_registry_mut(|registry| {
                    let client = registry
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
                assert!(command.is_dragging(core));
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .tty_mut()
                        .end_drag();
                });
                assert!(!command.is_dragging(core));
            });
        }

        /// Given a word selection in motion, when stopped, then the unit and drag reset without cancelling.
        #[test]
        fn stopping_selection_resets_drag_and_unit() {
            // Given
            with_copy_mode(|context, command| {
                command
                    .state
                    .borrow_mut()
                    .selection_mut()
                    .mode_mut()
                    .unit = CopySelectionUnit::Word;
                // When
                let action = window_copy_cmd_stop_selection(context, command);
                // Then
                let state = command
                    .state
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
            with_copy_mode(|context, command| {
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
                            .state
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
            with_copy_mode(|context, command| {
                for (text, regex, direction, start, expected) in [
                    (b"bc".as_slice(), false, SearchDirection::Forward, 0, 3),
                    (b"bc", false, SearchDirection::Backward, 5, 1),
                    (b"b[cd]", true, SearchDirection::Forward, 0, 3),
                    (b"bc", true, SearchDirection::Forward, 0, 3),
                ] {
                    {
                        let mut state = command
                            .state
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
                    let found = window_copy_search_ctx(context, direction, regex);
                    // Then
                    assert!(found, "text={text:?}, direction={direction:?}");
                    let state = command
                        .state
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
                    context
                        .core()
                        .with_registry(|registry| {
                            let pane = registry
                                .pane(context.pane_key())
                                .unwrap();
                            assert_eq!(pane.search(), (Some(text.as_bstr()), text == b"b[cd]"));
                        });
                }
            });
        }

        /// Given valid, absent and invalid patterns, when searching and rescanning, then failures clear only marks.
        #[test]
        fn search_and_mark_failures_preserve_text() {
            // Given
            with_copy_mode(|context, command| {
                for (text, regex, found, scanned, count) in [
                    (b"bc".as_slice(), false, true, true, Some(1)),
                    (b"zz", false, false, true, Some(0)),
                    (b"[", true, false, false, None),
                ] {
                    command
                        .state
                        .borrow_mut()
                        .search_mut()
                        .replace_text(Some(BString::from(text)));
                    // When
                    assert_eq!(
                        window_copy_search_ctx(context, SearchDirection::Forward, regex),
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
                        .state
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
            with_copy_mode(|context, command| {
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
                        ArgValue::String(ArgString::from(b"search-forward")),
                        ArgValue::String(ArgString::from(text)),
                    ];
                    let expanded_command = CopyCommandContext {
                        args: &arguments,
                        wargs: entry
                            .args
                            .parse(
                                &mut values,
                                entry
                                    .name
                                    .to_bytes(),
                                b"",
                            )
                            .unwrap(),
                        mouse: None,
                        client: None,
                        session: None,
                        winlink: None,
                        state: command
                            .state
                            .clone(),
                    };
                    // When
                    assert_eq!(expanded_command.expand_search_string(context), accepted, "text={text:?}");
                    // Then
                    assert_eq!(
                        command
                            .state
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
            with_copy_mode(|context, command| {
                let window = context.window_key();
                context
                    .core()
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
                            .state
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
            with_copy_mode(|context, command| {
                let window = context.window_key();
                for configured in 0..=4 {
                    context
                        .core()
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
                        window_copy_set_line_numbers(context.core(), context.pane_key(), enabled);
                        let mut tree =
                            FormatTree::new(context.core(), None, None, FormatTag::None, FormatFlags::empty());
                        window_copy_mode_formats(context, &mut tree);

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
                                .state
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
            with_copy_mode(|context, command| {
                let window = context.window_key();
                context
                    .core()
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
                        FormatTree::new(context.core(), None, None, FormatTag::None, FormatFlags::empty());
                    window_copy_mode_formats(context, &mut tree);

                    // Then
                    assert_eq!(tree.expand(b"#{copy_line_numbers}"), expected.as_slice());
                }
            });
        }

        /// Given the bottom of history, when scroll-down-and-cancel runs, then cancellation is explicit.
        #[test]
        fn cancel_handlers_return_cancel_at_the_history_bottom() {
            // Given
            with_copy_mode(|context, command| {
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
            with_copy_mode(|context, command| {
                let backing_address = {
                    let data = command
                        .state
                        .borrow();
                    ptr::from_ref(&**data.backing())
                };
                context
                    .core()
                    .with_registry_mut(|registry| {
                        let pane = registry
                            .pane_mut(context.pane_key())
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
                    .state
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
