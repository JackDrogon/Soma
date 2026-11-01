//! Static option definitions in their user-visible order.
//!
//! Entry order is part of the user-visible contract: `show-options`, option prefix matching and
//! customize mode walk the table in this order, as they walked the C table.

use soma_kernel::border::{BoxLines, PaneBorderLines};
use soma_kernel::input_limit::INPUT_BUF_DEFAULT_SIZE;
use soma_kernel::key::key::{Key, KeyModifiers};
use soma_kernel::option_choices::{
    AlertAction, BORDER_COLOUR_INDICATOR, ModeKeys, VisualAlert, WindowSizePolicy,
};
use soma_platform::defaults::PATH_BSHELL;

use super::option_def::OptionDef;
use super::option_effects::OptionEffects;
use super::schema::{OptionFlags, OptionKind, OptionScope};

// Stored choice and number defaults, spelled as tmux names them.
const TMUX_MOUSE: i64 = 1;
const TMUX_LOCK_CMD: &str = "lock -np";
const TMUX_TERM: &str = "tmux-256color";
const PATH_VI: &str = "/usr/bin/vi";

/// The hook run after a command completes (upstream `OPTIONS_TABLE_AFTER_HOOK`).
macro_rules! after_hook {
    ($command:literal) => {
        OptionDef::hook(
            concat!("after-", $command),
            OptionScope::SESSION,
            concat!("Run after the ", $command, " command completes."),
        )
    };
}

const MODE_KEYS_CHOICES: &[&str] = &["emacs", "vi"];
const CLOCK_MODE_STYLE_CHOICES: &[&str] = &["12", "24", "12-with-seconds", "24-with-seconds"];
const STATUS_CHOICES: &[&str] = &["off", "on", "2", "3", "4", "5"];
const MESSAGE_LINE_CHOICES: &[&str] = &["0", "1", "2", "3", "4"];
const STATUS_KEYS_CHOICES: &[&str] = &["emacs", "vi"];
const STATUS_JUSTIFY_CHOICES: &[&str] = &["left", "centre", "right", "absolute-centre"];
const STATUS_POSITION_CHOICES: &[&str] = &["top", "bottom"];
const BELL_ACTION_CHOICES: &[&str] = &["none", "any", "current", "other"];
const VISUAL_BELL_CHOICES: &[&str] = &["off", "on", "both"];
const CURSOR_STYLE_CHOICES: &[&str] =
    &["default", "blinking-block", "block", "blinking-underline", "underline", "blinking-bar", "bar"];
const PANE_SCROLLBARS_CHOICES: &[&str] = &["off", "modal", "on", "auto-hide"];
const PANE_SCROLLBARS_POSITION_CHOICES: &[&str] = &["right", "left"];
const PANE_STATUS_CHOICES: &[&str] = &["off", "top", "bottom", "top-floating", "bottom-floating"];
const PANE_BORDER_INDICATORS_CHOICES: &[&str] = &["off", "colour", "arrows", "both"];
const PANE_BORDER_LINES_CHOICES: &[&str] =
    &["single", "double", "heavy", "simple", "number", "spaces", "none", "rounded"];
const MENU_BORDER_LINES_CHOICES: &[&str] = &["single", "double", "heavy", "simple", "rounded", "padded", "none"];
const SET_CLIPBOARD_CHOICES: &[&str] = &["off", "external", "on"];
const GET_CLIPBOARD_CHOICES: &[&str] = &["off", "buffer", "request", "both"];
const WINDOW_SIZE_CHOICES: &[&str] = &["largest", "smallest", "manual", "latest"];
const REMAIN_ON_EXIT_CHOICES: &[&str] = &["off", "on", "failed", "key", "failed-key"];
const DESTROY_UNATTACHED_CHOICES: &[&str] = &["off", "on", "keep-last", "keep-group"];
const DETACH_ON_DESTROY_CHOICES: &[&str] = &["off", "on", "no-detached", "previous", "next"];
const EXTENDED_KEYS_CHOICES: &[&str] = &["off", "on", "always"];
const EXTENDED_KEYS_FORMAT_CHOICES: &[&str] = &["csi-u", "xterm"];
const ALLOW_PASSTHROUGH_CHOICES: &[&str] = &["off", "on", "all"];
const THEME_CHOICES: &[&str] = &["detect", "terminal", "light", "dark"];
const COPY_MODE_LINE_NUMBERS_CHOICES: &[&str] = &["off", "default", "absolute", "relative", "hybrid"];

/// Default `status-format` lines: the window list, the pane list and the session list.
const STATUS_FORMAT_DEFAULT: &[&str] = &[
    "#[align=left range=left #{E:status-left-style}]#[push-default]#{T;=/#{status-left-length}:status-left}#[pop-default]#[norange default]#[list=on align=#{status-justify}]#[list=left-marker]<#[list=right-marker]>#[list=on]#{W:#[range=window|#{window_index} #{E:window-status-style}#{?#{&&:#{window_last_flag},#{!=:#{E:window-status-last-style},default}}, #{E:window-status-last-style},}#{?#{&&:#{window_bell_flag},#{!=:#{E:window-status-bell-style},default}}, #{E:window-status-bell-style},#{?#{&&:#{||:#{window_activity_flag},#{window_silence_flag}},#{!=:#{E:window-status-activity-style},default}}, #{E:window-status-activity-style},}}]#[push-default]#{T:window-status-format}#[pop-default]#[norange default]#{?loop_last_flag,,#{E:window-status-separator}},#[range=window|#{window_index} list=focus #{?#{!=:#{E:window-status-current-style},default},#{E:window-status-current-style},#{E:window-status-style}}#{?#{&&:#{window_last_flag},#{!=:#{E:window-status-last-style},default}}, #{E:window-status-last-style},}#{?#{&&:#{window_bell_flag},#{!=:#{E:window-status-bell-style},default}}, #{E:window-status-bell-style},#{?#{&&:#{||:#{window_activity_flag},#{window_silence_flag}},#{!=:#{E:window-status-activity-style},default}}, #{E:window-status-activity-style},}}]#[push-default]#{T:window-status-current-format}#[pop-default]#[norange list=on default]#{?loop_last_flag,,#{E:window-status-separator}}}#[nolist align=right range=right #{E:status-right-style}]#[push-default]#{T;=/#{status-right-length}:status-right}#[pop-default]#[norange default]",
    "#[align=left]#{R: ,#{e|-:#{w;T;=/#{status-left-length}:status-left},3}}P: #[norange default]#[list=on align=#{status-justify}]#[list=left-marker]<#[list=right-marker]>#[list=on]#{P:#[range=pane|#{pane_id} #{E:pane-status-style}]#[push-default]#{T:window-pane-status-format}#[pop-default]#[norange list=on default]#{?loop_last_flag,,#{E:window-status-separator}},#[range=pane|#{pane_id} list=focus #{?#{!=:#{E:pane-status-current-style},default},#{E:pane-status-current-style},#{E:pane-status-style}}]#[push-default]#{T:window-pane-current-status-format}#[pop-default]#[norange list=on default]#{?loop_last_flag,,#{E:window-status-separator}}}",
    "#[align=left]#{R: ,#{e|-:#{w;T;=/#{status-left-length}:status-left},3}}S: #[norange default]#[list=on align=#{status-justify}]#[list=left-marker]<#[list=right-marker]>#[list=on]#{S:#[range=session|#{session_id} #{E:session-status-style}]#[push-default]#S#{q/h:session_alert}#[pop-default]#[norange list=on default]  ,#[range=session|#{session_id} list=focus #{?#{!=:#{E:session-status-current-style},default},#{E:session-status-current-style},#{E:session-status-style}}]#[push-default]#S*#{q/h:session_alert}#[pop-default]#[norange list=on default] }",
];

/// Old option names, the American spellings, accepted in place of the current name.
pub(super) static OPTION_NAME_ALIASES: &[(&str, &str)] = &[
    ("display-panes-color", "display-panes-colour"),
    ("display-panes-active-color", "display-panes-active-colour"),
    ("clock-mode-color", "clock-mode-colour"),
    ("cursor-color", "cursor-colour"),
    ("prompt-cursor-color", "prompt-cursor-colour"),
    ("prompt-command-cursor-color", "prompt-command-cursor-colour"),
    ("pane-colors", "pane-colours"),
];

/// Every option, in the C table's order.
pub static OPTIONS_TABLE: &[OptionDef] = &[
    OptionDef {
        name: "backspace",
        effects: OptionEffects::EMULATOR_SETTINGS,
        kind: OptionKind::Key,
        scope: OptionScope::SERVER,
        default_number: 0x7f,
        text: "The key to send for backspace.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "buffer-limit",
        effects: OptionEffects::EMULATOR_SETTINGS,
        kind: OptionKind::Number,
        scope: OptionScope::SERVER,
        minimum: 1,
        maximum: i32::MAX as u32,
        default_number: 50,
        text: "The maximum number of automatic buffers. When this is reached, the oldest buffer is deleted.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "clear-on-attach",
        kind: OptionKind::Flag,
        scope: OptionScope::SERVER,
        default_number: 1,
        text: "Whether to use the alternate screen and clear it when a client is attached. When disabled, tmux does not enter the alternate screen on attach so terminal content before tmux remains in scrollback.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "command-alias",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::ARRAY,
        default_string: Some(
            "split-pane=split-window,splitp=split-window,server-info=show-messages -JT,info=show-messages -JT,choose-window=choose-tree -w,choose-session=choose-tree -s,help=list-commands -h",
        ),
        separator: Some(","),
        text: "Array of command aliases. Each entry is an alias and a command separated by '='.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "codepoint-widths",
        effects: OptionEffects::CODEPOINT_WIDTHS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::ARRAY,
        default_string: Some(""),
        separator: Some(","),
        text: "Array of override widths for Unicode codepoints.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "copy-command",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        default_string: Some(""),
        text: "Shell command run when text is copied. If empty, no command is run.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "cursor-colour",
        effects: OptionEffects::CURSOR_DEFAULTS,
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        flags: OptionFlags::COLOUR,
        default_string: Some(""),
        text: "Colour of the cursor.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "cursor-style",
        effects: OptionEffects::CURSOR_DEFAULTS.union(OptionEffects::EMULATOR_SETTINGS),
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        choices: CURSOR_STYLE_CHOICES,
        default_number: 0,
        text: "Style of the cursor.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "default-client-command",
        kind: OptionKind::Command,
        scope: OptionScope::SERVER,
        default_string: Some("new-session"),
        text: "Default command to run when tmux is run without a command.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "default-terminal",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        default_string: Some(TMUX_TERM),
        text: "Default for the 'TERM' environment variable.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "editor",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        default_string: Some(PATH_VI),
        text: "Editor run to edit files.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "escape-time",
        kind: OptionKind::Number,
        scope: OptionScope::SERVER,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 10,
        text: "Time to wait before assuming a key is Escape.",
        unit: Some("milliseconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "exit-empty",
        kind: OptionKind::Flag,
        scope: OptionScope::SERVER,
        default_number: 1,
        text: "Whether the server should exit if there are no sessions.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "exit-unattached",
        kind: OptionKind::Flag,
        scope: OptionScope::SERVER,
        default_number: 0,
        text: "Whether the server should exit if there are no attached clients.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "extended-keys",
        effects: OptionEffects::EMULATOR_SETTINGS,
        kind: OptionKind::Choice,
        scope: OptionScope::SERVER,
        choices: EXTENDED_KEYS_CHOICES,
        default_number: 0,
        text: "Whether to request extended key sequences from terminals that support it.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "extended-keys-format",
        effects: OptionEffects::EMULATOR_SETTINGS,
        kind: OptionKind::Choice,
        scope: OptionScope::SERVER,
        choices: EXTENDED_KEYS_FORMAT_CHOICES,
        default_number: 1,
        text: "The format of emitted extended key sequences.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "focus-events",
        kind: OptionKind::Flag,
        scope: OptionScope::SERVER,
        default_number: 0,
        text: "Whether to send focus events to applications.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "get-clipboard",
        effects: OptionEffects::EMULATOR_SETTINGS,
        kind: OptionKind::Choice,
        scope: OptionScope::SERVER,
        choices: GET_CLIPBOARD_CHOICES,
        default_number: 1,
        text: "When an application requests the clipboard, whether to ignore the request ('off'); respond with the newest buffer ('buffer'); request the clipboard from the most recently used terminal ('request'); or to request the clipboard, create a buffer, and send it to the application ('both').",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "history-file",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        default_string: Some(""),
        text: "Location of the command prompt history file. Empty does not write a history file.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "input-buffer-size",
        effects: OptionEffects::INPUT_BUFFER_SIZE,
        kind: OptionKind::Number,
        scope: OptionScope::SERVER,
        minimum: INPUT_BUF_DEFAULT_SIZE as u32,
        maximum: u32::MAX,
        default_number: INPUT_BUF_DEFAULT_SIZE as i64,
        text: "Number of bytes accepted in a single input before dropping.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "menu-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("bg=themedarkgrey,fg=themewhite"),
        separator: Some(","),
        text: "Default style of menu.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "menu-selected-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("bg=themeyellow,fg=themeblack"),
        separator: Some(","),
        text: "Default style of selected menu item.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "menu-border-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("bg=themedarkgrey,fg=themelightgrey"),
        separator: Some(","),
        text: "Default style of menu borders.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "menu-border-lines",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: MENU_BORDER_LINES_CHOICES,
        default_number: BoxLines::BOX_LINES_SINGLE.choice(),
        text: "Type of characters used to draw menu border lines. Some of these are only supported on terminals with UTF-8 support.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "message-limit",
        kind: OptionKind::Number,
        scope: OptionScope::SERVER,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 1000,
        text: "Maximum number of server messages to keep.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "prefix-timeout",
        kind: OptionKind::Number,
        scope: OptionScope::SERVER,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 0,
        text: "The timeout for the prefix key if no subsequent key is pressed. Zero means disabled.",
        unit: Some("milliseconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "prompt-history-limit",
        kind: OptionKind::Number,
        scope: OptionScope::SERVER,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 100,
        text: "Maximum number of commands to keep in history.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "set-clipboard",
        effects: OptionEffects::EMULATOR_SETTINGS,
        kind: OptionKind::Choice,
        scope: OptionScope::SERVER,
        choices: SET_CLIPBOARD_CHOICES,
        default_number: 1,
        text: "Whether to attempt to set the system clipboard ('on' or 'external') and whether to allow applications to create paste buffers with an escape sequence ('on' only).",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "terminal-overrides",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::ARRAY,
        default_string: Some("linux*:AX@"),
        separator: Some(","),
        text: "List of terminal capabilities overrides.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "terminal-features",
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::ARRAY,
        default_string: Some("xterm*:clipboard:ccolour:cstyle:focus:title,screen*:title,rxvt*:ignorefkeys"),
        separator: Some(","),
        text: "List of terminal features, used if they cannot be automatically detected.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "theme",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::Choice,
        scope: OptionScope::SERVER,
        choices: THEME_CHOICES,
        default_number: 0,
        text: "Whether tmux should detect the terminal theme, use terminal ANSI colours, or force the light or dark theme.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "dark-theme-black",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},gray5,black}"),
        text: "Dark theme colour for black.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "dark-theme-white",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},gray90,white}"),
        text: "Dark theme colour for white.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "dark-theme-light-grey",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},gray70,white}"),
        text: "Dark theme colour for light grey.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "dark-theme-dark-grey",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},gray15,black}"),
        text: "Dark theme colour for dark grey.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "dark-theme-green",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},yellowgreen,green}"),
        text: "Dark theme colour for green.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "dark-theme-yellow",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},darkgoldenrod,yellow}"),
        text: "Dark theme colour for yellow.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "dark-theme-red",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},indianred,red}"),
        text: "Dark theme colour for red.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "dark-theme-blue",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},skyblue3,blue}"),
        text: "Dark theme colour for blue.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "dark-theme-cyan",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},cadetblue,cyan}"),
        text: "Dark theme colour for cyan.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "dark-theme-magenta",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},mediumpurple,magenta}"),
        text: "Dark theme colour for magenta.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "light-theme-black",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},gray10,black}"),
        text: "Light theme colour for black.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "light-theme-white",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},gray95,white}"),
        text: "Light theme colour for white.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "light-theme-light-grey",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},gray80,white}"),
        text: "Light theme colour for light grey.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "light-theme-dark-grey",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},gray45,black}"),
        text: "Light theme colour for dark grey.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "light-theme-green",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},seagreen,green}"),
        text: "Light theme colour for green.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "light-theme-yellow",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},darkgoldenrod,yellow}"),
        text: "Light theme colour for yellow.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "light-theme-red",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},indianred4,red}"),
        text: "Light theme colour for red.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "light-theme-blue",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},steelblue,blue}"),
        text: "Light theme colour for blue.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "light-theme-cyan",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},darkcyan,cyan}"),
        text: "Light theme colour for cyan.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "light-theme-magenta",
        effects: OptionEffects::THEME_COLOURS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::COLOUR,
        default_string: Some("#{?#{e|>=:#{client_colours},256},purple4,magenta}"),
        text: "Light theme colour for magenta.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "user-keys",
        effects: OptionEffects::USER_KEYS,
        kind: OptionKind::String,
        scope: OptionScope::SERVER,
        flags: OptionFlags::ARRAY,
        default_string: Some(""),
        separator: Some(","),
        text: "User key assignments. Each sequence in the list is translated into a key: 'User0', 'User1' and so on.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "variation-selector-always-wide",
        effects: OptionEffects::EMULATOR_SETTINGS,
        kind: OptionKind::Flag,
        scope: OptionScope::SERVER,
        default_number: 1,
        text: "If the Unicode VS16 codepoint should always be treated as a wide character.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "activity-action",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: BELL_ACTION_CHOICES,
        default_number: AlertAction::Other as i64,
        text: "Action to take on an activity alert.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "assume-paste-time",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 1,
        text: "Maximum time between input to assume it is pasting rather than typing.",
        unit: Some("milliseconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "base-index",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 0,
        text: "Default index of the first window in each session.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "bell-action",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: BELL_ACTION_CHOICES,
        default_number: AlertAction::Any as i64,
        text: "Action to take on a bell alert.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "default-command",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some(""),
        text: "Default command to run in new panes. If empty, a shell is started.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "default-shell",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some(PATH_BSHELL),
        text: "Location of default shell.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "default-size",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some("80x24"),
        pattern: Some("[0-9]*x[0-9]*"),
        text: "Initial size of new sessions.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "destroy-unattached",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: DESTROY_UNATTACHED_CHOICES,
        default_number: 0,
        text: "Whether to destroy sessions when they have no attached clients, or keep the last session whether in the group.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "detach-on-destroy",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: DETACH_ON_DESTROY_CHOICES,
        default_number: 1,
        text: "Whether to detach when a session is destroyed, or switch the client to another session if any exist.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "display-time",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 750,
        text: "Time for which status line messages should appear.",
        unit: Some("milliseconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "focus-follows-mouse",
        kind: OptionKind::Flag,
        scope: OptionScope::SESSION,
        default_number: 0,
        text: "Whether moving the mouse into a pane selects it.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "history-limit",
        effects: OptionEffects::HISTORY_LIMIT,
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 2000,
        text: "Maximum number of lines to keep in the history for each pane. If changed, the new value applies only to new panes.",
        unit: Some("lines"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "initial-repeat-time",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: 2_000_000,
        default_number: 0,
        text: "Time to wait for a key binding to repeat the first time the key is pressed, if it is bound with the '-r' flag. Subsequent presses use the 'repeat-time' option.",
        unit: Some("milliseconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "key-table",
        effects: OptionEffects::KEY_TABLE,
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some("root"),
        text: "Default key table. Key presses are first looked up in this table.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "lock-after-time",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 0,
        text: "Time after which a client is locked if not used.",
        unit: Some("seconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "lock-command",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some(TMUX_LOCK_CMD),
        text: "Shell command to run to lock a client.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "message-command-style",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::STYLE,
        default_string: Some(
            "bg=themeblack,fg=themeyellow,#{?#{m/r:(^|#,)IS(PANE|MODE)($|#,),#{prompt_flags}},,fill=themeblack}",
        ),
        separator: Some(","),
        text: "Style of the command prompt when in command mode, if 'status-keys' is set to 'vi'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "message-format",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some("#[#{?#{command_prompt},#{E:message-command-style},#{E:message-style}}]#{message}"),
        text: "Format string for the prompt and message area. The '#{message}' placeholder is replaced with the content.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "message-line",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: MESSAGE_LINE_CHOICES,
        default_number: 0,
        text: "Position (line) of messages and the command prompt.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "message-style",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::STYLE,
        default_string: Some(
            "bg=themeyellow,fg=themeblack,#{?#{m/r:(^|#,)IS(PANE|MODE)($|#,),#{prompt_flags}},,fill=themeyellow}",
        ),
        separator: Some(","),
        text: "Style of messages and the command prompt. A 'fill' attribute controls background clearing and a 'width' attribute (fixed or percentage) constrains the prompt area width.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "mouse",
        kind: OptionKind::Flag,
        scope: OptionScope::SESSION,
        default_number: TMUX_MOUSE,
        text: "Whether the mouse is recognised and mouse key bindings are executed. Applications inside panes can use the mouse even when 'off'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "prefix",
        kind: OptionKind::Key,
        scope: OptionScope::SESSION,
        default_number: Key::from_char('b')
            .with_modifiers(KeyModifiers::CTRL)
            .bits() as i64,
        text: "The prefix key.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "prefix2",
        kind: OptionKind::Key,
        scope: OptionScope::SESSION,
        default_number: Key::NONE.bits() as i64,
        text: "A second prefix key.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "renumber-windows",
        kind: OptionKind::Flag,
        scope: OptionScope::SESSION,
        default_number: 0,
        text: "Whether windows are automatically renumbered rather than leaving gaps.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "repeat-time",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: 2_000_000,
        default_number: 500,
        text: "Time to wait for a key binding to repeat, if it is bound with the '-r' flag.",
        unit: Some("milliseconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "set-titles",
        kind: OptionKind::Flag,
        scope: OptionScope::SESSION,
        default_number: 0,
        text: "Whether to set the terminal title, if supported.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "set-titles-string",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some("#S:#I:#W - \"#T\" #{session_alerts}"),
        text: "Format of the terminal title to set.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "silence-action",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: BELL_ACTION_CHOICES,
        default_number: AlertAction::Other as i64,
        text: "Action to take on a silence alert.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "status",
        effects: OptionEffects::STATUS_TIMERS.union(OptionEffects::REDRAW_SCENES),
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: STATUS_CHOICES,
        default_number: 1,
        text: "Number of lines in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "status-bg",
        kind: OptionKind::Colour,
        scope: OptionScope::SESSION,
        default_number: 8,
        text: "Background colour of the status line. This option is deprecated, use 'status-style' instead.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "status-fg",
        kind: OptionKind::Colour,
        scope: OptionScope::SESSION,
        default_number: 8,
        text: "Foreground colour of the status line. This option is deprecated, use 'status-style' instead.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "status-format",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::ARRAY,
        default_array: STATUS_FORMAT_DEFAULT,
        text: "Formats for the status lines. Each array member is the format for one status line. The default status line is made up of several components which may be configured individually with other options such as 'status-left'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "status-interval",
        effects: OptionEffects::STATUS_TIMERS,
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 15,
        text: "Number of seconds between status line updates.",
        unit: Some("seconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "status-justify",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: STATUS_JUSTIFY_CHOICES,
        default_number: 0,
        text: "Position of the window list in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "status-keys",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: STATUS_KEYS_CHOICES,
        default_number: ModeKeys::Emacs as i64,
        text: "Key set to use at the command prompt.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "status-left",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some("[#{session_name}] "),
        text: "Contents of the left side of the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "status-left-length",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: i16::MAX as u32,
        default_number: 10,
        text: "Maximum width of the left side of the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "status-left-style",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::STYLE,
        default_string: Some("default"),
        separator: Some(","),
        text: "Style of the left side of the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "status-position",
        effects: OptionEffects::REDRAW_SCENES,
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: STATUS_POSITION_CHOICES,
        default_number: 1,
        text: "Position of the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "status-right",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some(
            "#{?window_bigger,[#{window_offset_x}#,#{window_offset_y}] ,}\"#{=21:pane_title}\" %H:%M %d-%b-%y",
        ),
        text: "Contents of the right side of the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "status-right-length",
        kind: OptionKind::Number,
        scope: OptionScope::SESSION,
        minimum: 0,
        maximum: i16::MAX as u32,
        default_number: 40,
        text: "Maximum width of the right side of the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "status-right-style",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::STYLE,
        default_string: Some("default"),
        separator: Some(","),
        text: "Style of the right side of the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "status-style",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::STYLE,
        default_string: Some("bg=themegreen,fg=themeblack"),
        separator: Some(","),
        text: "Style of the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "pane-status-current-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("underscore"),
        separator: Some(","),
        text: "Style of the current pane in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "pane-status-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("default"),
        separator: Some(","),
        text: "Style of panes in the status line, except the current pane.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "prompt-cursor-colour",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::COLOUR,
        default_string: Some(""),
        text: "Colour of the cursor when in the command prompt.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "prompt-command-cursor-colour",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::COLOUR,
        default_string: Some(""),
        text: "Colour of the cursor in the command prompt when in command mode, if 'status-keys' is set to 'vi'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "prompt-cursor-style",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: CURSOR_STYLE_CHOICES,
        default_number: 0,
        text: "Style of the cursor when in the command prompt.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "prompt-command-cursor-style",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: CURSOR_STYLE_CHOICES,
        default_number: 0,
        text: "Style of the cursor in the command prompt when in command mode, if 'status-keys' is set to 'vi'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "session-status-current-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("underscore"),
        separator: Some(","),
        text: "Style of the current session in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "session-status-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("default"),
        separator: Some(","),
        text: "Style of sessions in the status line, except the current session.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "update-environment",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        flags: OptionFlags::ARRAY,
        default_string: Some(
            "DISPLAY KRB5CCNAME MSYSTEM SSH_ASKPASS SSH_AUTH_SOCK SSH_AGENT_PID SSH_CONNECTION WAYLAND_DISPLAY WINDOWID XAUTHORITY XDG_CURRENT_DESKTOP XDG_SESSION_DESKTOP XDG_SESSION_TYPE",
        ),
        text: "List of environment variables to update in the session environment when a client is attached.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "visual-activity",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: VISUAL_BELL_CHOICES,
        default_number: VisualAlert::Off as i64,
        text: "How activity alerts should be shown: a message ('on'), a message and a bell ('both') or nothing ('off').",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "visual-bell",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: VISUAL_BELL_CHOICES,
        default_number: VisualAlert::Off as i64,
        text: "How bell alerts should be shown: a message ('on'), a message and a bell ('both') or nothing ('off').",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "visual-silence",
        kind: OptionKind::Choice,
        scope: OptionScope::SESSION,
        choices: VISUAL_BELL_CHOICES,
        default_number: VisualAlert::Off as i64,
        text: "How silence alerts should be shown: a message ('on'), a message and a bell ('both') or nothing ('off').",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "word-separators",
        kind: OptionKind::String,
        scope: OptionScope::SESSION,
        default_string: Some("!\"#$%&'()*+,-./:;<=>?@[\\]^`{|}~"),
        text: "Characters considered to separate words; a space matches any character with the Unicode White_Space property.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "aggressive-resize",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW,
        default_number: 0,
        text: "When 'window-size' is 'smallest', whether the maximum size of a window is the smallest attached session where it is the current window ('on') or the smallest session it is linked to ('off').",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "allow-passthrough",
        effects: OptionEffects::EMULATOR_SETTINGS,
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        choices: ALLOW_PASSTHROUGH_CHOICES,
        default_number: 0,
        text: "Whether applications are allowed to use the escape sequence to bypass tmux. Can be 'off' (disallowed), 'on' (allowed if the pane is visible), or 'all' (allowed even if the pane is invisible).",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "allow-rename",
        effects: OptionEffects::EMULATOR_SETTINGS,
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_number: 0,
        text: "Whether applications are allowed to use the escape sequence to rename windows.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "allow-set-title",
        effects: OptionEffects::EMULATOR_SETTINGS,
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_number: 1,
        text: "Whether applications are allowed to use the escape sequence to set the pane title.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "alternate-screen",
        effects: OptionEffects::EMULATOR_SETTINGS,
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_number: 1,
        text: "Whether applications are allowed to use the alternate screen.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "automatic-rename",
        effects: OptionEffects::AUTOMATIC_RENAME,
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW,
        default_number: 1,
        text: "Whether windows are automatically renamed.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "automatic-rename-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some("#{?pane_in_mode,[tmux],#{pane_current_command}}#{?pane_dead,[dead],}"),
        text: "Format used to automatically rename windows.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "clock-mode-colour",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::COLOUR,
        default_string: Some("themeblue"),
        text: "Colour of the clock in clock mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "clock-mode-style",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: CLOCK_MODE_STYLE_CHOICES,
        default_number: 1,
        text: "Time format of the clock in clock mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "display-panes-active-colour",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::COLOUR,
        default_string: Some("themered"),
        text: "Colour of the active pane for 'display-panes'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "display-panes-border-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("bg=themedarkgrey,fg=themelightgrey"),
        separator: Some(","),
        text: "Style of the pane borders in 'display-panes'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "display-panes-colour",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::COLOUR,
        default_string: Some("themeblue"),
        text: "Colour of not active panes for 'display-panes'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "display-panes-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some("#[align=right]#{pane_unzoomed_width}x#{pane_unzoomed_height}"),
        text: "Format of text shown by 'display-panes', expanded for each pane.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "display-panes-time",
        kind: OptionKind::Number,
        scope: OptionScope::WINDOW,
        minimum: 1,
        maximum: i32::MAX as u32,
        default_number: 1000,
        text: "Time for which 'display-panes' should show pane numbers.",
        unit: Some("milliseconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "copy-mode-match-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("bg=themecyan,fg=themeblack"),
        separator: Some(","),
        text: "Style of search matches in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "copy-mode-current-match-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("bg=thememagenta,fg=themeblack"),
        separator: Some(","),
        text: "Style of the current search match in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "copy-mode-mark-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("bg=themeyellow,fg=themeblack"),
        separator: Some(","),
        text: "Style of the marked line in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "copy-mode-position-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_string: Some(
            "#[align=right]#{t/p:top_line_time}#{?#{e|>:#{top_line_time},0}, ,}[#{copy_position}/#{copy_position_limit}]#{?search_timed_out, (timed out),#{?search_count_present, (#{?#{==:#{search_count},0},0 matches,#{?search_count_partial,#{search_count}+ matches,#{?#{==:#{search_count},1},1 of 1 match,#{?search_count_current,#{search_count_current} of #{search_count} matches,#{search_count} matches}}}}),}}",
        ),
        text: "Format of the position indicator in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "copy-mode-position-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("#{E:mode-style}"),
        separator: Some(","),
        text: "Style of position indicator in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "copy-mode-selection-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("#{E:mode-style}"),
        separator: Some(","),
        text: "Style of selection in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "copy-mode-current-line-number-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("fg=themeyellow"),
        separator: Some(","),
        text: "Style of current line number in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "copy-mode-current-line-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("default"),
        separator: Some(","),
        text: "Style of the line containing the cursor in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "copy-mode-line-number-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("fg=themelightgrey,dim"),
        separator: Some(","),
        text: "Style of line numbers in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "copy-mode-line-numbers",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: COPY_MODE_LINE_NUMBERS_CHOICES,
        default_number: 0,
        text: "Line number mode in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "fill-character",
        effects: OptionEffects::FILL_CELLS,
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some("#{?is_inside,#[bg=themedarkgrey] ,#[fg=themelightgrey]#[acs]~}"),
        text: "Format used to fill unused parts of window.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "main-pane-height",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some("24"),
        text: "Height of the main pane in the 'main-horizontal' layout. This may be a percentage, for example '10%'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "main-pane-width",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some("80"),
        text: "Width of the main pane in the 'main-vertical' layout. This may be a percentage, for example '10%'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "mode-keys",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: MODE_KEYS_CHOICES,
        default_number: ModeKeys::Emacs as i64,
        text: "Key set used in copy mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "mode-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("noattr,bg=themeyellow,fg=themeblack"),
        separator: Some(","),
        text: "Style of indicators and highlighting in modes.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "monitor-activity",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW,
        default_number: 0,
        text: "Whether an alert is triggered by activity.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "monitor-bell",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW,
        default_number: 1,
        text: "Whether an alert is triggered by a bell.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "monitor-silence",
        effects: OptionEffects::SILENCE_ALERTS,
        kind: OptionKind::Number,
        scope: OptionScope::WINDOW,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 0,
        text: "Time after which an alert is triggered by silence. Zero means no alert.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "other-pane-height",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some("0"),
        text: "Height of the other panes in the 'main-horizontal' layout. This may be a percentage, for example '10%'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "other-pane-width",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some("0"),
        text: "Height of the other panes in the 'main-vertical' layout. This may be a percentage, for example '10%'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "pane-active-border-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        flags: OptionFlags::STYLE,
        default_string: Some(
            "fg=#{?pane_modal_flag,themeblue,#{?pane_marked,thememagenta,#{?synchronize-panes,themered,#{?pane_in_mode,themeyellow,themegreen}}}}",
        ),
        separator: Some(","),
        text: "Style of the active pane border.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "pane-base-index",
        kind: OptionKind::Number,
        scope: OptionScope::WINDOW,
        minimum: 0,
        maximum: u16::MAX as u32,
        default_number: 0,
        text: "Index of the first pane in each window.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "pane-border-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_string: Some(
            "#{?pane_active,#[reverse],}#{pane_index}#[default] \"#{pane_title}\"#{?#{mouse},#[align=right]#[range=control|7][#{?#{pane_floating_flag},t,f}]#[norange]#[range=control|8][#{?#{window_zoomed_flag},u,z}]#[norange]#[range=control|9][x]#[norange],}",
        ),
        text: "Format of text in the pane status lines.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "pane-border-indicators",
        effects: OptionEffects::REDRAW_SCENES,
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: PANE_BORDER_INDICATORS_CHOICES,
        default_number: BORDER_COLOUR_INDICATOR as i64,
        text: "Whether to indicate the active pane by colouring border or displaying arrow markers.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "pane-border-lines",
        effects: OptionEffects::REDRAW_SCENES,
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        choices: PANE_BORDER_LINES_CHOICES,
        default_number: PaneBorderLines::PANE_LINES_SINGLE.choice(),
        text: "Type of characters used to draw pane border lines. Some of these are only supported on terminals with UTF-8 support.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "pane-border-status",
        effects: OptionEffects::REDRAW_SCENES.union(OptionEffects::SCROLLBAR_LAYOUT),
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        choices: PANE_STATUS_CHOICES,
        default_number: 0,
        text: "Position of the pane status lines.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "pane-border-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        flags: OptionFlags::STYLE,
        default_string: Some("fg=themelightgrey"),
        separator: Some(","),
        text: "Style of the pane status lines.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "pane-colours",
        effects: OptionEffects::PANE_PALETTE,
        kind: OptionKind::Colour,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        flags: OptionFlags::ARRAY,
        default_string: Some(""),
        text: "The default colour palette for colours zero to 255.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "pane-scrollbars",
        effects: OptionEffects::REDRAW_SCENES
            .union(OptionEffects::SCROLLBAR_LAYOUT)
            .union(OptionEffects::SCROLLBAR_VISIBILITY),
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: PANE_SCROLLBARS_CHOICES,
        default_number: 0,
        text: "Pane scrollbar state: off, on, modal, or auto-hide.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "pane-scrollbars-timeout",
        effects: OptionEffects::REDRAW_SCENES,
        kind: OptionKind::Number,
        scope: OptionScope::WINDOW,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_number: 500,
        text: "Time before modal and auto-hide pane scrollbars disappear.",
        unit: Some("milliseconds"),
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "pane-scrollbars-style",
        effects: OptionEffects::REDRAW_SCENES.union(OptionEffects::SCROLLBAR_STYLE),
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        flags: OptionFlags::STYLE,
        default_string: Some("bg=themedarkgrey,fg=themelightgrey,width=1,pad=0"),
        separator: Some(","),
        text: "Style of the pane scrollbar.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "pane-scrollbars-position",
        effects: OptionEffects::REDRAW_SCENES.union(OptionEffects::SCROLLBAR_LAYOUT),
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: PANE_SCROLLBARS_POSITION_CHOICES,
        default_number: 0,
        text: "Pane scrollbar position.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "remain-on-exit",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        choices: REMAIN_ON_EXIT_CHOICES,
        default_number: 0,
        text: "Whether panes should remain ('on'), remain until a key is pressed after any exit ('key') or after a failure ('failed-key'), or be automatically killed ('off' or 'failed') when the program inside exits.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "remain-on-exit-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_string: Some(
            "Pane is dead (#{?#{!=:#{pane_dead_status},},status #{pane_dead_status},}#{?#{!=:#{pane_dead_signal},},signal #{pane_dead_signal},}, #{t:pane_dead_time})",
        ),
        text: "Message shown after the program in a pane has exited, if remain-on-exit is enabled.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "scroll-on-clear",
        effects: OptionEffects::EMULATOR_SETTINGS,
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_number: 1,
        text: "Whether the contents of the screen should be scrolled intohistory when clearing the whole screen.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "switch-mode-match-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        flags: OptionFlags::STYLE,
        default_string: Some("bg=cyan fg=black"),
        separator: Some(","),
        text: "Style of matched characters in switch mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "synchronize-panes",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_number: 0,
        text: "Whether typing should be sent to all panes simultaneously.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "tiled-layout-max-columns",
        kind: OptionKind::Number,
        scope: OptionScope::WINDOW,
        minimum: 0,
        maximum: u16::MAX as u32,
        default_number: 0,
        text: "Maximum number of columns in the 'tiled' layout. A value of 0 means no limit.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "tree-mode-border-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("bg=themedarkgrey,fg=themelightgrey"),
        separator: Some(","),
        text: "Style of borders in tree mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "tree-mode-preview-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        default_string: Some("#{?pane_format,#{pane_index}:#{pane_title},#{window_index}:#{window_name}}"),
        text: "Format of the preview indicator in tree mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "tree-mode-preview-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some(
            "fg=#{?#{||:#{&&:#{pane_format},#{pane_active}},#{&&:#{window_format},#{window_active}}},themered,themeblue}",
        ),
        separator: Some(","),
        text: "Style of preview indicator in tree mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "tree-mode-selection-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("#{E:mode-style}"),
        separator: Some(","),
        text: "Style of the selected line in tree mode.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "window-active-style",
        effects: OptionEffects::PANE_STYLE,
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        flags: OptionFlags::STYLE,
        default_string: Some("default"),
        separator: Some(","),
        text: "Default style of the active pane.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "window-default-command",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some(""),
        text: "Default command to run in new panes. If set, overrides 'default-command'.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "window-pane-current-status-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some("#P:[#T]#{?pane_flags,#{pane_flags}, }"),
        text: "Format of the current window pane in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "window-pane-status-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some("#P:[#T]#{?pane_flags,#{pane_flags}, }"),
        text: "Format of window panes in the status line, except the current pane.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "window-size",
        kind: OptionKind::Choice,
        scope: OptionScope::WINDOW,
        choices: WINDOW_SIZE_CHOICES,
        default_number: WindowSizePolicy::Latest as i64,
        text: "How window size is calculated. 'latest' uses the size of the most recently used client, 'largest' the largest client, 'smallest' the smallest client and 'manual' a size set by the 'resize-window' command.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "window-style",
        effects: OptionEffects::PANE_STYLE,
        kind: OptionKind::String,
        scope: OptionScope::WINDOW.union(OptionScope::PANE),
        flags: OptionFlags::STYLE,
        default_string: Some("default"),
        separator: Some(","),
        text: "Default style of panes that are not the active pane.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "window-status-activity-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("reverse"),
        separator: Some(","),
        text: "Style of windows in the status line with an activity alert.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "window-status-bell-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("reverse"),
        separator: Some(","),
        text: "Style of windows in the status line with a bell alert.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "window-status-current-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some("#I:#W#{?window_flags,#{window_flags}, }"),
        text: "Format of the current window in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "window-status-current-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("underscore"),
        separator: Some(","),
        text: "Style of the current window in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "window-status-format",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some("#I:#W#{?window_flags,#{window_flags}, }"),
        text: "Format of windows in the status line, except the current window.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "window-status-last-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("default"),
        separator: Some(","),
        text: "Style of the last window in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "window-status-separator",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        default_string: Some(" "),
        text: "Separator between windows in the status line.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "window-status-style",
        kind: OptionKind::String,
        scope: OptionScope::WINDOW,
        flags: OptionFlags::STYLE,
        default_string: Some("default"),
        separator: Some(","),
        text: "Style of windows in the status line, except the current and last windows.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "wrap-search",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW,
        default_number: 1,
        text: "Whether searching in copy mode should wrap at the top or bottom.",
        ..OptionDef::UNSPECIFIED
    },
    OptionDef {
        name: "xterm-keys",
        kind: OptionKind::Flag,
        scope: OptionScope::WINDOW,
        default_number: 1,
        text: "Whether xterm-style function key sequences should be sent. This option is no longer used.",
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
    OptionDef::hook("alert-activity", OptionScope::SESSION, "Run when a window has activity."),
    OptionDef::hook("alert-bell", OptionScope::SESSION, "Run when a window has received a bell."),
    OptionDef::hook("alert-silence", OptionScope::SESSION, "Run when a window has been silent."),
    OptionDef::hook(
        "client-active",
        OptionScope::SESSION,
        "Run when a client becomes the latest active client of its session.",
    ),
    OptionDef::hook("client-attached", OptionScope::SESSION, "Run when a client is attached."),
    OptionDef::hook("client-created", OptionScope::SESSION, "Run when a client is created."),
    OptionDef::hook("client-closed", OptionScope::SESSION, "Run when a client is closed."),
    OptionDef::hook("client-detached", OptionScope::SESSION, "Run when a client is detached."),
    OptionDef::hook("client-focus-in", OptionScope::SESSION, "Run when focus enters a client."),
    OptionDef::hook("client-focus-out", OptionScope::SESSION, "Run when focus exits a client."),
    OptionDef::hook("client-resized", OptionScope::SESSION, "Run when a client is resized."),
    OptionDef::hook(
        "client-session-changed",
        OptionScope::SESSION,
        "Run when a client's attached session is changed.",
    ),
    OptionDef::hook("client-light-theme", OptionScope::SESSION, "Run when a client switches to a light theme."),
    OptionDef::hook("client-dark-theme", OptionScope::SESSION, "Run when a client switches to a dark theme."),
    OptionDef::hook("command-error", OptionScope::SESSION, "Run when a command fails."),
    OptionDef::hook("marked-pane-changed", OptionScope::SESSION, "Run when the marked pane is set or cleared."),
    OptionDef::hook(
        "pane-activity",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when there is new output in a pane.",
    ),
    OptionDef::hook(
        "pane-bell",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when a pane receives a bell.",
    ),
    OptionDef::hook(
        "pane-command-finished",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when an OSC 133 command finishes in a pane.",
    ),
    OptionDef::hook(
        "pane-command-started",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when an OSC 133 command starts in a pane.",
    ),
    OptionDef::hook(
        "pane-created",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when a pane is created or respawned.",
    ),
    OptionDef::hook(
        "pane-died",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when the program running in a pane exits, but remain-on-exit is on so the pane has not closed.",
    ),
    OptionDef::hook(
        "pane-exited",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when the program running in a pane exits.",
    ),
    OptionDef::hook(
        "pane-focus-in",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when the focus enters a pane, if the focus-events option is on.",
    ),
    OptionDef::hook(
        "pane-focus-out",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when the focus exits a pane, if the focus-events option is on.",
    ),
    OptionDef::hook(
        "pane-mode-changed",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when a pane changes mode.",
    ),
    OptionDef::hook(
        "pane-mode-entered",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when a pane enters a mode.",
    ),
    OptionDef::hook(
        "pane-mode-exited",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when a pane exits a mode.",
    ),
    OptionDef::hook(
        "pane-moved",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when a pane is moved to another window.",
    ),
    OptionDef::hook(
        "pane-prompt-closed",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when a prompt in a pane is closed.",
    ),
    OptionDef::hook(
        "pane-prompt-opened",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when a prompt is opened in a pane.",
    ),
    OptionDef::hook("pane-resized", OptionScope::WINDOW.union(OptionScope::PANE), "Run when a pane is resized."),
    OptionDef::hook(
        "pane-set-clipboard",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when the terminal clipboard is set using the xterm escape sequence.",
    ),
    OptionDef::hook(
        "pane-shell-prompt",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when an OSC 133 shell prompt starts in a pane.",
    ),
    OptionDef::hook(
        "pane-title-changed",
        OptionScope::WINDOW.union(OptionScope::PANE),
        "Run when a pane title is changed.",
    ),
    OptionDef::hook("session-closed", OptionScope::SESSION, "Run when a session is closed."),
    OptionDef::hook("session-created", OptionScope::SESSION, "Run when a new session is created."),
    OptionDef::hook(
        "session-added-to-group",
        OptionScope::SESSION,
        "Run when a session is added to a session group.",
    ),
    OptionDef::hook("session-renamed", OptionScope::SESSION, "Run when a session is renamed."),
    OptionDef::hook(
        "session-removed-from-group",
        OptionScope::SESSION,
        "Run when a session is removed from a session group.",
    ),
    OptionDef::hook(
        "session-window-changed",
        OptionScope::SESSION,
        "Run when a session changes its active window.",
    ),
    OptionDef::hook("window-created", OptionScope::WINDOW, "Run when a window is created."),
    OptionDef::hook("window-closed", OptionScope::WINDOW, "Run when a window is closed."),
    OptionDef::hook("window-layout-changed", OptionScope::WINDOW, "Run when a window layout is changed."),
    OptionDef::hook("window-linked", OptionScope::SESSION, "Run when a window is linked into a session."),
    OptionDef::hook("window-pane-changed", OptionScope::WINDOW, "Run when a window changes its active pane."),
    OptionDef::hook("window-renamed", OptionScope::WINDOW, "Run when a window is renamed."),
    OptionDef::hook(
        "window-resized",
        OptionScope::WINDOW,
        "Run when a window is resized. This may be after the client-resized hook is run.",
    ),
    OptionDef::hook("window-unzoomed", OptionScope::WINDOW, "Run when a window is unzoomed."),
    OptionDef::hook("window-zoomed", OptionScope::WINDOW, "Run when a window is zoomed."),
    OptionDef::hook("window-unlinked", OptionScope::SESSION, "Run when a window is unlinked from a session."),
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    /// Schema effects match the fixed upstream change rules, with no effects on unrelated entries.
    #[test]
    fn effects_match_upstream_change_rules() {
        let expected = [
            ("theme", OptionEffects::THEME_COLOURS),
            ("automatic-rename", OptionEffects::AUTOMATIC_RENAME),
            ("cursor-colour", OptionEffects::CURSOR_DEFAULTS),
            ("cursor-style", OptionEffects::CURSOR_DEFAULTS | OptionEffects::EMULATOR_SETTINGS),
            ("backspace", OptionEffects::EMULATOR_SETTINGS),
            ("buffer-limit", OptionEffects::EMULATOR_SETTINGS),
            ("extended-keys", OptionEffects::EMULATOR_SETTINGS),
            ("extended-keys-format", OptionEffects::EMULATOR_SETTINGS),
            ("get-clipboard", OptionEffects::EMULATOR_SETTINGS),
            ("set-clipboard", OptionEffects::EMULATOR_SETTINGS),
            ("variation-selector-always-wide", OptionEffects::EMULATOR_SETTINGS),
            ("allow-passthrough", OptionEffects::EMULATOR_SETTINGS),
            ("allow-rename", OptionEffects::EMULATOR_SETTINGS),
            ("allow-set-title", OptionEffects::EMULATOR_SETTINGS),
            ("alternate-screen", OptionEffects::EMULATOR_SETTINGS),
            ("scroll-on-clear", OptionEffects::EMULATOR_SETTINGS),
            ("fill-character", OptionEffects::FILL_CELLS),
            ("key-table", OptionEffects::KEY_TABLE),
            ("user-keys", OptionEffects::USER_KEYS),
            ("status", OptionEffects::STATUS_TIMERS | OptionEffects::REDRAW_SCENES),
            ("status-interval", OptionEffects::STATUS_TIMERS),
            ("status-position", OptionEffects::REDRAW_SCENES),
            ("pane-border-indicators", OptionEffects::REDRAW_SCENES),
            ("pane-border-lines", OptionEffects::REDRAW_SCENES),
            ("pane-border-status", OptionEffects::REDRAW_SCENES | OptionEffects::SCROLLBAR_LAYOUT),
            (
                "pane-scrollbars",
                OptionEffects::REDRAW_SCENES
                    | OptionEffects::SCROLLBAR_LAYOUT
                    | OptionEffects::SCROLLBAR_VISIBILITY,
            ),
            ("pane-scrollbars-timeout", OptionEffects::REDRAW_SCENES),
            ("pane-scrollbars-position", OptionEffects::REDRAW_SCENES | OptionEffects::SCROLLBAR_LAYOUT),
            ("pane-scrollbars-style", OptionEffects::REDRAW_SCENES | OptionEffects::SCROLLBAR_STYLE),
            ("monitor-silence", OptionEffects::SILENCE_ALERTS),
            ("window-style", OptionEffects::PANE_STYLE),
            ("window-active-style", OptionEffects::PANE_STYLE),
            ("pane-colours", OptionEffects::PANE_PALETTE),
            ("codepoint-widths", OptionEffects::CODEPOINT_WIDTHS),
            ("input-buffer-size", OptionEffects::INPUT_BUFFER_SIZE),
            ("history-limit", OptionEffects::HISTORY_LIMIT),
        ];
        for (name, effects) in expected {
            let definition = OptionDef::find(name.as_bytes()).expect("change rule needs a schema entry");
            assert_eq!(definition.effects, effects, "{name}");
        }
        for definition in OPTIONS_TABLE {
            let name = definition.name;
            let effects = if name.starts_with("dark-theme-") || name.starts_with("light-theme-") {
                OptionEffects::THEME_COLOURS
            } else {
                match expected
                    .iter()
                    .find(|(expected_name, _)| *expected_name == name)
                {
                    Some((_, effects)) => *effects,
                    None => OptionEffects::empty(),
                }
            };
            assert_eq!(definition.effects, effects, "{name}");
        }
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
            if option.is_array() {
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
            assert!(option.is_array(), "{:?}", option.name);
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

    /// Given the fixed Linux shell, when the option default is read, then both boundaries use `/bin/sh`.
    #[test]
    fn shell_option_default_is_the_platform_shell() {
        let definition = OptionDef::find(b"default-shell").expect("default-shell is in the option table");
        let default = definition
            .default_string
            .expect("a string option has a default");
        assert_eq!(default.as_bytes(), PATH_BSHELL.as_bytes());
        assert_eq!(default, "/bin/sh", "the option shell changed");
        assert_eq!(PATH_BSHELL.as_bytes(), b"/bin/sh", "the exec shell changed");
    }

    mod input_buffer_default {
        use soma_kernel::input_limit::INPUT_BUF_DEFAULT_SIZE;

        use super::OptionDef;

        /// Given default input limits, when the schema and parser are queried, then both use one MiB.
        #[test]
        fn option_and_parser_keep_the_same_byte_limit() {
            // Given / When
            let definition = OptionDef::find(b"input-buffer-size").expect("input buffer option exists");
            // Then
            assert_eq!(definition.default_number, 1_048_576, "the option default changed");
            assert_eq!(definition.minimum, 1_048_576, "the minimum allocation changed");
            assert_eq!(INPUT_BUF_DEFAULT_SIZE, 1_048_576, "the parser limit changed");
        }
    }
}
