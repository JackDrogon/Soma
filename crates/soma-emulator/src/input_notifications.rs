use bstr::BString;
use soma_kernel::model_key::{PaneKey, WindowKey};

/// OSC 133 command lifecycle event after the pane's timing/status state is committed.
pub enum PaneCommandNotification {
    /// OSC 133 committed the start of command execution.
    Started,
    /// OSC 133 committed command completion and its result.
    Finished,
}

/// Command state sampled at the original commit and model-read points, before payload preparation.
pub struct InputCommandFacts {
    /// Pane whose shell-integration state was sampled.
    pub pane: PaneKey,
    /// Window containing the pane at the sampling point.
    pub window: WindowKey,
    /// Whether the command was still executing when these facts were captured.
    pub running: bool,
    /// Command-start time in Unix seconds, or zero if not recorded.
    pub start_time: i64,
    /// Command-end time in Unix seconds, or zero if not recorded.
    pub end_time: i64,
    /// Captured exit status, absent until a command result is available.
    pub status: Option<u8>,
}

/// Owned notification facts captured during parsing; the server resolves targets when executing them.
/// No variant borrows the parser, screen or model, so repeated sequences retain distinct values.
pub enum InputNotice {
    /// The accepted title bytes, rather than a later read of the screen's current title.
    TitleChanged {
        /// Pane whose title was updated by this sequence.
        pane: PaneKey,
        /// Accepted raw title bytes owned by this particular notice.
        title: BString,
    },
    /// Command timing, running state and status sampled immediately after its synchronous commit.
    Command {
        /// Command lifecycle transition to publish.
        kind: PaneCommandNotification,
        /// Committed command state retained independently of subsequent input.
        facts: InputCommandFacts,
        /// Duration clock sampled with the notice, not when the batch is later executed.
        now: i64,
    },
    /// A prompt mark whose process timestamp has already been committed.
    ShellPrompt(PaneKey),
    /// A bell notice recorded before its corresponding alert is queued.
    Bell(PaneKey),
    /// A clipboard selection already written synchronously to the pane's terminals.
    SetClipboard(PaneKey),
    /// The name captured after a buffer's synchronous insertion, without rereading the store at delivery.
    PasteBufferChanged(BString),
    /// The name captured before a buffer's synchronous removal, in original eviction order.
    PasteBufferDeleted(BString),
    /// The initial activity commit, executed before acquiring the parser or writer.
    Activity(PaneKey),
}
