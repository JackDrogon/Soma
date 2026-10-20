use crate::kernel::model_key::{PaneKey, WindowKey};
use bstr::BString;

/// OSC 133 command lifecycle event after the pane's timing/status state is committed.
pub enum PaneCommandNotification {
    Started,
    Finished,
}

/// Command state sampled at the original commit and model-read points, before payload preparation.
pub struct InputCommandFacts {
    pub pane: PaneKey,
    pub window: WindowKey,
    pub running: bool,
    pub start_time: i64,
    pub end_time: i64,
    pub status: Option<u8>,
}

/// Owned notification facts captured during parsing; the server resolves targets when executing them.
/// No variant borrows the parser, screen or model, so repeated sequences retain distinct values.
pub enum InputNotice {
    /// The accepted title bytes, rather than a later read of the screen's current title.
    TitleChanged {
        pane: PaneKey,
        title: BString,
    },
    /// Command timing, running state and status sampled immediately after its synchronous commit.
    Command {
        kind: PaneCommandNotification,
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
