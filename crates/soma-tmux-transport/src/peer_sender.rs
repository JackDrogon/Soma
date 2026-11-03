use std::os::fd::OwnedFd;
use std::rc::Rc;

use soma_tmux_ipc::frame::{FrameHeader, MAX_PAYLOAD_LEN};
use soma_tmux_ipc::outgoing::Outgoing;

use super::peers::PeerId;
use crate::peer_stage::PeerStage;

/// A peer's send capability; dispatch can queue output without borrowing the peer table.
///
/// Clones share the peer's staged frames; none owns the socket. A frame accepted by [`Self::send`] keeps its
/// descriptor until the write that carries it, or until the peer goes away.
#[derive(Clone, Debug)]
pub struct PeerSender {
    id: PeerId,
    stage: Rc<PeerStage>,
    process_id: u32,
}

impl PeerSender {
    /// A capability for the peer whose frames `stage` collects.
    pub(crate) fn new(id: PeerId, stage: Rc<PeerStage>, process_id: u32) -> Self {
        Self {
            id,
            stage,
            process_id,
        }
    }

    /// The peer this capability sends to, shared by every clone.
    pub fn id(&self) -> PeerId {
        self.id
    }

    /// Stops every clone from sending, without discarding frames already accepted.
    pub fn close(&self) {
        self.stage
            .close();
    }

    /// Queues one encoded protocol message with an optional owned descriptor (upstream `proc_send()`).
    ///
    /// # Errors
    ///
    /// A closed capability or an oversized payload hands the descriptor back. Success means the frame is queued,
    /// not delivered; a peer that goes away drops it.
    pub fn send(&self, message: &Outgoing, descriptor: Option<OwnedFd>) -> Result<(), Option<OwnedFd>> {
        let payload = message.payload();
        if payload.len() > MAX_PAYLOAD_LEN {
            return Err(descriptor);
        }
        let message_type = message.message_type();
        log::debug!(
            "sending message {} to peer {:?} ({} bytes)",
            u32::from(message_type),
            self.id,
            payload.len()
        );
        self.stage
            .compose(FrameHeader::outgoing(message_type, self.process_id), payload, descriptor)
    }
}
