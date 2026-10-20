use crate::kernel::target::ResolvedTarget;
use crate::ui::prompt::{PromptFlags, PromptKind};
use std::ffi::CStr;

/// Borrowed prompt creation inputs; callbacks remain independently owned until installation succeeds.
#[derive(Clone, Copy)]
pub struct StatusPromptSpec<'a> {
    pub target: Option<&'a ResolvedTarget>,
    pub message: Option<&'a CStr>,
    pub input: Option<&'a CStr>,
    pub flags: PromptFlags,
    pub kind: PromptKind,
}
