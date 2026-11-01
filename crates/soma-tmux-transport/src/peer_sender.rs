use std::os::fd::OwnedFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use soma_runtime::witness::descriptor::Descriptor;
use soma_tmux_ipc::frame::{FrameHeader, MAX_PAYLOAD_LEN};
use soma_tmux_ipc::message_type::MessageType;
use soma_tmux_ipc::outgoing::Outgoing;

use super::peers::PeerId;
use crate::peer_message::PeerMessage;

/// A peer's send capability; dispatch can queue output without borrowing the process.
/// Clones share an admission flag and outbox route; neither owns the socket. Frames and attached
/// descriptors accepted by the outbox retain their own ownership until written, dispatched or dropped.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::identify::IdentifyDone;
/// use soma_tmux_transport::peer_sender::PeerSender;
/// use soma_tmux_transport::peers::Peers;
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # let _entered = runtime.enter();
/// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
/// # let mut peers = Peers::new(std::sync::Arc::default());
/// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair().unwrap();
/// let sender: PeerSender = peers
///     .add_peer_fd(ours.into(), &mut resources)
///     .unwrap();
/// let another = sender.clone();
/// assert_eq!(another.id(), sender.id());
/// assert!(
///     another
///         .send(&IdentifyDone.encode(), None)
///         .is_ok()
/// );
/// sender.close();
/// assert!(
///     another
///         .send(&IdentifyDone.encode(), None)
///         .is_err()
/// );
/// ```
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
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources).unwrap();
    /// let id = sender.id();
    /// assert!(
    ///     peers
    ///         .peer(id)
    ///         .is_some()
    /// );
    /// assert_eq!(
    ///     sender
    ///         .clone()
    ///         .id(),
    ///     id
    /// );
    /// peers.remove_peer(id);
    /// assert!(
    ///     peers
    ///         .peer(id)
    ///         .is_none()
    /// );
    /// ```
    pub fn id(&self) -> PeerId {
        self.id
    }

    /// Closes the shared send-admission flag without discarding frames already accepted by the outbox.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::identify::IdentifyDone;
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources).unwrap();
    /// let another = sender.clone();
    /// sender
    ///     .send(&IdentifyDone.encode(), None)
    ///     .unwrap();
    /// sender.close();
    /// assert!(
    ///     another
    ///         .send(&IdentifyDone.encode(), None)
    ///         .is_err()
    /// );
    /// peers.drain_outbox();
    /// assert!(
    ///     peers
    ///         .peer(sender.id())
    ///         .unwrap()
    ///         .has_pending_output()
    /// );
    /// ```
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
    ) -> Result<(), Option<OwnedFd>> {
        if !self
            .open
            .load(Ordering::Acquire)
            || payload.len() > MAX_PAYLOAD_LEN
        {
            return Err(descriptor);
        }
        let wire = u32::from(message_type);
        let id = self
            .id
            .resource();
        log::debug!("sending message {} to peer {id:#x} ({} bytes)", wire, payload.len());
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
    ///
    /// # Examples
    ///
    /// A closed capability returns the owned descriptor rather than closing it:
    ///
    /// ```
    /// use std::os::unix::net::UnixStream;
    ///
    /// use soma_tmux_ipc::message::identify::IdentifyStdin;
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = UnixStream::pair().unwrap();
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources).unwrap();
    /// assert!(
    ///     sender
    ///         .send(&IdentifyStdin.encode(), None)
    ///         .is_ok()
    /// );
    /// sender.close();
    /// let (descriptor, _other) = UnixStream::pair().unwrap();
    /// let returned = sender
    ///     .send(&IdentifyStdin.encode(), Some(descriptor.into()))
    ///     .unwrap_err()
    ///     .unwrap();
    /// assert!(rustix::io::fcntl_getfd(&returned).is_ok());
    /// ```
    pub fn send(&self, message: &Outgoing, descriptor: Option<OwnedFd>) -> Result<(), Option<OwnedFd>> {
        self.send_payload(message.message_type(), message.payload(), descriptor)
    }
}
