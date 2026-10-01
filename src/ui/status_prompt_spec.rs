use crate::command::cmd_find::FindState;
use crate::ui::prompt::PromptKind;
use std::ffi::CStr;

/// Borrowed prompt creation inputs; callbacks remain independently owned until installation succeeds.
#[derive(Clone, Copy)]
pub(crate) struct StatusPromptSpec<'a> {
    pub(crate) target: Option<&'a FindState>,
    pub(crate) message: Option<&'a CStr>,
    pub(crate) input: Option<&'a CStr>,
    pub(crate) flags: i32,
    pub(crate) kind: PromptKind,
}
