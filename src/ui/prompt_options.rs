use crate::app::core::CoreState;
use crate::command::cmd_find::FindState;
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
use crate::terminal::screen::ModeKeys;
use crate::ui::prompt::{PromptCallbacks, PromptFlags, PromptKind};
use crate::ui::prompt_look::PromptLook;
use bstr::BString;

/// Plain prompt input data; callers override only their fields over inherited options.
#[derive(Default)]
pub struct PromptOptions {
    pub(crate) target: Option<FindState>,
    pub(crate) prompt: BString,
    pub(crate) input: BString,
    pub(crate) kind: PromptKind,
    pub(crate) flags: PromptFlags,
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
        let (normal, command) = PromptLook::from_options(core, owner);
        Self {
            normal,
            command,
            message_format: Some(prompt_option_bytes(option_string(core, owner, b"message-format"))),
            vi_keys: ModeKeys::from(option_number(core, owner, b"status-keys")) == ModeKeys::Vi,
            word_separators: prompt_option_bytes(option_string(core, owner, b"word-separators")),
            ..Self::default()
        }
    }
}
