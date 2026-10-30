use crate::config::cursor_colour::{
    PROMPT_COMMAND_CURSOR_COLOUR, PROMPT_CURSOR_COLOUR, style_cursor_colour_bytes,
};
use crate::config::options::OptionOwner;
use crate::emulator::screen::{CursorStyle, ScreenMode, screen_set_cursor_style};
use crate::format::{FormatBorrow, FormatContext, FormatFlags, FormatTag, FormatTree};
use crate::kernel::cell::Cell;
use crate::kernel::colour::{AnsiColour, Colour};
use crate::kernel::option_choices::ModeKeys;
use crate::kernel::queue_item::QueueItemId;
use crate::kernel::target::ResolvedTarget;
use crate::ui::prompt::{PromptContinuation, PromptFlags, PromptKind};
use bstr::BString;

/// Plain prompt input data; callers override only their fields over inherited options.
#[derive(Default)]
pub struct PromptOptions {
    pub target: Option<ResolvedTarget>,
    pub prompt: BString,
    pub input: BString,
    pub kind: PromptKind,
    pub flags: PromptFlags,
    pub normal: PromptLook,
    pub command: PromptLook,
    pub message_format: Option<BString>,
    pub vi_keys: bool,
    pub word_separators: BString,
    pub continuation: Option<PromptContinuation>,
    pub waiting_item: Option<QueueItemId>,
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
    let length = crate::text::c_string_bytes(&value).len();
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
    use super::*;
    use crate::config::options::OptionDef;
    use crate::ui::test_support::UiFixture;
    use soma_test_harness::{child_log, new_run_root, run_child};

    #[test]
    fn paired_styles_expand_between_cursor_and_input_option_reads() {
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
            .position(|(env, _)| std::env::var_os(env).is_some());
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
            use crate::platform::log::{log_add_level, log_open};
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
                "ui::prompt::options::tests::paired_styles_expand_between_cursor_and_input_option_reads",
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
            std::fs::remove_dir_all(root).unwrap();
        }
    }
}
