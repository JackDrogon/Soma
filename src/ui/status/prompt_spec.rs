use crate::kernel::target::ResolvedTarget;
use crate::ui::prompt::{PromptFlags, PromptKind};

/// Borrowed prompt creation inputs; callbacks remain independently owned until installation succeeds.
#[derive(Clone, Copy)]
pub struct StatusPromptSpec<'a> {
    pub target: Option<&'a ResolvedTarget>,
    pub message: Option<&'a [u8]>,
    pub input: Option<&'a [u8]>,
    pub flags: PromptFlags,
    pub kind: PromptKind,
}
