use crate::app::core::CoreState;
use crate::command::cmd_find::FindState;
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
use crate::format::{FormatContext, FormatTree};
use crate::terminal::screen::screen_set_cursor_style;
use crate::terminal::style::style_cursor_colour_bytes;
use crate::ui::prompt::{MODEKEY_VI, PromptCallbacks, PromptKind};
use crate::ui::prompt_look::PromptLook;
use bstr::BString;

/// Plain prompt input data; callers override only their fields over inherited options.
#[derive(Default)]
pub struct PromptOptions {
    pub(crate) target: Option<FindState>,
    pub(crate) prompt: BString,
    pub(crate) input: BString,
    pub(crate) kind: PromptKind,
    pub(crate) flags: i32,
    pub(crate) normal: PromptLook,
    pub(crate) command: PromptLook,
    pub(crate) message_format: Option<BString>,
    pub(crate) vi_keys: bool,
    pub(crate) word_separators: BString,
    pub(crate) callbacks: Option<PromptCallbacks>,
}

pub(super) fn prompt_option_bytes(mut value: BString) -> BString {
    let length = crate::platform::bytes::c_string_bytes(&value).len();
    value.truncate(length);
    value
}

impl PromptOptions {
    /// Reads inherited message styles, cursor looks and input options from `owner`.
    pub(crate) fn from_options(core: &CoreState, owner: OptionOwner) -> Self {
        let mut normal = PromptLook {
            style_text: prompt_option_bytes(option_string(core, owner, b"message-style")),
            ..PromptLook::default()
        };
        let mut command = PromptLook {
            style_text: prompt_option_bytes(option_string(core, owner, b"message-command-style")),
            ..PromptLook::default()
        };
        screen_set_cursor_style(
            option_number(core, owner, b"prompt-cursor-style") as u32,
            &mut normal.cursor,
            &mut normal.cursor_mode,
        );
        screen_set_cursor_style(
            option_number(core, owner, b"prompt-command-cursor-style") as u32,
            &mut command.cursor,
            &mut command.cursor_mode,
        );
        let options = core.options(owner);
        for (look, name) in
            [(&mut normal, b"message-style".as_slice()), (&mut command, b"message-command-style".as_slice())]
        {
            let mut tree = FormatTree::new_for_keys(core, FormatContext::NoJobs, None, None, 0, 0);
            let style = options.style(name, Some(&mut tree));
            look.style = style
                .unwrap_or_default()
                .cell;
        }
        normal.cursor_colour = style_cursor_colour_bytes(options, b"prompt-cursor-colour");
        command.cursor_colour = style_cursor_colour_bytes(options, b"prompt-command-cursor-colour");
        Self {
            normal,
            command,
            message_format: Some(prompt_option_bytes(option_string(core, owner, b"message-format"))),
            vi_keys: option_number(core, owner, b"status-keys") == i64::from(MODEKEY_VI),
            word_separators: prompt_option_bytes(option_string(core, owner, b"word-separators")),
            ..Self::default()
        }
    }
}
