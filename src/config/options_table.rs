//! Option schema: every option tmux knows, with its kind, scope, limits, default and help text.
//!
//! Entry order is part of the user-visible contract: `show-options`, option prefix matching and
//! customize mode walk the table in this order, as they walked the C table.

use crate::config::key_string::{Key, KeyModifiers};
use crate::mux::window::pane_lines;
use crate::ui::menu::box_lines;
use std::ffi::CStr;

// Stored choice and number defaults, spelled as tmux names them.
const ALERT_ANY: i64 = 1;
const ALERT_OTHER: i64 = 3;
const VISUAL_OFF: i64 = 0;
const MODEKEY_EMACS: i64 = 0;
const PANE_BORDER_COLOUR: i64 = 1;
const WINDOW_SIZE_LATEST: i64 = 3;
const PANE_STATUS_OFF: i64 = 0;
const PANE_SCROLLBARS_OFF: i64 = 0;
const PANE_SCROLLBARS_RIGHT: i64 = 0;
const INPUT_BUF_DEFAULT_SIZE: i64 = 1048576;
const TMUX_MOUSE: i64 = 1;
const TMUX_LOCK_CMD: &CStr = c"lock -np";
const TMUX_TERM: &CStr = c"tmux-256color";
// The platform's `_PATH_BSHELL` and `_PATH_VI`; a test keeps them equal to `libc_bindings`,
// whose C-array form cannot become a `&CStr` in a constant without `unsafe`.
const PATH_BSHELL: &CStr = c"/bin/sh";
const PATH_VI: &CStr = c"/usr/bin/vi";

/// What value an option holds, which decides how it is parsed, stored and printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionKind {
    String,
    Number,
    Key,
    Colour,
    Flag,
    Choice,
    Command,
}

bitflags::bitflags! {
    /// The option trees an option can be set in; a window option that can also be set on
    /// a single pane has both `WINDOW` and `PANE`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct OptionScope: u32 {
        const SERVER = 0x1;
        const SESSION = 0x2;
        const WINDOW = 0x4;
        const PANE = 0x8;
    }
}

bitflags::bitflags! {
    /// Rules an option follows on top of its kind.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct OptionFlags: u32 {
        /// The value is an indexed array of items rather than a single value.
        const ARRAY = 0x1;
        /// The option is a hook: an array of commands run when its event happens.
        const HOOK = 0x2;
        /// A string value must parse as a style.
        const STYLE = 0x4;
        /// A string value must parse as a colour.
        const COLOUR = 0x8;
    }
}

/// One option's schema entry.
///
/// Text stays in C-string form because option storage and its callers still take names and
/// defaults as C strings; it can become `str` once the value store is Rust.
#[derive(Debug)]
pub struct OptionDef {
    pub name: &'static CStr,
    /// Mirrors the upstream schema; no current option sets it.
    pub alternative_name: Option<&'static CStr>,
    pub kind: OptionKind,
    pub scope: OptionScope,
    pub flags: OptionFlags,
    /// Inclusive range of a number option.
    pub minimum: u32,
    pub maximum: u32,
    /// Names of a choice option's values, indexed by the stored number.
    pub choices: &'static [&'static CStr],
    /// Default of a string or command option, or of an array option without `default_array`.
    pub default_string: Option<&'static CStr>,
    /// Default of a number, key, colour, flag or choice option.
    pub default_number: i64,
    /// Initial items of an array option whose default cannot be one separated string.
    pub default_array: &'static [&'static CStr],
    /// Item separator when a string is split into array items or appended to a string option;
    /// each of those callers has its own fallback when it is `None`.
    pub separator: Option<&'static CStr>,
    /// `fnmatch` pattern a string value must match.
    pub pattern: Option<&'static CStr>,
    /// Help text shown in customize mode.
    pub text: &'static CStr,
    /// Unit shown after the value in customize mode.
    pub unit: Option<&'static CStr>,
}

impl OptionDef {
    /// Fields an entry does not mention, as the C table's designated initialisers left them zero.
    pub const UNSPECIFIED: OptionDef = OptionDef {
        name: c"",
        alternative_name: None,
        kind: OptionKind::String,
        scope: OptionScope::empty(),
        flags: OptionFlags::empty(),
        minimum: 0,
        maximum: 0,
        choices: &[],
        default_string: None,
        default_number: 0,
        default_array: &[],
        separator: None,
        pattern: None,
        text: c"",
        unit: None,
    };

    /// A hook option: an initially empty array of commands (upstream `OPTIONS_TABLE_HOOK`).
    const fn hook(name: &'static CStr, scope: OptionScope, text: &'static CStr) -> OptionDef {
        OptionDef {
            name,
            kind: OptionKind::Command,
            scope,
            flags: OptionFlags::ARRAY.union(OptionFlags::HOOK),
            default_string: Some(c""),
            separator: Some(c""),
            text,
            ..OptionDef::UNSPECIFIED
        }
    }

    /// The default text of a string or command option, or of an array option without
    /// `default_array`; the table tests check that every such option has one.
    pub fn default_text(&self) -> &'static CStr {
        self.default_string
            .expect("the option schema gives this option a default string")
    }
}

/// Builds a `&CStr` from `concat!` output at compile time, since `c"..."` literals cannot be
/// concatenated.
const fn c_str_literal(text: &'static str) -> &'static CStr {
    match CStr::from_bytes_with_nul(text.as_bytes()) {
        Ok(text) => text,
        Err(_) => panic!("option schema text must end with its only NUL"),
    }
}

/// The hook run after a command completes (upstream `OPTIONS_TABLE_AFTER_HOOK`).
macro_rules! after_hook {
    ($command:literal) => {
        OptionDef::hook(
            c_str_literal(concat!("after-", $command, "\0")),
            OptionScope::SESSION,
            c_str_literal(concat!("Run after the ", $command, " command completes.\0")),
        )
    };
}

const MODE_KEYS_CHOICES: &[&CStr] = &[c"emacs", c"vi"];
const CLOCK_MODE_STYLE_CHOICES: &[&CStr] = &[c"12", c"24", c"12-with-seconds", c"24-with-seconds"];
const STATUS_CHOICES: &[&CStr] = &[c"off", c"on", c"2", c"3", c"4", c"5"];
const MESSAGE_LINE_CHOICES: &[&CStr] = &[c"0", c"1", c"2", c"3", c"4"];
const STATUS_KEYS_CHOICES: &[&CStr] = &[c"emacs", c"vi"];
const STATUS_JUSTIFY_CHOICES: &[&CStr] = &[c"left", c"centre", c"right", c"absolute-centre"];
const STATUS_POSITION_CHOICES: &[&CStr] = &[c"top", c"bottom"];
const BELL_ACTION_CHOICES: &[&CStr] = &[c"none", c"any", c"current", c"other"];
const VISUAL_BELL_CHOICES: &[&CStr] = &[c"off", c"on", c"both"];
const CURSOR_STYLE_CHOICES: &[&CStr] =
    &[c"default", c"blinking-block", c"block", c"blinking-underline", c"underline", c"blinking-bar", c"bar"];
const PANE_SCROLLBARS_CHOICES: &[&CStr] = &[c"off", c"modal", c"on", c"auto-hide"];
const PANE_SCROLLBARS_POSITION_CHOICES: &[&CStr] = &[c"right", c"left"];
const PANE_STATUS_CHOICES: &[&CStr] = &[c"off", c"top", c"bottom", c"top-floating", c"bottom-floating"];
const PANE_BORDER_INDICATORS_CHOICES: &[&CStr] = &[c"off", c"colour", c"arrows", c"both"];
const PANE_BORDER_LINES_CHOICES: &[&CStr] =
    &[c"single", c"double", c"heavy", c"simple", c"number", c"spaces", c"none", c"rounded"];
const POPUP_BORDER_LINES_CHOICES: &[&CStr] =
    &[c"single", c"double", c"heavy", c"simple", c"rounded", c"padded", c"none"];
const SET_CLIPBOARD_CHOICES: &[&CStr] = &[c"off", c"external", c"on"];
const GET_CLIPBOARD_CHOICES: &[&CStr] = &[c"off", c"buffer", c"request", c"both"];
const WINDOW_SIZE_CHOICES: &[&CStr] = &[c"largest", c"smallest", c"manual", c"latest"];
const REMAIN_ON_EXIT_CHOICES: &[&CStr] = &[c"off", c"on", c"failed", c"key", c"failed-key"];
const DESTROY_UNATTACHED_CHOICES: &[&CStr] = &[c"off", c"on", c"keep-last", c"keep-group"];
const DETACH_ON_DESTROY_CHOICES: &[&CStr] = &[c"off", c"on", c"no-detached", c"previous", c"next"];
const EXTENDED_KEYS_CHOICES: &[&CStr] = &[c"off", c"on", c"always"];
const EXTENDED_KEYS_FORMAT_CHOICES: &[&CStr] = &[c"csi-u", c"xterm"];
const ALLOW_PASSTHROUGH_CHOICES: &[&CStr] = &[c"off", c"on", c"all"];
const THEME_CHOICES: &[&CStr] = &[c"detect", c"terminal", c"light", c"dark"];
const COPY_MODE_LINE_NUMBERS_CHOICES: &[&CStr] = &[c"off", c"default", c"absolute", c"relative", c"hybrid"];

/// Default `status-format` lines: the window list, the pane list and the session list.
const STATUS_FORMAT_DEFAULT: &[&CStr] = &[
    c"#[align=left range=left #{E:status-left-style}]#[push-default]#{T;=/#{status-left-length}:status-left}#[pop-default]#[norange default]#[list=on align=#{status-justify}]#[list=left-marker]<#[list=right-marker]>#[list=on]#{W:#[range=window|#{window_index} #{E:window-status-style}#{?#{&&:#{window_last_flag},#{!=:#{E:window-status-last-style},default}}, #{E:window-status-last-style},}#{?#{&&:#{window_bell_flag},#{!=:#{E:window-status-bell-style},default}}, #{E:window-status-bell-style},#{?#{&&:#{||:#{window_activity_flag},#{window_silence_flag}},#{!=:#{E:window-status-activity-style},default}}, #{E:window-status-activity-style},}}]#[push-default]#{T:window-status-format}#[pop-default]#[norange default]#{?loop_last_flag,,#{E:window-status-separator}},#[range=window|#{window_index} list=focus #{?#{!=:#{E:window-status-current-style},default},#{E:window-status-current-style},#{E:window-status-style}}#{?#{&&:#{window_last_flag},#{!=:#{E:window-status-last-style},default}}, #{E:window-status-last-style},}#{?#{&&:#{window_bell_flag},#{!=:#{E:window-status-bell-style},default}}, #{E:window-status-bell-style},#{?#{&&:#{||:#{window_activity_flag},#{window_silence_flag}},#{!=:#{E:window-status-activity-style},default}}, #{E:window-status-activity-style},}}]#[push-default]#{T:window-status-current-format}#[pop-default]#[norange list=on default]#{?loop_last_flag,,#{E:window-status-separator}}}#[nolist align=right range=right #{E:status-right-style}]#[push-default]#{T;=/#{status-right-length}:status-right}#[pop-default]#[norange default]",
    c"#[align=left]#{R: ,#{n:#{session_name}}}P: #[norange default]#[list=on align=#{status-justify}]#[list=left-marker]<#[list=right-marker]>#[list=on]#{P:#[range=pane|#{pane_id} #{E:pane-status-style}]#[push-default]#{T:window-pane-status-format}#[pop-default]#[norange list=on default]  ,#[range=pane|#{pane_id} list=focus #{?#{!=:#{E:pane-status-current-style},default},#{E:pane-status-current-style},#{E:pane-status-style}}]#[push-default]#{T:window-pane-current-status-format}#[pop-default]#[norange list=on default] }",
    c"#[align=left]#{R: ,#{n:#{session_name}}}S: #[norange default]#[list=on align=#{status-justify}]#[list=left-marker]<#[list=right-marker]>#[list=on]#{S:#[range=session|#{session_id} #{E:session-status-style}]#[push-default]#S#{session_alert}#[pop-default]#[norange list=on default]  ,#[range=session|#{session_id} list=focus #{?#{!=:#{E:session-status-current-style},default},#{E:session-status-current-style},#{E:session-status-style}}]#[push-default]#S*#{session_alert}#[pop-default]#[norange list=on default] }",
];

/// Old option names, the American spellings, accepted in place of the current name.
pub static OPTION_NAME_ALIASES: &[(&CStr, &CStr)] = &[
    (c"display-panes-color", c"display-panes-colour"),
    (c"display-panes-active-color", c"display-panes-active-colour"),
    (c"clock-mode-color", c"clock-mode-colour"),
    (c"cursor-color", c"cursor-colour"),
    (c"prompt-cursor-color", c"prompt-cursor-colour"),
    (c"prompt-command-cursor-color", c"prompt-command-cursor-colour"),
    (c"pane-colors", c"pane-colours"),
];

/// Every option, in the C table's order.
pub static OPTIONS_TABLE: &[OptionDef] = &[
    OptionDef {
        name: c"backspace",
        kind: OptionKind::Key,
        scope: OptionScope::SERVER,
        default_number: 0x7f,
        text: c"The key to send for backspace.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"buffer-limit",
        kind: OptionKind::Number,
        scope: OptionScope::SERVER,
        minimum: 1,
        maximum: i32::MAX as u32,
        default_number: 50,
        text: c"The maximum number of automatic buffers. When this is reached, the oldest buffer is deleted.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"clear-on-attach",
        kind: OptionKind::Flag,
        scope: OptionScope::SERVER,
        default_number: 1,
        text: c"Whether to use the alternate screen and clear it when a client is attached. When disabled, tmux does not enter the alternate screen on attach so terminal content before tmux remains in scrollback.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"command-alias",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::ARRAY,
        default_string: Some(c"split-pane=split-window,splitp=split-window,server-info=show-messages -JT,info=show-messages -JT,choose-window=choose-tree -w,choose-session=choose-tree -s"),
        separator: Some(c","),
        text: c"Array of command aliases. Each entry is an alias and a command separated by '='.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"codepoint-widths",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::ARRAY,
        default_string: Some(c""),
        separator: Some(c","),
        text: c"Array of override widths for Unicode codepoints.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"copy-command",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        default_string: Some(c""),
        text: c"Shell command run when text is copied. If empty, no command is run.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"cursor-colour",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        flags: OptionFlags::COLOUR,
        default_string: Some(c""),
        text: c"Colour of the cursor.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"cursor-style",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        choices: CURSOR_STYLE_CHOICES,
        default_number: 0,
        text: c"Style of the cursor.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"default-client-command",
        kind: OptionKind::Command,
        scope: OptionScope::SERVER,
        default_string: Some(c"new-session"),
        text: c"Default command to run when tmux is run without a command.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"default-terminal",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        default_string: Some(TMUX_TERM),
        text: c"Default for the 'TERM' environment variable.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"editor",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        default_string: Some(PATH_VI),
        text: c"Editor run to edit files.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"escape-time",
        kind: OptionKind::Number,
        scope: OptionScope::SERVER,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 10,
        text: c"Time to wait before assuming a key is Escape.",
        unit: Some(c"milliseconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"exit-empty",
        kind: OptionKind::Flag,
        scope: OptionScope::SERVER,
        default_number: 1,
        text: c"Whether the server should exit if there are no sessions.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"exit-unattached",
        kind: OptionKind::Flag,
        scope: OptionScope::SERVER,
        default_number: 0,
        text: c"Whether the server should exit if there are no attached clients.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"extended-keys",
        kind: OptionKind::Choice,
        scope: OptionScope::SERVER,
        choices: EXTENDED_KEYS_CHOICES,
        default_number: 0,
        text: c"Whether to request extended key sequences from terminals that support it.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"extended-keys-format",
        kind: OptionKind::Choice,
        scope: OptionScope::SERVER,
        choices: EXTENDED_KEYS_FORMAT_CHOICES,
        default_number: 1,
        text: c"The format of emitted extended key sequences.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"focus-events",
        kind: OptionKind::Flag,
        scope: OptionScope::SERVER,
        default_number: 0,
        text: c"Whether to send focus events to applications.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"get-clipboard",
        kind: OptionKind::Choice,
        scope: OptionScope::SERVER,
        choices: GET_CLIPBOARD_CHOICES,
        default_number: 1,
        text: c"When an application requests the clipboard, whether to ignore the request ('off'); respond with the newest buffer ('buffer'); request the clipboard from the most recently used terminal ('request'); or to request the clipboard, create a buffer, and send it to the application ('both').",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"history-file",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        default_string: Some(c""),
        text: c"Location of the command prompt history file. Empty does not write a history file.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"input-buffer-size",
        kind: OptionKind::Number,
        scope: OptionScope::SERVER,
        minimum: INPUT_BUF_DEFAULT_SIZE as u32,
        maximum: u32::MAX,
        default_number: INPUT_BUF_DEFAULT_SIZE,
        text: c"Number of bytes accepted in a single input before dropping.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"menu-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"bg=themedarkgrey,fg=themewhite"),
        separator: Some(c","),
        text: c"Default style of menu.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"menu-selected-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"bg=themeyellow,fg=themeblack"),
        separator: Some(c","),
        text: c"Default style of selected menu item.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"menu-border-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"bg=themedarkgrey,fg=themelightgrey"),
        separator: Some(c","),
        text: c"Default style of menu borders.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"menu-border-lines",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: POPUP_BORDER_LINES_CHOICES,
        default_number: box_lines::BOX_LINES_SINGLE.0 as i64,
        text: c"Type of characters used to draw menu border lines. Some of these are only supported on terminals with UTF-8 support.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"message-limit",
        kind: OptionKind::Number,
        scope: OptionScope::SERVER,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 1000,
        text: c"Maximum number of server messages to keep.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"prefix-timeout",
        kind: OptionKind::Number,
        scope: OptionScope::SERVER,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 0,
        text: c"The timeout for the prefix key if no subsequent key is pressed. Zero means disabled.",
        unit: Some(c"milliseconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"prompt-history-limit",
        kind: OptionKind::Number,
        scope: OptionScope::SERVER,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 100,
        text: c"Maximum number of commands to keep in history.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"set-clipboard",
        kind: OptionKind::Choice,
        scope: OptionScope::SERVER,
        choices: SET_CLIPBOARD_CHOICES,
        default_number: 1,
        text: c"Whether to attempt to set the system clipboard ('on' or 'external') and whether to allow applications to create paste buffers with an escape sequence ('on' only).",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"terminal-overrides",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::ARRAY,
        default_string: Some(c"linux*:AX@"),
        separator: Some(c","),
        text: c"List of terminal capabilities overrides.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"terminal-features",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::ARRAY,
        default_string: Some(c"xterm*:clipboard:ccolour:cstyle:focus:title,screen*:title,rxvt*:ignorefkeys"),
        separator: Some(c","),
        text: c"List of terminal features, used if they cannot be automatically detected.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"theme",
        kind: OptionKind::Choice,
        scope: OptionScope::SERVER,
        choices: THEME_CHOICES,
        default_number: 0,
        text: c"Whether tmux should detect the terminal theme, use terminal ANSI colours, or force the light or dark theme.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"dark-theme-black",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},gray5,black}"),
        text: c"Dark theme colour for black.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"dark-theme-white",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},gray90,white}"),
        text: c"Dark theme colour for white.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"dark-theme-light-grey",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},gray70,white}"),
        text: c"Dark theme colour for light grey.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"dark-theme-dark-grey",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},gray15,black}"),
        text: c"Dark theme colour for dark grey.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"dark-theme-green",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},yellowgreen,green}"),
        text: c"Dark theme colour for green.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"dark-theme-yellow",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},darkgoldenrod,yellow}"),
        text: c"Dark theme colour for yellow.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"dark-theme-red",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},indianred,red}"),
        text: c"Dark theme colour for red.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"dark-theme-blue",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},skyblue3,blue}"),
        text: c"Dark theme colour for blue.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"dark-theme-cyan",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},cadetblue,cyan}"),
        text: c"Dark theme colour for cyan.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"dark-theme-magenta",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},mediumpurple,magenta}"),
        text: c"Dark theme colour for magenta.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"light-theme-black",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},gray10,black}"),
        text: c"Light theme colour for black.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"light-theme-white",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},gray95,white}"),
        text: c"Light theme colour for white.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"light-theme-light-grey",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},gray80,white}"),
        text: c"Light theme colour for light grey.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"light-theme-dark-grey",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},gray45,black}"),
        text: c"Light theme colour for dark grey.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"light-theme-green",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},seagreen,green}"),
        text: c"Light theme colour for green.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"light-theme-yellow",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},darkgoldenrod,yellow}"),
        text: c"Light theme colour for yellow.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"light-theme-red",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},indianred4,red}"),
        text: c"Light theme colour for red.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"light-theme-blue",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},steelblue,blue}"),
        text: c"Light theme colour for blue.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"light-theme-cyan",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},darkcyan,cyan}"),
        text: c"Light theme colour for cyan.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"light-theme-magenta",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"#{?#{e|>=:#{client_colours},256},purple4,magenta}"),
        text: c"Light theme colour for magenta.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"user-keys",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::ARRAY,
        default_string: Some(c""),
        separator: Some(c","),
        text: c"User key assignments. Each sequence in the list is translated into a key: 'User0', 'User1' and so on.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"variation-selector-always-wide",
        kind: OptionKind::Flag,
        scope: OptionScope::SERVER,
        default_number: 1,
        text: c"If the Unicode VS16 codepoint should always be treated as a wide character.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"activity-action",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: BELL_ACTION_CHOICES,
        default_number: ALERT_OTHER,
        text: c"Action to take on an activity alert.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"assume-paste-time",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 1,
        text: c"Maximum time between input to assume it is pasting rather than typing.",
        unit: Some(c"milliseconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"base-index",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 0,
        text: c"Default index of the first window in each session.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"bell-action",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: BELL_ACTION_CHOICES,
        default_number: ALERT_ANY,
        text: c"Action to take on a bell alert.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"default-command",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some(c""),
        text: c"Default command to run in new panes. If empty, a shell is started.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"default-shell",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some(PATH_BSHELL),
        text: c"Location of default shell.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"default-size",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some(c"80x24"),
        pattern: Some(c"[0-9]*x[0-9]*"),
        text: c"Initial size of new sessions.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"destroy-unattached",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: DESTROY_UNATTACHED_CHOICES,
        default_number: 0,
        text: c"Whether to destroy sessions when they have no attached clients, or keep the last session whether in the group.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"detach-on-destroy",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: DETACH_ON_DESTROY_CHOICES,
        default_number: 1,
        text: c"Whether to detach when a session is destroyed, or switch the client to another session if any exist.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"display-time",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 750,
        text: c"Time for which status line messages should appear.",
        unit: Some(c"milliseconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"focus-follows-mouse",
        kind: OptionKind::Flag,
        scope: OptionScope::SESSION,
        default_number: 0,
        text: c"Whether moving the mouse into a pane selects it.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"history-limit",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 2000,
        text: c"Maximum number of lines to keep in the history for each pane. If changed, the new value applies only to new panes.",
        unit: Some(c"lines"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"initial-repeat-time",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: 2_000_000,
        default_number: 0,
        text: c"Time to wait for a key binding to repeat the first time the key is pressed, if it is bound with the '-r' flag. Subsequent presses use the 'repeat-time' option.",
        unit: Some(c"milliseconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"key-table",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some(c"root"),
        text: c"Default key table. Key presses are first looked up in this table.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"lock-after-time",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 0,
        text: c"Time after which a client is locked if not used.",
        unit: Some(c"seconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"lock-command",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some(TMUX_LOCK_CMD),
        text: c"Shell command to run to lock a client.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"message-command-style",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::STYLE,
        default_string: Some(c"bg=themeblack,fg=themeyellow,#{?#{m/r:(^|#,)IS(PANE|MODE)($|#,),#{prompt_flags}},,fill=themeblack}"),
        separator: Some(c","),
        text: c"Style of the command prompt when in command mode, if 'status-keys' is set to 'vi'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"message-format",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some(c"#[#{?#{command_prompt},#{E:message-command-style},#{E:message-style}}]#{message}"),
        text: c"Format string for the prompt and message area. The '#{message}' placeholder is replaced with the content.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"message-line",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: MESSAGE_LINE_CHOICES,
        default_number: 0,
        text: c"Position (line) of messages and the command prompt.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"message-style",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::STYLE,
        default_string: Some(c"bg=themeyellow,fg=themeblack,#{?#{m/r:(^|#,)IS(PANE|MODE)($|#,),#{prompt_flags}},,fill=themeyellow}"),
        separator: Some(c","),
        text: c"Style of messages and the command prompt. A 'fill' attribute controls background clearing and a 'width' attribute (fixed or percentage) constrains the prompt area width.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"mouse",
        kind: OptionKind::Flag,
        scope: OptionScope::SESSION,
        default_number: TMUX_MOUSE,
        text: c"Whether the mouse is recognised and mouse key bindings are executed. Applications inside panes can use the mouse even when 'off'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"prefix",
        kind: OptionKind::Key,
        scope: OptionScope::SESSION,
        default_number: Key::from_char('b').with_modifiers(KeyModifiers::CTRL).bits() as i64,
        text: c"The prefix key.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"prefix2",
        kind: OptionKind::Key,
        scope: OptionScope::SESSION,
        default_number: Key::NONE.bits() as i64,
        text: c"A second prefix key.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"renumber-windows",
        kind: OptionKind::Flag,
        scope: OptionScope::SESSION,
        default_number: 0,
        text: c"Whether windows are automatically renumbered rather than leaving gaps.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"repeat-time",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: 2_000_000,
        default_number: 500,
        text: c"Time to wait for a key binding to repeat, if it is bound with the '-r' flag.",
        unit: Some(c"milliseconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"set-titles",
        kind: OptionKind::Flag,
        scope: OptionScope::SESSION,
        default_number: 0,
        text: c"Whether to set the terminal title, if supported.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"set-titles-string",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some(c"#S:#I:#W - \"#T\" #{session_alerts}"),
        text: c"Format of the terminal title to set.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"silence-action",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: BELL_ACTION_CHOICES,
        default_number: ALERT_OTHER,
        text: c"Action to take on a silence alert.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"status",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: STATUS_CHOICES,
        default_number: 1,
        text: c"Number of lines in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"status-bg",
        kind: OptionKind::Colour,
        scope: OptionScope::SESSION,
        default_number: 8,
        text: c"Background colour of the status line. This option is deprecated, use 'status-style' instead.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"status-fg",
        kind: OptionKind::Colour,
        scope: OptionScope::SESSION,
        default_number: 8,
        text: c"Foreground colour of the status line. This option is deprecated, use 'status-style' instead.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"status-format",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::ARRAY,
        default_array: STATUS_FORMAT_DEFAULT,
        text: c"Formats for the status lines. Each array member is the format for one status line. The default status line is made up of several components which may be configured individually with other options such as 'status-left'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"status-interval",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 15,
        text: c"Number of seconds between status line updates.",
        unit: Some(c"seconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"status-justify",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: STATUS_JUSTIFY_CHOICES,
        default_number: 0,
        text: c"Position of the window list in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"status-keys",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: STATUS_KEYS_CHOICES,
        default_number: MODEKEY_EMACS,
        text: c"Key set to use at the command prompt.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"status-left",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some(c"[#{session_name}] "),
        text: c"Contents of the left side of the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"status-left-length",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: i16::MAX as u32,
        default_number: 10,
        text: c"Maximum width of the left side of the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"status-left-style",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::STYLE,
        default_string: Some(c"default"),
        separator: Some(c","),
        text: c"Style of the left side of the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"status-position",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: STATUS_POSITION_CHOICES,
        default_number: 1,
        text: c"Position of the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"status-right",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some(c"#{?window_bigger,[#{window_offset_x}#,#{window_offset_y}] ,}\"#{=21:pane_title}\" %H:%M %d-%b-%y"),
        text: c"Contents of the right side of the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"status-right-length",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: i16::MAX as u32,
        default_number: 40,
        text: c"Maximum width of the right side of the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"status-right-style",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::STYLE,
        default_string: Some(c"default"),
        separator: Some(c","),
        text: c"Style of the right side of the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"status-style",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::STYLE,
        default_string: Some(c"bg=themegreen,fg=themeblack"),
        separator: Some(c","),
        text: c"Style of the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"pane-status-current-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"underscore"),
        separator: Some(c","),
        text: c"Style of the current pane in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"pane-status-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"default"),
        separator: Some(c","),
        text: c"Style of panes in the status line, except the current pane.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"prompt-cursor-colour",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::COLOUR,
        default_string: Some(c""),
        text: c"Colour of the cursor when in the command prompt.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"prompt-command-cursor-colour",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::COLOUR,
        default_string: Some(c""),
        text: c"Colour of the cursor in the command prompt when in command mode, if 'status-keys' is set to 'vi'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"prompt-cursor-style",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: CURSOR_STYLE_CHOICES,
        default_number: 0,
        text: c"Style of the cursor when in the command prompt.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"prompt-command-cursor-style",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: CURSOR_STYLE_CHOICES,
        default_number: 0,
        text: c"Style of the cursor in the command prompt when in command mode, if 'status-keys' is set to 'vi'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"session-status-current-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"underscore"),
        separator: Some(c","),
        text: c"Style of the current session in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"session-status-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"default"),
        separator: Some(c","),
        text: c"Style of sessions in the status line, except the current session.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"update-environment",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::ARRAY,
        default_string: Some(c"DISPLAY KRB5CCNAME MSYSTEM SSH_ASKPASS SSH_AUTH_SOCK SSH_AGENT_PID SSH_CONNECTION WAYLAND_DISPLAY WINDOWID XAUTHORITY XDG_CURRENT_DESKTOP XDG_SESSION_DESKTOP XDG_SESSION_TYPE"),
        text: c"List of environment variables to update in the session environment when a client is attached.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"visual-activity",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: VISUAL_BELL_CHOICES,
        default_number: VISUAL_OFF,
        text: c"How activity alerts should be shown: a message ('on'), a message and a bell ('both') or nothing ('off').",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"visual-bell",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: VISUAL_BELL_CHOICES,
        default_number: VISUAL_OFF,
        text: c"How bell alerts should be shown: a message ('on'), a message and a bell ('both') or nothing ('off').",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"visual-silence",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: VISUAL_BELL_CHOICES,
        default_number: VISUAL_OFF,
        text: c"How silence alerts should be shown: a message ('on'), a message and a bell ('both') or nothing ('off').",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"word-separators",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some(c"!\"#$%&'()*+,-./:;<=>?@[\\]^`{|}~"),
        text: c"Characters considered to separate words; a space matches any character with the Unicode White_Space property.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"aggressive-resize",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW,
        default_number: 0,
        text: c"When 'window-size' is 'smallest', whether the maximum size of a window is the smallest attached session where it is the current window ('on') or the smallest session it is linked to ('off').",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"allow-passthrough",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        choices: ALLOW_PASSTHROUGH_CHOICES,
        default_number: 0,
        text: c"Whether applications are allowed to use the escape sequence to bypass tmux. Can be 'off' (disallowed), 'on' (allowed if the pane is visible), or 'all' (allowed even if the pane is invisible).",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"allow-rename",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_number: 0,
        text: c"Whether applications are allowed to use the escape sequence to rename windows.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"allow-set-title",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_number: 1,
        text: c"Whether applications are allowed to use the escape sequence to set the pane title.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"alternate-screen",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_number: 1,
        text: c"Whether applications are allowed to use the alternate screen.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"automatic-rename",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW,
        default_number: 1,
        text: c"Whether windows are automatically renamed.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"automatic-rename-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some(c"#{?pane_in_mode,[tmux],#{pane_current_command}}#{?pane_dead,[dead],}"),
        text: c"Format used to automatically rename windows.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"clock-mode-colour",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"themeblue"),
        text: c"Colour of the clock in clock mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"clock-mode-style",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: CLOCK_MODE_STYLE_CHOICES,
        default_number: 1,
        text: c"Time format of the clock in clock mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"display-panes-active-colour",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"themered"),
        text: c"Colour of the active pane for 'display-panes'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"display-panes-border-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"bg=themedarkgrey,fg=themelightgrey"),
        separator: Some(c","),
        text: c"Style of the pane borders in 'display-panes'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"display-panes-colour",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::COLOUR,
        default_string: Some(c"themeblue"),
        text: c"Colour of not active panes for 'display-panes'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"display-panes-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some(c"#[align=right]#{pane_unzoomed_width}x#{pane_unzoomed_height}"),
        text: c"Format of text shown by 'display-panes', expanded for each pane.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"display-panes-time",
        kind: OptionKind::Number,
        scope: OptionScope::WINDOW,
        minimum: 1,
        maximum: i32::MAX as u32,
        default_number: 1000,
        text: c"Time for which 'display-panes' should show pane numbers.",
        unit: Some(c"milliseconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"copy-mode-match-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"bg=themecyan,fg=themeblack"),
        separator: Some(c","),
        text: c"Style of search matches in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"copy-mode-current-match-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"bg=thememagenta,fg=themeblack"),
        separator: Some(c","),
        text: c"Style of the current search match in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"copy-mode-mark-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"bg=themeyellow,fg=themeblack"),
        separator: Some(c","),
        text: c"Style of the marked line in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"copy-mode-position-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_string: Some(c"#[align=right]#{t/p:top_line_time}#{?#{e|>:#{top_line_time},0}, ,}[#{copy_position}/#{copy_position_limit}]#{?search_timed_out, (timed out),#{?search_count, (#{search_count}#{?search_count_partial,+,} results),}}"),
        text: c"Format of the position indicator in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"copy-mode-position-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"#{E:mode-style}"),
        separator: Some(c","),
        text: c"Style of position indicator in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"copy-mode-selection-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"#{E:mode-style}"),
        separator: Some(c","),
        text: c"Style of selection in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"copy-mode-current-line-number-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"fg=themeyellow"),
        separator: Some(c","),
        text: c"Style of current line number in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"copy-mode-current-line-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"default"),
        separator: Some(c","),
        text: c"Style of the line containing the cursor in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"copy-mode-line-number-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"fg=themelightgrey,dim"),
        separator: Some(c","),
        text: c"Style of line numbers in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"copy-mode-line-numbers",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: COPY_MODE_LINE_NUMBERS_CHOICES,
        default_number: 0,
        text: c"Line number mode in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"fill-character",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some(c"#{?is_inside,#[bg=themedarkgrey] ,#[fg=themelightgrey]#[acs]~}"),
        text: c"Format used to fill unused parts of window.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"main-pane-height",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some(c"24"),
        text: c"Height of the main pane in the 'main-horizontal' layout. This may be a percentage, for example '10%'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"main-pane-width",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some(c"80"),
        text: c"Width of the main pane in the 'main-vertical' layout. This may be a percentage, for example '10%'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"mode-keys",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: MODE_KEYS_CHOICES,
        default_number: MODEKEY_EMACS,
        text: c"Key set used in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"mode-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"noattr,bg=themeyellow,fg=themeblack"),
        separator: Some(c","),
        text: c"Style of indicators and highlighting in modes.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"monitor-activity",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW,
        default_number: 0,
        text: c"Whether an alert is triggered by activity.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"monitor-bell",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW,
        default_number: 1,
        text: c"Whether an alert is triggered by a bell.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"monitor-silence",
        kind: OptionKind::Number,
        scope: OptionScope::WINDOW,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 0,
        text: c"Time after which an alert is triggered by silence. Zero means no alert.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"other-pane-height",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some(c"0"),
        text: c"Height of the other panes in the 'main-horizontal' layout. This may be a percentage, for example '10%'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"other-pane-width",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some(c"0"),
        text: c"Height of the other panes in the 'main-vertical' layout. This may be a percentage, for example '10%'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"pane-active-border-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        flags: OptionFlags::STYLE,
        default_string: Some(c"fg=#{?pane_modal_flag,themeblue,#{?pane_marked,thememagenta,#{?synchronize-panes,themered,#{?pane_in_mode,themeyellow,themegreen}}}}"),
        separator: Some(c","),
        text: c"Style of the active pane border.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"pane-base-index",
        kind: OptionKind::Number,
        scope: OptionScope::WINDOW,
        minimum: 0,
        maximum: u16::MAX as u32,
        default_number: 0,
        text: c"Index of the first pane in each window.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"pane-border-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_string: Some(c"#{?pane_active,#[reverse],}#{pane_index}#[default] \"#{pane_title}\"#{?#{mouse},#[align=right]#[range=control|7][#{?#{pane_floating_flag},t,f}]#[norange]#[range=control|8][#{?#{window_zoomed_flag},u,z}]#[norange]#[range=control|9][x]#[norange],}"),
        text: c"Format of text in the pane status lines.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"pane-border-indicators",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: PANE_BORDER_INDICATORS_CHOICES,
        default_number: PANE_BORDER_COLOUR,
        text: c"Whether to indicate the active pane by colouring border or displaying arrow markers.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"pane-border-lines",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        choices: PANE_BORDER_LINES_CHOICES,
        default_number: pane_lines::PANE_LINES_SINGLE.0 as i64,
        text: c"Type of characters used to draw pane border lines. Some of these are only supported on terminals with UTF-8 support.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"pane-border-status",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        choices: PANE_STATUS_CHOICES,
        default_number: PANE_STATUS_OFF,
        text: c"Position of the pane status lines.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"pane-border-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        flags: OptionFlags::STYLE,
        default_string: Some(c"fg=themelightgrey"),
        separator: Some(c","),
        text: c"Style of the pane status lines.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"pane-colours",
        kind: OptionKind::Colour,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        flags: OptionFlags::ARRAY,
        default_string: Some(c""),
        text: c"The default colour palette for colours zero to 255.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"pane-scrollbars",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: PANE_SCROLLBARS_CHOICES,
        default_number: PANE_SCROLLBARS_OFF,
        text: c"Pane scrollbar state: off, on, modal, or auto-hide.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"pane-scrollbars-timeout",
        kind: OptionKind::Number,
        scope: OptionScope::WINDOW,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 500,
        text: c"Time before modal and auto-hide pane scrollbars disappear.",
        unit: Some(c"milliseconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"pane-scrollbars-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        flags: OptionFlags::STYLE,
        default_string: Some(c"bg=themedarkgrey,fg=themelightgrey,width=1,pad=0"),
        separator: Some(c","),
        text: c"Style of the pane scrollbar.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"pane-scrollbars-position",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: PANE_SCROLLBARS_POSITION_CHOICES,
        default_number: PANE_SCROLLBARS_RIGHT,
        text: c"Pane scrollbar position.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"popup-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"bg=themedarkgrey,fg=themewhite"),
        separator: Some(c","),
        text: c"Default style of popups.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"popup-border-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"bg=themedarkgrey,fg=themelightgrey"),
        separator: Some(c","),
        text: c"Default style of popup borders.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"popup-border-lines",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: POPUP_BORDER_LINES_CHOICES,
        default_number: box_lines::BOX_LINES_SINGLE.0 as i64,
        text: c"Type of characters used to draw popup border lines. Some of these are only supported on terminals with UTF-8 support.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"remain-on-exit",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        choices: REMAIN_ON_EXIT_CHOICES,
        default_number: 0,
        text: c"Whether panes should remain ('on'), remain until a key is pressed after any exit ('key') or after a failure ('failed-key'), or be automatically killed ('off' or 'failed') when the program inside exits.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"remain-on-exit-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_string: Some(c"Pane is dead (#{?#{!=:#{pane_dead_status},},status #{pane_dead_status},}#{?#{!=:#{pane_dead_signal},},signal #{pane_dead_signal},}, #{t:pane_dead_time})"),
        text: c"Message shown after the program in a pane has exited, if remain-on-exit is enabled.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"scroll-on-clear",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_number: 1,
        text: c"Whether the contents of the screen should be scrolled intohistory when clearing the whole screen.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"switch-mode-match-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        flags: OptionFlags::STYLE,
        default_string: Some(c"bg=cyan fg=black"),
        separator: Some(c","),
        text: c"Style of matched characters in switch mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"synchronize-panes",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_number: 0,
        text: c"Whether typing should be sent to all panes simultaneously.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"tiled-layout-max-columns",
        kind: OptionKind::Number,
        scope: OptionScope::WINDOW,
        minimum: 0,
        maximum: u16::MAX as u32,
        default_number: 0,
        text: c"Maximum number of columns in the 'tiled' layout. A value of 0 means no limit.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"tree-mode-border-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"bg=themedarkgrey,fg=themelightgrey"),
        separator: Some(c","),
        text: c"Style of borders in tree mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"tree-mode-preview-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_string: Some(c"#{?pane_format,#{pane_index}:#{pane_title},#{window_index}:#{window_name}}"),
        text: c"Format of the preview indicator in tree mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"tree-mode-preview-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"fg=#{?#{||:#{&&:#{pane_format},#{pane_active}},#{&&:#{window_format},#{window_active}}},themered,themeblue}"),
        separator: Some(c","),
        text: c"Style of preview indicator in tree mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"tree-mode-selection-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"#{E:mode-style}"),
        separator: Some(c","),
        text: c"Style of the selected line in tree mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"window-active-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        flags: OptionFlags::STYLE,
        default_string: Some(c"default"),
        separator: Some(c","),
        text: c"Default style of the active pane.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"window-pane-current-status-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some(c"#P:[#T]#{?pane_flags,#{pane_flags}, }"),
        text: c"Format of the current window pane in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"window-pane-status-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some(c"#P:[#T]#{?pane_flags,#{pane_flags}, }"),
        text: c"Format of window panes in the status line, except the current pane.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"window-size",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: WINDOW_SIZE_CHOICES,
        default_number: WINDOW_SIZE_LATEST,
        text: c"How window size is calculated. 'latest' uses the size of the most recently used client, 'largest' the largest client, 'smallest' the smallest client and 'manual' a size set by the 'resize-window' command.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"window-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        flags: OptionFlags::STYLE,
        default_string: Some(c"default"),
        separator: Some(c","),
        text: c"Default style of panes that are not the active pane.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"window-status-activity-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"reverse"),
        separator: Some(c","),
        text: c"Style of windows in the status line with an activity alert.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"window-status-bell-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"reverse"),
        separator: Some(c","),
        text: c"Style of windows in the status line with a bell alert.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"window-status-current-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some(c"#I:#W#{?window_flags,#{window_flags}, }"),
        text: c"Format of the current window in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"window-status-current-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"underscore"),
        separator: Some(c","),
        text: c"Style of the current window in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"window-status-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some(c"#I:#W#{?window_flags,#{window_flags}, }"),
        text: c"Format of windows in the status line, except the current window.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"window-status-last-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"default"),
        separator: Some(c","),
        text: c"Style of the last window in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"window-status-separator",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some(c" "),
        text: c"Separator between windows in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"window-status-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(c"default"),
        separator: Some(c","),
        text: c"Style of windows in the status line, except the current and last windows.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"wrap-search",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW,
        default_number: 1,
        text: c"Whether searching in copy mode should wrap at the top or bottom.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: c"xterm-keys",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW,
        default_number: 1,
        text: c"Whether xterm-style function key sequences should be sent. This option is no longer used.",
        ..OptionDef::UNSPECIFIED
    },
    after_hook!("bind-key"),
    after_hook!("capture-pane"),
    after_hook!("copy-mode"),
    after_hook!("display-message"),
    after_hook!("display-panes"),
    after_hook!("kill-pane"),
    after_hook!("list-buffers"),
    after_hook!("list-clients"),
    after_hook!("list-keys"),
    after_hook!("list-panes"),
    after_hook!("list-sessions"),
    after_hook!("list-windows"),
    after_hook!("load-buffer"),
    after_hook!("lock-server"),
    after_hook!("new-session"),
    after_hook!("new-window"),
    after_hook!("paste-buffer"),
    after_hook!("pipe-pane"),
    after_hook!("refresh-client"),
    after_hook!("rename-session"),
    after_hook!("rename-window"),
    after_hook!("resize-pane"),
    after_hook!("resize-window"),
    after_hook!("save-buffer"),
    after_hook!("select-layout"),
    after_hook!("select-pane"),
    after_hook!("select-window"),
    after_hook!("send-keys"),
    after_hook!("set-buffer"),
    after_hook!("set-environment"),
    after_hook!("set-hook"),
    after_hook!("set-option"),
    after_hook!("show-environment"),
    after_hook!("show-messages"),
    after_hook!("show-options"),
    after_hook!("split-window"),
    after_hook!("swap-window"),
    after_hook!("unbind-key"),
    OptionDef::hook(
        c"alert-activity",
        OptionScope::SESSION,
        c"Run when a window has activity.",
    ),
    OptionDef::hook(
        c"alert-bell",
        OptionScope::SESSION,
        c"Run when a window has received a bell.",
    ),
    OptionDef::hook(
        c"alert-silence",
        OptionScope::SESSION,
        c"Run when a window has been silent.",
    ),
    OptionDef::hook(
        c"client-active",
        OptionScope::SESSION,
        c"Run when a client becomes the latest active client of its session.",
    ),
    OptionDef::hook(
        c"client-attached",
        OptionScope::SESSION,
        c"Run when a client is attached.",
    ),
    OptionDef::hook(
        c"client-created",
        OptionScope::SESSION,
        c"Run when a client is created.",
    ),
    OptionDef::hook(
        c"client-closed",
        OptionScope::SESSION,
        c"Run when a client is closed.",
    ),
    OptionDef::hook(
        c"client-detached",
        OptionScope::SESSION,
        c"Run when a client is detached.",
    ),
    OptionDef::hook(
        c"client-focus-in",
        OptionScope::SESSION,
        c"Run when focus enters a client.",
    ),
    OptionDef::hook(
        c"client-focus-out",
        OptionScope::SESSION,
        c"Run when focus exits a client.",
    ),
    OptionDef::hook(
        c"client-resized",
        OptionScope::SESSION,
        c"Run when a client is resized.",
    ),
    OptionDef::hook(
        c"client-session-changed",
        OptionScope::SESSION,
        c"Run when a client's attached session is changed.",
    ),
    OptionDef::hook(
        c"client-light-theme",
        OptionScope::SESSION,
        c"Run when a client switches to a light theme.",
    ),
    OptionDef::hook(
        c"client-dark-theme",
        OptionScope::SESSION,
        c"Run when a client switches to a dark theme.",
    ),
    OptionDef::hook(
        c"command-error",
        OptionScope::SESSION,
        c"Run when a command fails.",
    ),
    OptionDef::hook(
        c"marked-pane-changed",
        OptionScope::SESSION,
        c"Run when the marked pane is set or cleared.",
    ),
    OptionDef::hook(
        c"pane-activity",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when there is new output in a pane.",
    ),
    OptionDef::hook(
        c"pane-bell",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when a pane receives a bell.",
    ),
    OptionDef::hook(
        c"pane-command-finished",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when an OSC 133 command finishes in a pane.",
    ),
    OptionDef::hook(
        c"pane-command-started",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when an OSC 133 command starts in a pane.",
    ),
    OptionDef::hook(
        c"pane-created",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when a pane is created or respawned.",
    ),
    OptionDef::hook(
        c"pane-died",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when the program running in a pane exits, but remain-on-exit is on so the pane has not closed.",
    ),
    OptionDef::hook(
        c"pane-exited",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when the program running in a pane exits.",
    ),
    OptionDef::hook(
        c"pane-focus-in",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when the focus enters a pane, if the focus-events option is on.",
    ),
    OptionDef::hook(
        c"pane-focus-out",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when the focus exits a pane, if the focus-events option is on.",
    ),
    OptionDef::hook(
        c"pane-mode-changed",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when a pane changes mode.",
    ),
    OptionDef::hook(
        c"pane-mode-entered",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when a pane enters a mode.",
    ),
    OptionDef::hook(
        c"pane-mode-exited",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when a pane exits a mode.",
    ),
    OptionDef::hook(
        c"pane-moved",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when a pane is moved to another window.",
    ),
    OptionDef::hook(
        c"pane-prompt-closed",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when a prompt in a pane is closed.",
    ),
    OptionDef::hook(
        c"pane-prompt-opened",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when a prompt is opened in a pane.",
    ),
    OptionDef::hook(
        c"pane-resized",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when a pane is resized.",
    ),
    OptionDef::hook(
        c"pane-set-clipboard",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when the terminal clipboard is set using the xterm escape sequence.",
    ),
    OptionDef::hook(
        c"pane-shell-prompt",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when an OSC 133 shell prompt starts in a pane.",
    ),
    OptionDef::hook(
        c"pane-title-changed",
        OptionScope::WINDOW.union(OptionScope::PANE),
        c"Run when a pane title is changed.",
    ),
    OptionDef::hook(
        c"session-closed",
        OptionScope::SESSION,
        c"Run when a session is closed.",
    ),
    OptionDef::hook(
        c"session-created",
        OptionScope::SESSION,
        c"Run when a new session is created.",
    ),
    OptionDef::hook(
        c"session-added-to-group",
        OptionScope::SESSION,
        c"Run when a session is added to a session group.",
    ),
    OptionDef::hook(
        c"session-renamed",
        OptionScope::SESSION,
        c"Run when a session is renamed.",
    ),
    OptionDef::hook(
        c"session-removed-from-group",
        OptionScope::SESSION,
        c"Run when a session is removed from a session group.",
    ),
    OptionDef::hook(
        c"session-window-changed",
        OptionScope::SESSION,
        c"Run when a session changes its active window.",
    ),
    OptionDef::hook(
        c"window-created",
        OptionScope::WINDOW,
        c"Run when a window is created.",
    ),
    OptionDef::hook(
        c"window-closed",
        OptionScope::WINDOW,
        c"Run when a window is closed.",
    ),
    OptionDef::hook(
        c"window-layout-changed",
        OptionScope::WINDOW,
        c"Run when a window layout is changed.",
    ),
    OptionDef::hook(
        c"window-linked",
        OptionScope::SESSION,
        c"Run when a window is linked into a session.",
    ),
    OptionDef::hook(
        c"window-pane-changed",
        OptionScope::WINDOW,
        c"Run when a window changes its active pane.",
    ),
    OptionDef::hook(
        c"window-renamed",
        OptionScope::WINDOW,
        c"Run when a window is renamed.",
    ),
    OptionDef::hook(
        c"window-resized",
        OptionScope::WINDOW,
        c"Run when a window is resized. This may be after the client-resized hook is run.",
    ),
    OptionDef::hook(
        c"window-unzoomed",
        OptionScope::WINDOW,
        c"Run when a window is unzoomed.",
    ),
    OptionDef::hook(
        c"window-zoomed",
        OptionScope::WINDOW,
        c"Run when a window is zoomed.",
    ),
    OptionDef::hook(
        c"window-unlinked",
        OptionScope::SESSION,
        c"Run when a window is unlinked from a session.",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn is_array(option: &OptionDef) -> bool {
        option
            .flags
            .contains(OptionFlags::ARRAY)
    }

    #[test]
    fn names_and_aliases_are_unique_and_resolve() {
        let mut names = HashSet::new();
        for option in OPTIONS_TABLE {
            assert!(
                !option
                    .name
                    .is_empty(),
                "an option has no name"
            );
            assert!(names.insert(option.name), "{:?} is listed twice", option.name);
        }
        for option in OPTIONS_TABLE {
            if let Some(alternative) = option.alternative_name {
                assert!(names.insert(alternative), "{alternative:?} is already a name");
            }
        }
        for &(old_name, name) in OPTION_NAME_ALIASES {
            assert!(!names.contains(old_name), "alias {old_name:?} shadows an option");
            assert!(names.contains(name), "alias {old_name:?} names no option");
        }
    }

    #[test]
    fn defaults_fit_each_kind() {
        for option in OPTIONS_TABLE {
            let name = option.name;
            match option.kind {
                OptionKind::Choice => {
                    let index = usize::try_from(option.default_number).unwrap();
                    assert!(
                        index
                            < option
                                .choices
                                .len(),
                        "{name:?} default is no choice"
                    );
                }
                OptionKind::Number => {
                    let range = i64::from(option.minimum)..=i64::from(option.maximum);
                    assert!(range.contains(&option.default_number), "{name:?} out of range");
                }
                _ => assert!(
                    option
                        .choices
                        .is_empty(),
                    "{name:?} has unused choices"
                ),
            }
            if is_array(option) {
                // `options_default` assigns exactly one of the two.
                assert!(
                    option
                        .default_array
                        .is_empty()
                        == option
                            .default_string
                            .is_some(),
                    "{name:?} needs one array default",
                );
            } else {
                assert!(
                    option
                        .default_array
                        .is_empty(),
                    "{name:?} is not an array"
                );
                if matches!(option.kind, OptionKind::String | OptionKind::Command) {
                    assert!(
                        option
                            .default_string
                            .is_some(),
                        "{name:?} has no default"
                    );
                }
            }
        }
    }

    #[test]
    fn hooks_are_command_arrays() {
        for option in OPTIONS_TABLE
            .iter()
            .filter(|option| {
                option
                    .flags
                    .contains(OptionFlags::HOOK)
            })
        {
            assert!(is_array(option), "{:?}", option.name);
            assert_eq!(option.kind, OptionKind::Command, "{:?}", option.name);
        }
    }

    #[test]
    fn every_option_has_a_scope_and_help_text() {
        for option in OPTIONS_TABLE {
            assert!(
                !option
                    .scope
                    .is_empty(),
                "{:?} has no scope",
                option.name
            );
            assert!(
                !option
                    .text
                    .is_empty(),
                "{:?} has no help text",
                option.name
            );
        }
    }

    #[test]
    fn shell_and_editor_defaults_are_the_platform_paths() {
        use crate::platform::libc_bindings::{_PATH_BSHELL, _PATH_VI};
        let platform = |path: &[::core::ffi::c_char]| {
            path.iter()
                .map(|&byte| byte as u8)
                .collect::<Vec<u8>>()
        };
        assert_eq!(PATH_BSHELL.to_bytes_with_nul(), platform(&_PATH_BSHELL));
        assert_eq!(PATH_VI.to_bytes_with_nul(), platform(&_PATH_VI));
    }
}
