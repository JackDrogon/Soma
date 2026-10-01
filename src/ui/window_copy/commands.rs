use super::*;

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
    pub(super) wargs: Box<Args>,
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
                        .tty
                        .mouse_drag_flag
                        != 0
                })
        })
    }

    pub(super) fn expanded_output(&self, context: &ModeCtx<'_>, pipe: bool) -> CopyOutput {
        let arguments = &self.wargs;
        let session = self.session;
        let set_paste = arguments.flag_count(b'P') == 0;
        let set_clipboard = arguments.flag_count(b'C') == 0;
        let expand = |format: &BStr| {
            let mut tree =
                FormatTree::new_for_keys(context.core(), crate::format::FormatContext::Jobs, None, None, 0, 0);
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

    pub(super) fn expand_search_string(&self, context: &ModeCtx<'_>) -> i32 {
        let arguments = &self.wargs;
        let Some(search) = arguments.string(0) else {
            return 0;
        };
        if search.is_empty() {
            return 0;
        }
        let original_arguments = self.args;
        if original_arguments.flag_count(b'F') != 0 {
            let mut tree =
                FormatTree::new_for_keys(context.core(), crate::format::FormatContext::Jobs, None, None, 0, 0);
            tree.defaults_by_key(None, None, None, Some(context.pane_key()));
            let expanded = tree.expand(search);
            if expanded.is_empty() {
                return 0;
            }
            let mut state = self
                .state
                .borrow_mut();

            state.searchstr = Some(BString::from(c_string_bytes(&expanded)));
        } else {
            let mut state = self
                .state
                .borrow_mut();

            state.searchstr = Some(BString::from(c_string_bytes(search)));
        }
        1
    }
}
pub(super) struct CopyCommand {
    name: &'static CStr,
    args: ArgumentParseSpec,
    readonly: bool,
    clear: CopyCommandClear,
    handler: fn(&mut ModeCtx<'_>, &mut CopyCommandContext<'_>) -> CopyCommandAction,
}
pub use crate::platform::libc_bindings::UCHAR_MAX;
pub use crate::platform::libc_bindings::{INT_MAX, REG_NOTBOL, UINT_MAX};
pub const MODEKEY_EMACS: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const MODEKEY_VI: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const MOUSE_MASK_BUTTONS: ::core::ffi::c_int = 195 as ::core::ffi::c_int;
pub const MOUSE_WHEEL_UP: ::core::ffi::c_int = 64 as ::core::ffi::c_int;
pub const MOUSE_WHEEL_DOWN: ::core::ffi::c_int = 65 as ::core::ffi::c_int;

pub const WINDOW_COPY_SEARCH_TIMEOUT: ::core::ffi::c_int = 10000 as ::core::ffi::c_int;
pub const WINDOW_COPY_SEARCH_ALL_TIMEOUT: ::core::ffi::c_int = 200 as ::core::ffi::c_int;
pub const WINDOW_COPY_SEARCH_MAX_LINE: ::core::ffi::c_int = 2000 as ::core::ffi::c_int;
pub const WINDOW_COPY_DRAG_REPEAT_TIME: ::core::ffi::c_int = 50000 as ::core::ffi::c_int;
pub const WINDOW_COPY_REFRESH_INTERVAL: ::core::ffi::c_int = 50000 as ::core::ffi::c_int;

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

static window_copy_cmd_table: [CopyCommand; 99] = copy_commands![
    CopyCommandSpec {
        command: b"append-selection\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_append_selection),
    },
    CopyCommandSpec {
        command: b"append-selection-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_append_selection_and_cancel),
    },
    CopyCommandSpec {
        command: b"back-to-indentation\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_begin_selection),
    },
    CopyCommandSpec {
        command: b"bottom-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_clear_selection),
    },
    CopyCommandSpec {
        command: b"copy-end-of-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_end_of_line),
    },
    CopyCommandSpec {
        command: b"copy-end-of-line-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_end_of_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-pipe-end-of-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_end_of_line),
    },
    CopyCommandSpec {
        command: b"copy-pipe-end-of-line-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_end_of_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_line),
    },
    CopyCommandSpec {
        command: b"copy-line-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-pipe-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_line),
    },
    CopyCommandSpec {
        command: b"copy-pipe-line-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-pipe-no-clear\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_copy_pipe_no_clear),
    },
    CopyCommandSpec {
        command: b"copy-pipe\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe),
    },
    CopyCommandSpec {
        command: b"copy-pipe-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-selection-no-clear\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_copy_selection_no_clear),
    },
    CopyCommandSpec {
        command: b"copy-selection\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_selection),
    },
    CopyCommandSpec {
        command: b"copy-selection-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_selection_and_cancel),
    },
    CopyCommandSpec {
        command: b"cursor-down\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_again),
    },
    CopyCommandSpec {
        command: b"jump-backward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_backward),
    },
    CopyCommandSpec {
        command: b"jump-forward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_forward),
    },
    CopyCommandSpec {
        command: b"jump-reverse\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_reverse),
    },
    CopyCommandSpec {
        command: b"jump-to-backward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_to_backward),
    },
    CopyCommandSpec {
        command: b"jump-to-forward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_to_forward),
    },
    CopyCommandSpec {
        command: b"jump-to-mark\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_other_end),
    },
    CopyCommandSpec {
        command: b"page-down\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_pipe_no_clear),
    },
    CopyCommandSpec {
        command: b"pipe\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_pipe,),
    },
    CopyCommandSpec {
        command: b"pipe-and-cancel\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_pipe_and_cancel),
    },
    CopyCommandSpec {
        command: b"previous-matching-bracket\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_on),
    },
    CopyCommandSpec {
        command: b"rectangle-off\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_off),
    },
    CopyCommandSpec {
        command: b"rectangle-toggle\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_toggle),
    },
    CopyCommandSpec {
        command: b"refresh-on\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_again),
    },
    CopyCommandSpec {
        command: b"search-backward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward),
    },
    CopyCommandSpec {
        command: b"search-backward-text\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward_text),
    },
    CopyCommandSpec {
        command: b"search-backward-incremental\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward_incremental),
    },
    CopyCommandSpec {
        command: b"search-forward\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward),
    },
    CopyCommandSpec {
        command: b"search-forward-text\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward_text),
    },
    CopyCommandSpec {
        command: b"search-forward-incremental\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward_incremental),
    },
    CopyCommandSpec {
        command: b"search-reverse\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_reverse),
    },
    CopyCommandSpec {
        command: b"select-line\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_select_line),
    },
    CopyCommandSpec {
        command: b"select-word\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_select_word),
    },
    CopyCommandSpec {
        command: b"selection-mode\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_selection_mode),
    },
    CopyCommandSpec {
        command: b"set-mark\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_stop_selection),
    },
    CopyCommandSpec {
        command: b"toggle-position\0",
        minargs: 0,
        maxargs: 0,
        args: ArgumentParseSpec {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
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
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_top_line),
    },
];
pub const WINDOW_COPY_CMD_FLAG_READONLY: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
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
        && !(mouse.button & MOUSE_MASK_BUTTONS as u32 == MOUSE_WHEEL_UP as u32
            || mouse.button & MOUSE_MASK_BUTTONS as u32 == MOUSE_WHEEL_DOWN as u32)
    {
        window_copy_move_mouse(context.core(), mouse);
        if !window_copy_mode_is_current(context) {
            return;
        }
    }
    let mut action = CopyCommandAction::Move;
    let mut clear = CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER;
    for entry in &window_copy_cmd_table {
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
                            .flags
                            .intersects(crate::app::server_client::ClientFlags::READ_ONLY)
                    })
            });
        if readonly && !entry.readonly {
            status_message_set(context.core(), arguments.client, -1, 1, 0, 0, |message| {
                message.bytes(b"client is read-only")
            });
            return;
        }
        let parsed = match args_parse(&entry.args, original_arguments.values()) {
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
        .searchmark
        .is_some();
    if !command.starts_with(b"search-") && has_search_marks {
        let keys = option_number(context.core(), context.window_owner(), b"mode-keys") as i32;
        if clear == CopyCommandClear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY && keys == MODEKEY_VI {
            clear = CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER;
        }
        if clear != CopyCommandClear::WINDOW_COPY_CMD_CLEAR_NEVER {
            window_copy_clear_marks_ctx(context);
            let mut state = state.borrow_mut();
            state.searchy = -1;
            state.searchx = state.searchy;
        }
        if action == CopyCommandAction::Move {
            action = CopyCommandAction::Redraw;
        }
    }
    context.set_prefix(1);
    if action == CopyCommandAction::Cancel {
        window_pane_reset_mode(context.core(), context.pane_key());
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

    mod handlers {
        use super::*;
        use crate::config::options::{OPTIONS_TABLE, OptionKind, OptionScope};
        use crate::mux::window::{window_empty, window_pane_set_mode};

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
            let model = core.handle();
            let mut window = Box::new(window_empty());
            window.model = Some(model);
            window.offset_deadline_order = Some(
                core.allocate_deadline_order()
                    .unwrap(),
            );
            let mut pane = Box::new(Pane::empty());
            pane.model = Some(model);
            pane.sx = 8;
            pane.sy = 4;
            pane.base_mut()
                .init(&core, 8, 4, 0);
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
            let pane_key = core.with_registry_mut(|registry| {
                let window_key = registry
                    .try_insert_window(window)
                    .unwrap_or_else(|_| panic!("window fixture"));
                let window = registry
                    .window_mut(window_key)
                    .unwrap();
                window.key = Some(window_key);
                pane.set_window(window);
                assert_eq!(registry.pin_window(window_key), Ok(1));
                let pane_key = registry
                    .try_insert_pane(pane)
                    .unwrap_or_else(|_| panic!("pane fixture"));
                registry
                    .pane_mut(pane_key)
                    .unwrap()
                    .key = Some(pane_key);
                registry
                    .window_mut(window_key)
                    .unwrap()
                    .panes
                    .push(pane_key);
                pane_key
            });
            let mut arguments = Args::default();
            assert_eq!(
                window_pane_set_mode(
                    &core,
                    pane_key,
                    Some(pane_key),
                    &window_copy_mode,
                    None,
                    None,
                    Some(&mut arguments)
                ),
                0
            );
            window_copy_with_current_mode(&core, pane_key, |context| {
                let mut command = CopyCommandContext {
                    args: &arguments,
                    wargs: Box::default(),
                    mouse: None,
                    client: None,
                    session: None,
                    winlink: None,
                    state: context.state::<CopyModeState>(),
                };
                run(context, &mut command);
            })
            .expect("fixture mode remains live");
            window_pane_reset_mode(&core, pane_key);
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
                let entry = window_copy_cmd_table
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
                    let entry = window_copy_cmd_table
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
                            .searchtype,
                        CopySearchOrJump::Off
                    );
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
                    ptr::from_ref(&*data.backing)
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
                    data.backing
                        .grid()
                        .cell(0, 0)
                        .character
                        .first_byte(),
                    0xff
                );
                assert_eq!(ptr::from_ref(&*data.backing), backing_address);
            });
        }
    }
}
