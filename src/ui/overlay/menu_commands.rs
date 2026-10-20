use crate::kernel::key::Key;
use crate::kernel::mouse::MouseEvent;
use crate::kernel::target::ResolvedTarget;
use bstr::BString;

/// Saved opening input used to synthesize a queue event, without a client or byte owner.
#[derive(Clone, Copy)]
pub struct MenuCommandEvent {
    pub key: Key,
    pub mouse: MouseEvent,
}

/// A selected row's command with the menu's saved target and opening event, detached from the menu owner.
pub struct MenuSubmission {
    pub command: BString,
    pub target: ResolvedTarget,
    pub event: Option<MenuCommandEvent>,
}
