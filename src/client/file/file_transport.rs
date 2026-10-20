use std::io;

use crate::runtime::channel::{self, Queued};
use crate::runtime::flow::{ResourceEpoch, TransitBytes};

const FILE_EVENT_CAPACITY: usize = 64;

/// Epoch-tagged file-task events delivered in transport order to the role.
/// Data owns its bytes until consumed; Done precedes the task's join/fence,
/// so the role must wait for retirement before closing the resource.
pub enum FileDriverEvent {
    Data {
        source: ResourceEpoch,
        /// Owned by the event until the driver hands it to the client file,
        /// which then reports the same bytes from its own buffer.
        bytes: TransitBytes,
    },
    WriteProgress {
        source: ResourceEpoch,
        bytes: usize,
    },
    Done {
        source: ResourceEpoch,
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
pub type FileEventSender = channel::Sender<FileDriverEvent>;
/// Role-owned consumer of file events; dropping it terminates task event delivery.
pub type FileEventReceiver = channel::Receiver<FileDriverEvent>;
/// File owner's bounded write-chunk producer; dropping it requests drain then EOF.
pub(crate) type FileOutputSender = channel::Sender<Vec<u8>>;
/// Creates the bounded FIFO shared by file tasks and one role's synchronous dispatcher.
pub fn file_event_channel() -> (FileEventSender, FileEventReceiver) {
    channel::bounded(FILE_EVENT_CAPACITY)
}
