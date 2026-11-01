use bstr::BString;
use soma_kernel::key::key::Key;
use soma_kernel::mouse::MouseEvent;
use soma_kernel::target::ResolvedTarget;

/// Saved opening input used to synthesize a queue event, without a client or byte owner.
#[derive(Clone, Copy)]
pub struct MenuCommandEvent {
    /// Key that opened the menu, reused as the queued command's input event.
    pub key: Key,
    /// Copied opening mouse report, retained after the original input borrow ends.
    pub mouse: MouseEvent,
}

/// A selected row's command with the menu's saved target and opening event, detached from the menu owner.
pub struct MenuSubmission {
    /// Expanded command bytes to parse and enqueue for the selected row.
    pub command: BString,
    /// Saved target context for command execution, without pinning its model objects.
    pub target: ResolvedTarget,
    /// Opening input to attach to the queue item, absent when no opening key was recorded.
    pub event: Option<MenuCommandEvent>,
}
