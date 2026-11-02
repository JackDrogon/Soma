use soma_id::resolved_target::ResolvedTarget;

use crate::prompt::prompt_flags::PromptFlags;
use crate::prompt::prompt_kind::PromptKind;

/// Borrowed prompt creation inputs; callbacks remain independently owned until installation succeeds.
#[derive(Clone, Copy)]
pub struct StatusPromptSpec<'a> {
    /// Optional command target copied into the prompt for later format expansion.
    pub target: Option<&'a ResolvedTarget>,
    /// Prompt label bytes; absence installs an empty label.
    pub message: Option<&'a [u8]>,
    /// Initial editable input bytes; absence starts with empty input.
    pub input: Option<&'a [u8]>,
    /// Editing, acceptance and formatting policies applied when installing the prompt.
    pub flags: PromptFlags,
    /// History category separating command input from search input.
    pub kind: PromptKind,
}
