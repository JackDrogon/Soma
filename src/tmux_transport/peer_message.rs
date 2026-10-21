use crate::runtime::witness::Descriptor;
use soma_tmux_ipc::FrameHeader;
use std::os::fd::OwnedFd;

/// Owned counterpart of tmux's `struct imsg`: header, binary payload and optional passed descriptor.
/// Dropping a message closes any descriptor not transferred out, with its witness intact.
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
    pub const fn header(&self) -> FrameHeader {
        self.header
    }

    /// Borrows the complete binary body, excluding the wire header and retaining embedded NULs.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Hand the carried descriptor, witness intact, to a consumer that keeps
    /// it. What stays behind is closed when the message is dropped, so exactly
    /// one owner ever closes it.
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

    use super::{Descriptor, OwnedFd, PeerMessage};
    use soma_tmux_ipc::FrameHeader;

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
