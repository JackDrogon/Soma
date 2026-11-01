use bstr::BString;
use soma_config::cursor_colour::{
    PROMPT_COMMAND_CURSOR_COLOUR, PROMPT_CURSOR_COLOUR, style_cursor_colour_bytes,
};
use soma_config::options::option_owner::OptionOwner;
use soma_emulator::screen::default_cursor::{CursorStyle, screen_set_cursor_style};
use soma_emulator::screen::screen::ScreenMode;
use soma_format::format_borrow::FormatBorrow;
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_kernel::cell::Cell;
use soma_kernel::colour::colour::{AnsiColour, Colour};
use soma_kernel::option_choices::ModeKeys;
use soma_kernel::queue_item::QueueItemId;
use soma_kernel::target::ResolvedTarget;
use soma_text::c_string;

use crate::prompt::continuation::PromptContinuation;
use crate::prompt::prompt_flags::PromptFlags;
use crate::prompt::prompt_kind::PromptKind;

/// Plain prompt input data; callers override only their fields over inherited options.
#[derive(Default)]
pub struct PromptOptions {
    /// Optional model target supplying defaults for label and input format expansion.
    pub target: Option<ResolvedTarget>,
    /// Label bytes expanded during layout, truncated at the first NUL during creation.
    pub prompt: BString,
    /// Initial input expanded unless `NO_FORMAT` is set, or retained as the initial incremental search.
    pub input: BString,
    /// Purpose selecting the history store and command-completion eligibility.
    pub kind: PromptKind,
    /// Creation and editing policies copied into the prompt's mutable state.
    pub flags: PromptFlags,
    /// Text style and cursor settings used outside vi command mode.
    pub normal: PromptLook,
    /// Text style and cursor settings used in vi command mode.
    pub command: PromptLook,
    /// Outer label format using `message`; `None` supplies an empty format.
    pub message_format: Option<BString>,
    /// Whether editing uses vi insertion and command modes instead of Emacs keys.
    pub vi_keys: bool,
    /// Single-byte separator characters used by word-motion editing.
    pub word_separators: BString,
    /// Input policy transferred to the prompt identity; creation requires `Some`.
    pub continuation: Option<PromptContinuation>,
    /// Queue item resumed once on acceptance, cancellation or explicit prompt release.
    pub waiting_item: Option<QueueItemId>,
    /// Client-routing policy retained in the identity for later input delivery.
    pub client: super::continuation::PromptClient,
}

/// The normal or command-mode look of one prompt line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptLook {
    style: Cell,
    style_text: BString,
    cursor: CursorStyle,
    cursor_colour: Colour,
    cursor_mode: ScreenMode,
}

impl PromptLook {
    /// Reads paired normal and command looks, preserving option-read and format-expansion order.
    fn from_options(formats: FormatBorrow<'_>, owner: OptionOwner) -> (Self, Self) {
        let options = formats.options(owner);
        let mut normal = Self {
            style_text: prompt_option_bytes(options.string(b"message-style")),
            ..Self::default()
        };
        let mut command = Self {
            style_text: prompt_option_bytes(options.string(b"message-command-style")),
            ..Self::default()
        };
        screen_set_cursor_style(
            options.number(b"prompt-cursor-style") as u32,
            &mut normal.cursor,
            &mut normal.cursor_mode,
        );
        screen_set_cursor_style(
            options.number(b"prompt-command-cursor-style") as u32,
            &mut command.cursor,
            &mut command.cursor_mode,
        );
        for (look, name) in
            [(&mut normal, b"message-style".as_slice()), (&mut command, b"message-command-style".as_slice())]
        {
            let mut tree = FormatTree::new_for_keys(
                formats,
                FormatContext::NoJobs,
                None,
                None,
                FormatTag::None,
                FormatFlags::empty(),
            );
            let links = tree.style_links();
            look.style = options
                .style(name, links, |text| tree.expand(&text))
                .unwrap_or_default()
                .cell;
        }
        normal.cursor_colour = options.with_string(PROMPT_CURSOR_COLOUR, style_cursor_colour_bytes);
        command.cursor_colour = options.with_string(PROMPT_COMMAND_CURSOR_COLOUR, style_cursor_colour_bytes);
        (normal, command)
    }

    /// Transfers the paired cell, raw style text and cursor settings into a prompt.
    pub(crate) fn into_parts(self) -> (Cell, BString, CursorStyle, Colour, ScreenMode) {
        (self.style, self.style_text, self.cursor, self.cursor_colour, self.cursor_mode)
    }
}

impl Default for PromptLook {
    fn default() -> Self {
        // C zero means black here, not Colour::default() (SGR 39).
        Self {
            style: Cell::ZEROED,
            style_text: BString::default(),
            cursor: CursorStyle::Default,
            cursor_colour: Colour::Basic(AnsiColour::Black),
            cursor_mode: ScreenMode::empty(),
        }
    }
}

/// Takes ownership of option bytes and truncates at the C-string boundary used by prompt options.
pub(super) fn prompt_option_bytes(mut value: BString) -> BString {
    let length = c_string::c_string_bytes(&value).len();
    value.truncate(length);
    value
}

impl PromptOptions {
    /// Reads inherited message styles, cursor looks and input options from `owner`.
    pub fn from_options(formats: FormatBorrow<'_>, owner: OptionOwner) -> Self {
        let (normal, command) = PromptLook::from_options(formats, owner);
        let options = formats.options(owner);
        Self {
            normal,
            command,
            message_format: Some(prompt_option_bytes(options.string(b"message-format"))),
            vi_keys: ModeKeys::from(options.number(b"status-keys")) == ModeKeys::Vi,
            word_separators: prompt_option_bytes(options.string(b"word-separators")),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use soma_config::options::option_def::OptionDef;
    use soma_test_harness::child_run::{child_log, new_run_root, run_child};

    use super::*;
    use crate::test_fixtures::UiFixture;

    #[test]
    fn paired_styles_expand_between_cursor_and_input_option_reads() {
        use std::{env, fs};
        let stages = [
            ("SOMA_PROMPT_MESSAGE_STYLE", b"message-style".as_slice()),
            ("SOMA_PROMPT_COMMAND_STYLE", b"message-command-style"),
            ("SOMA_PROMPT_CURSOR_STYLE", b"prompt-cursor-style"),
            ("SOMA_PROMPT_COMMAND_CURSOR_STYLE", b"prompt-command-cursor-style"),
            ("SOMA_PROMPT_CURSOR_COLOUR", PROMPT_CURSOR_COLOUR),
            ("SOMA_PROMPT_COMMAND_CURSOR_COLOUR", PROMPT_COMMAND_CURSOR_COLOUR),
            ("SOMA_PROMPT_MESSAGE_FORMAT", b"message-format"),
            ("SOMA_PROMPT_STATUS_KEYS", b"status-keys"),
            ("SOMA_PROMPT_WORD_SEPARATORS", b"word-separators"),
        ];
        let missing = stages
            .iter()
            .position(|(env, _)| env::var_os(env).is_some());
        let fixture = UiFixture::new();
        let globals = fixture
            .borrow()
            .mux()
            .globals();
        {
            let mut store = globals
                .global_session_options()
                .borrow_mut();
            for (_, name) in stages {
                store.set_default(OptionDef::find(name).expect("known prompt option"), None);
            }
            store.set_string(b"message-style", b"fg=#{@normal}", false);
            store.set_string(b"message-command-style", b"fg=#{@command}", false);
            store.set_string(b"@normal", b"red", false);
            store.set_string(b"@command", b"green", false);
        }
        let formats = fixture
            .borrow()
            .formats();
        if let Some(missing) = missing {
            use soma_platform::log::logger::{log_add_level, log_open};
            let mut store = globals
                .global_session_options()
                .borrow_mut();
            for (_, name) in &stages[missing..] {
                store.remove(name);
            }
            drop(store);
            log_add_level();
            log_open(b"prompt-order");
            let _ = PromptOptions::from_options(formats, OptionOwner::GlobalSession);
            panic!("missing prompt option must be fatal");
        }

        let options = PromptOptions::from_options(formats, OptionOwner::GlobalSession);

        assert_eq!(
            options
                .normal
                .style
                .foreground,
            Colour::Basic(AnsiColour::Red)
        );
        assert_eq!(
            options
                .command
                .style
                .foreground,
            Colour::Basic(AnsiColour::Green)
        );
        assert_eq!(
            options
                .normal
                .style_text,
            b"fg=#{@normal}"
        );
        assert_eq!(
            options
                .command
                .style_text,
            b"fg=#{@command}"
        );
        // Missing suffixes expose read precedence through real fatal diagnostics and expansion logs.
        for (index, (env, name)) in stages
            .iter()
            .enumerate()
        {
            let root = new_run_root(env);
            let output = run_child(
                &root,
                env,
                "prompt::options::tests::paired_styles_expand_between_cursor_and_input_option_reads",
            );
            assert!(
                !output
                    .status
                    .success(),
                "missing option unexpectedly succeeded"
            );
            let log = child_log(&root, "tmux-prompt-order-");
            let messages: Vec<_> = log
                .lines()
                .filter_map(|line| {
                    line.split_once(' ')
                        .map(|(_, text)| text)
                })
                .collect();
            let observed: Vec<_> = messages
                .into_iter()
                .filter(|text| {
                    text.starts_with("options_string_to_style:") || text.starts_with("fatal: missing option ")
                })
                .collect();
            let fatal = format!("fatal: missing option {}", String::from_utf8_lossy(name));
            let mut expected = Vec::new();
            if index >= 4 {
                expected.push("options_string_to_style: message-style is 'fg=#{@normal}'");
                expected.push("options_string_to_style: message-command-style is 'fg=#{@command}'");
            }
            expected.push(&fatal);
            assert_eq!(observed, expected, "read/expansion order changed: {log}");
            fs::remove_dir_all(root).unwrap();
        }
    }
}
