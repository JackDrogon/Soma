use soma_kernel::error::Error;
use soma_kernel::key_event::KeyEvent;
use soma_kernel::model_key::{ClientKey, CopyJobKey, SourceFileKey, TreeContinuationKey};

/// Closed, once-only work reached in queue order, corresponding to tmux's queue callbacks.
/// Resource-bearing work names an owner in its domain; execution and cancellation release it explicitly.
#[must_use]
pub enum Continuation {
    /// Runs the initial client's configured command after startup configuration has completed.
    DefaultClientCommand,
    /// Reports that a read-only client cannot execute the requested command or binding.
    RejectReadOnly,
    /// Completes a client's command batch, requesting exit or preparing further control input.
    ClientCommandDone,
    /// Dispatches a retained terminal key event when its queue position is reached.
    DispatchKey {
        /// The decoded key and mouse facts captured at input admission.
        event: KeyEvent,
    },
    /// Holds a live client's queue until startup configuration finishes.
    StartupBarrier,
    /// Marks startup configuration complete and releases clients waiting for it.
    StartupDone,
    /// Saves the initial key bindings after their queued definitions have executed.
    SaveBindingDefaults,
    /// Emits a control-protocol parse error with the item's framing information.
    ControlParseError {
        /// The parsing failure to write inside the control error frame.
        error: Error,
    },
    /// Sends a synthetic confirmation key to an installed status prompt.
    StatusPromptAccept {
        /// The client whose status prompt receives the confirmation.
        client: ClientKey,
    },
    /// Resumes a tree-mode command after its prompt has been accepted.
    TreePromptAccept {
        /// The tree continuation owner consumed on dispatch or cancellation.
        token: TreeContinuationKey,
    },
    /// Refreshes a tree-mode view if its retained target is still live.
    TreeRefresh {
        /// The retained tree state consumed on refresh or cancellation.
        token: TreeContinuationKey,
    },
    /// Advances the queue without executing a command or producing an effect.
    EmptyCommand,
    /// Reports a stored failure through the queue item's normal error destination.
    ReportError {
        /// The failure retained until this item reaches the head of its queue.
        error: Error,
    },
    /// Finishes a sourced command file after its queued commands have executed.
    SourceFileDone {
        /// The source-file owner whose depth and retained resources must be released.
        token: SourceFileKey,
    },
    /// Starts a prepared copy-pipe job at its ordered position in the queue.
    StartCopyJob {
        /// The prepared job owner consumed on launch or cancellation.
        token: CopyJobKey,
    },
}
