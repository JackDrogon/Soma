use std::io;

use soma_runtime::channel;
use soma_runtime::channel::queued::Queued;
use soma_runtime::flow::transit_bytes::TransitBytes;
use soma_runtime::flow::write_protocol::ResourceEpoch;

const FILE_EVENT_CAPACITY: usize = 64;

/// Epoch-tagged file-task events delivered in transport order to the role.
/// Data owns its bytes until consumed; Done precedes the task's join/fence,
/// so the role must wait for retirement before closing the resource.
pub enum FileDriverEvent {
    /// Transfers newly read bytes from the task to the role's file buffer.
    Data {
        /// Resource incarnation that produced the input, used to reject stale events.
        source: ResourceEpoch,
        /// Owned by the event until the driver hands it to the client file,
        /// which then reports the same bytes from its own buffer.
        bytes: TransitBytes,
    },
    /// Reports bytes written so the role can reduce its outstanding output count.
    WriteProgress {
        /// Resource incarnation whose output advanced.
        source: ResourceEpoch,
        /// Number of bytes written since the previous progress report.
        bytes: usize,
    },
    /// Reports that task I/O ended; resource retirement still follows separately.
    Done {
        /// Resource incarnation whose task finished.
        source: ResourceEpoch,
        /// Successful I/O completion or the error that ended the task.
        result: io::Result<()>,
    },
}

/// A file event's bytes are already witnessed by the transit buffer inside it,
/// so the channel adds nothing of its own.
impl Queued for FileDriverEvent {
    #[cfg(soma_internal_resource_probe)]
    fn queued_payload(&self) -> (usize, usize) {
        (0, 0)
    }
}

/// Task-owned producer for the bounded file-event queue shared with the role.
pub type FileEventSender = channel::sender::Sender<FileDriverEvent>;
/// Role-owned consumer of file events; dropping it terminates task event delivery.
pub type FileEventReceiver = channel::receiver::Receiver<FileDriverEvent>;
/// File owner's bounded write-chunk producer; dropping it requests drain then EOF.
pub(crate) type FileOutputSender = channel::sender::Sender<Vec<u8>>;
/// Creates the bounded FIFO shared by file tasks and one role's synchronous dispatcher.
pub fn file_event_channel() -> (FileEventSender, FileEventReceiver) {
    channel::sender::bounded(FILE_EVENT_CAPACITY)
}
