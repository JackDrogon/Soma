use soma_error::error::Error;
use soma_id::model_key::{ClientKey, CommandTaskId};
use soma_key::key_event::KeyEvent;

/// Closed, once-only work reached in queue order, corresponding to tmux's queue callbacks.
/// Resource-bearing work names a command task whose item owns its cancellation lifetime.
#[must_use]
pub enum Continuation {
    /// Runs a command task when its queue position is reached.
    Task {
        /// The command task retained until execution or item cancellation.
        task: CommandTaskId,
    },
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
    /// Advances the queue without executing a command or producing an effect.
    EmptyCommand,
    /// Reports a stored failure through the queue item's normal error destination.
    ReportError {
        /// The failure retained until this item reaches the head of its queue.
        error: Error,
    },
}
