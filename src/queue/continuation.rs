use crate::kernel::error::Error;
use crate::kernel::key_event::KeyEvent;
use crate::kernel::model_key::{ClientKey, CopyJobKey, SourceFileKey, TreeContinuationKey};

/// Closed, once-only work reached in queue order, corresponding to tmux's queue callbacks.
/// Resource-bearing work names an owner in its domain; execution and cancellation release it explicitly.
#[must_use]
pub enum Continuation {
    DefaultClientCommand,
    RejectReadOnly,
    ClientCommandDone,
    DispatchKey {
        event: KeyEvent,
    },
    StartupBarrier,
    StartupDone,
    SaveBindingDefaults,
    ControlParseError {
        error: Error,
    },
    StatusPromptAccept {
        client: ClientKey,
    },
    TreePromptAccept {
        token: TreeContinuationKey,
    },
    TreeRefresh {
        token: TreeContinuationKey,
    },
    EmptyCommand,
    ReportError {
        error: Error,
    },
    SourceFileDone {
        token: SourceFileKey,
    },
    StartCopyJob {
        token: CopyJobKey,
    },
}
