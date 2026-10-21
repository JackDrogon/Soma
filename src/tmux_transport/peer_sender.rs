use std::os::fd::OwnedFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use super::PeerId;
use crate::runtime::witness::Descriptor;
use crate::tmux_transport::PeerMessage;
use soma_tmux_ipc::{FrameHeader, MAX_PAYLOAD_LEN, MessageType, Outgoing};

/// A peer's send capability; dispatch can queue output without borrowing the process.
/// Clones share an admission flag and outbox route; neither owns the socket. Frames and attached
/// descriptors accepted by the outbox retain their own ownership until written, dispatched or dropped.
#[derive(Clone)]
pub struct PeerSender {
    id: PeerId,
    open: Arc<AtomicBool>,
    tx: mpsc::Sender<(PeerId, PeerMessage)>,
    process_id: u32,
}

impl PeerSender {
    /// Creates a send capability from its peer identity, admission flag and outbox route.
    pub(crate) fn new(
        id: PeerId,
        open: Arc<AtomicBool>,
        tx: mpsc::Sender<(PeerId, PeerMessage)>,
        process_id: u32,
    ) -> Self {
        Self {
            id,
            open,
            tx,
            process_id,
        }
    }

    /// Resource-generation and I/O-epoch identity shared by every clone of this send capability.
    pub fn id(&self) -> PeerId {
        self.id
    }

    /// Closes the shared send-admission flag without discarding frames already accepted by the outbox.
    pub fn close(&self) {
        self.open
            .store(false, Ordering::Release);
    }

    /// Raw frame path for the transport; endpoint code sends `Outgoing` values through [`Self::send`].
    /// Port of `proc_send()`: rejects a closed capability, oversized payload or disconnected outbox,
    /// returning the descriptor to the caller on failure. Success transfers ownership to the queue,
    /// not proof of physical delivery; accepted frames may still be dropped when the peer disappears.
    pub(crate) fn send_payload(
        &self,
        message_type: MessageType,
        payload: &[u8],
        descriptor: Option<OwnedFd>,
    ) -> std::result::Result<(), Option<OwnedFd>> {
        if !self
            .open
            .load(Ordering::Acquire)
            || payload.len() > MAX_PAYLOAD_LEN
        {
            return Err(descriptor);
        }
        let wire = u32::from(message_type);
        crate::log_debug!("sending message {} to peer {:p} ({} bytes)", wire, self, payload.len());
        let header = FrameHeader::outgoing(message_type, self.process_id);
        let descriptor = descriptor.map(Descriptor::owned);
        let message = PeerMessage::new(header, payload, descriptor);
        self.tx
            .send((self.id, message))
            .map_err(|error| {
                error
                    .0
                    .1
                    .into_parts()
                    .2
                    .map(Descriptor::release_ownership)
            })
    }

    /// Queues one encoded protocol message with an optional owned descriptor.
    /// Failure returns the descriptor; success transfers ownership to the queue, not proof of delivery.
    pub fn send(
        &self,
        message: &Outgoing,
        descriptor: Option<OwnedFd>,
    ) -> std::result::Result<(), Option<OwnedFd>> {
        self.send_payload(message.message_type(), message.payload(), descriptor)
    }
}
