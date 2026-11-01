use std::os::fd::OwnedFd;

use soma_runtime::witness::descriptor::Descriptor;
use soma_tmux_ipc::frame::FrameHeader;

/// Owned counterpart of tmux's `struct imsg`: header, binary payload and optional passed descriptor.
/// Dropping a message closes any descriptor not transferred out, with its witness intact.
///
/// # Examples
///
/// Receive an owned frame from a socket pair:
///
/// ```
/// use soma_tmux_ipc::message::identify::IdentifyDone;
/// use soma_tmux_transport::peer_message::PeerMessage;
/// use soma_tmux_transport::peers::Peers;
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # runtime.block_on(async {
/// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
/// # let mut peers = Peers::new(std::sync::Arc::default());
/// # let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
/// let sender = peers
///     .add_peer_fd(ours.into(), &mut resources)
///     .unwrap();
/// let receiver = peers
///     .add_peer_fd(theirs.into(), &mut resources)
///     .unwrap();
/// sender
///     .send(&IdentifyDone.encode(), None)
///     .unwrap();
/// peers.drain_outbox();
/// let message: PeerMessage = tokio::time::timeout(std::time::Duration::from_secs(2), async {
///     loop {
///         peers
///             .write_peer(sender.id())
///             .unwrap();
///         peers
///             .read_peer(receiver.id())
///             .unwrap();
///         if let Some(message) = peers
///             .next_frame(receiver.id())
///             .unwrap()
///         {
///             break message;
///         }
///         tokio::task::yield_now().await;
///     }
/// })
/// .await
/// .unwrap();
/// assert!(
///     message
///         .payload()
///         .is_empty()
/// );
/// # });
/// ```
#[derive(Debug)]
pub struct PeerMessage {
    header: FrameHeader,
    payload: Vec<u8>,
    descriptor: Option<Descriptor<OwnedFd>>,
}

impl PeerMessage {
    /// Takes already separated parts without validating their wire length or message-specific payload.
    /// The descriptor remains owned until taken by a consumer or dropped with this message.
    pub(crate) const fn from_parts(
        header: FrameHeader,
        payload: Vec<u8>,
        descriptor: Option<Descriptor<OwnedFd>>,
    ) -> Self {
        Self {
            header,
            payload,
            descriptor,
        }
    }

    /// Copies the payload and takes ownership of the descriptor, preserving its witness.
    pub(crate) fn new(header: FrameHeader, payload: &[u8], descriptor: Option<Descriptor<OwnedFd>>) -> Self {
        Self {
            header,
            payload: payload.to_vec(),
            descriptor,
        }
    }

    /// Copies the wire-header fields without transferring this message's payload or descriptor.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message_type::MessageType;
    /// use soma_tmux_ipc::message_type::PROTOCOL_VERSION;
    /// use soma_tmux_ipc::frame::WIRE_HEADER_LEN;
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(async {
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources).unwrap();
    /// # let receiver = peers.add_peer_fd(theirs.into(), &mut resources).unwrap();
    /// # sender.send(&soma_tmux_ipc::message::identify::IdentifyDone.encode(), None).unwrap();
    /// # peers.drain_outbox();
    /// # let message = tokio::time::timeout(std::time::Duration::from_secs(2), async {
    /// #     loop {
    /// #         peers.write_peer(sender.id()).unwrap();
    /// #         peers.read_peer(receiver.id()).unwrap();
    /// #         if let Some(message) = peers.next_frame(receiver.id()).unwrap() { break message; }
    /// #         tokio::task::yield_now().await;
    /// #     }
    /// # }).await.unwrap();
    /// let header = message.header();
    /// assert_eq!(header.message_type, u32::from(MessageType::MSG_IDENTIFY_DONE));
    /// assert_eq!(header.version(), PROTOCOL_VERSION);
    /// assert_eq!(header.encoded_len as usize, WIRE_HEADER_LEN);
    /// assert_eq!(header.process_id, std::process::id());
    /// # });
    /// ```
    pub const fn header(&self) -> FrameHeader {
        self.header
    }

    /// Borrows the complete binary body, excluding the wire header and retaining embedded NULs.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::WriteData;
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(async {
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources).unwrap();
    /// # let receiver = peers.add_peer_fd(theirs.into(), &mut resources).unwrap();
    /// let outgoing = WriteData { stream: 7, data: b"a\0\xffb" }.encode();
    /// # sender.send(&outgoing, None).unwrap();
    /// # peers.drain_outbox();
    /// # let message = tokio::time::timeout(std::time::Duration::from_secs(2), async {
    /// #     loop {
    /// #         peers.write_peer(sender.id()).unwrap();
    /// #         peers.read_peer(receiver.id()).unwrap();
    /// #         if let Some(message) = peers.next_frame(receiver.id()).unwrap() { break message; }
    /// #         tokio::task::yield_now().await;
    /// #     }
    /// # }).await.unwrap();
    /// assert_eq!(message.payload(), outgoing.payload());
    /// let decoded = WriteData::decode(message.payload()).unwrap();
    /// assert_eq!(decoded.stream, 7);
    /// assert_eq!(decoded.data, b"a\0\xffb");
    /// # });
    /// ```
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Hand the carried descriptor, witness intact, to a consumer that keeps
    /// it. What stays behind is closed when the message is dropped, so exactly
    /// one owner ever closes it.
    ///
    /// # Examples
    ///
    /// The descriptor can be taken once and outlives its carrier:
    ///
    /// ```
    /// use std::io::{Read, Write};
    /// use std::os::unix::net::UnixStream;
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(async {
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, theirs) = UnixStream::pair().unwrap();
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources).unwrap();
    /// # let receiver = peers.add_peer_fd(theirs.into(), &mut resources).unwrap();
    /// # let (passed, mut other) = UnixStream::pair().unwrap();
    /// # other.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
    /// # sender.send(&soma_tmux_ipc::message::identify::IdentifyStdin.encode(), Some(passed.into())).unwrap();
    /// # peers.drain_outbox();
    /// # let mut message = tokio::time::timeout(std::time::Duration::from_secs(2), async {
    /// #     loop {
    /// #         peers.write_peer(sender.id()).unwrap();
    /// #         peers.read_peer(receiver.id()).unwrap();
    /// #         if let Some(message) = peers.next_frame(receiver.id()).unwrap() { break message; }
    /// #         tokio::task::yield_now().await;
    /// #     }
    /// # }).await.unwrap();
    /// let descriptor = message.take_descriptor().unwrap();
    /// assert!(message.take_descriptor().is_none());
    /// drop(message);
    /// let mut kept = UnixStream::from(descriptor.release_ownership());
    /// kept.write_all(b"kept").unwrap();
    /// let mut bytes = [0; 4];
    /// other.read_exact(&mut bytes).unwrap();
    /// assert_eq!(&bytes, b"kept");
    /// # });
    /// ```
    pub fn take_descriptor(&mut self) -> Option<Descriptor<OwnedFd>> {
        self.descriptor
            .take()
    }

    /// Transfers all message parts, keeping any descriptor witness attached to its owned descriptor.
    pub(crate) fn into_parts(self) -> (FrameHeader, Vec<u8>, Option<Descriptor<OwnedFd>>) {
        (self.header, self.payload, self.descriptor)
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream as StdUnixStream;

    use soma_tmux_ipc::frame::FrameHeader;

    use super::{Descriptor, OwnedFd, PeerMessage};

    mod payload_copy {
        use super::{PeerMessage, header};

        /// Given borrowed binary bytes, when copied into a message, then later source changes cannot alter it.
        #[test]
        fn copied_binary_payload_is_independently_owned() {
            // Given
            let mut payload = [0xff, 0, 0x80, b'\n'];
            let message = PeerMessage::new(header(), &payload, None);

            // When
            payload.fill(0);

            // Then
            assert_eq!(message.payload(), &[0xff, 0, 0x80, b'\n']);
            assert_eq!(message.header(), header());
        }
    }

    fn header() -> FrameHeader {
        FrameHeader {
            message_type: 17,
            encoded_len: 20,
            peer_id: 23,
            process_id: 29,
        }
    }

    #[test]
    fn resource_ownership_peer_message_groups_header_payload_and_owned_fd() {
        let (descriptor, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
        let descriptor = Some(Descriptor::owned(OwnedFd::from(descriptor)));
        let message = PeerMessage::new(header(), b"data", descriptor);

        assert_eq!(message.header(), header());
        assert_eq!(message.payload(), b"data");
        let (actual_header, payload, descriptor) = message.into_parts();
        assert_eq!(actual_header, header());
        assert_eq!(payload, b"data");
        assert!(descriptor.is_some());
    }
}
