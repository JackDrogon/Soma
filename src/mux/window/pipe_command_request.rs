use crate::kernel::model_key::PaneKey;
use crate::kernel::queue_item::QueueItemId;
use bstr::BString;

/// Owned pipe command and directions carried across asynchronous closure of a pane's previous pipe.
/// The pane key identifies the intended owner and the queue item holds its deferred completion;
/// `None` command means close-only rather than spawning a replacement.
pub struct PipeCommandRequest {
    item: QueueItemId,
    pane: PaneKey,
    command: Option<BString>,
    pipe_to_stdin: bool,
    pipe_from_stdout: bool,
}

impl PipeCommandRequest {
    /// Carries the prepared command without executing it or retaining the pane or queue item.
    pub fn new(
        item: QueueItemId,
        pane: PaneKey,
        command: Option<BString>,
        pipe_to_stdin: bool,
        pipe_from_stdout: bool,
    ) -> Self {
        Self {
            item,
            pane,
            command,
            pipe_to_stdin,
            pipe_from_stdout,
        }
    }

    /// Non-owning command queue identity awaiting completion after the pipe transition.
    pub fn item(&self) -> QueueItemId {
        self.item
    }

    /// Non-owning pane identity to revalidate before executing the queued pipe command.
    pub fn pane(&self) -> PaneKey {
        self.pane
    }

    /// Borrowed prepared command bytes; `None` requests closure without a replacement child.
    pub fn command(&self) -> Option<&BString> {
        self.command
            .as_ref()
    }

    /// Whether pane output is sent to the pipe child's standard input.
    pub fn pipe_to_stdin(&self) -> bool {
        self.pipe_to_stdin
    }

    /// Whether the pipe child's standard output is fed into the pane's input.
    pub fn pipe_from_stdout(&self) -> bool {
        self.pipe_from_stdout
    }
}
