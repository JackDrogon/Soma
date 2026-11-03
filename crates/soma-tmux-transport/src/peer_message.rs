use std::os::fd::OwnedFd;

use soma_resource::port::DescriptorFrame;
use soma_resource_probe::witness::descriptor::Descriptor;
use soma_tmux_ipc::frame::{FrameHeader, WIRE_HEADER_LEN};

/// Owned counterpart of tmux's `struct imsg`: header, binary payload and optional passed descriptor.
/// Dropping a message closes any descriptor not transferred out, with its witness intact.
#[derive(Debug)]
pub struct PeerMessage {
    header: FrameHeader,
    payload: Vec<u8>,
    /// The header carried `IMSGF_HASFD`, so the frame claims the descriptor received with its header.
    wants_descriptor: bool,
    descriptor: Option<Descriptor<OwnedFd>>,
}

impl PeerMessage {
    /// A frame as decoded, before the socket pairs it with the descriptor its header asks for.
    pub(crate) fn received(header: FrameHeader, payload: &[u8], wants_descriptor: bool) -> Self {
        Self {
            header,
            payload: payload.to_vec(),
            wants_descriptor,
            descriptor: None,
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
}

impl DescriptorFrame for PeerMessage {
    /// Upstream binds the descriptor while parsing the header, so the claim point is the header's end.
    fn descriptor_claim(&self) -> Option<usize> {
        self.wants_descriptor
            .then_some(WIRE_HEADER_LEN)
    }

    /// The kernel created the descriptor for this role on receipt; it is counted from here until it is closed.
    fn attach(&mut self, fd: OwnedFd) {
        self.descriptor = Some(Descriptor::owned(fd));
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream as StdUnixStream;

    use soma_resource::port::DescriptorFrame;
    use soma_tmux_ipc::frame::{FrameHeader, WIRE_HEADER_LEN};

    use super::PeerMessage;

    fn header() -> FrameHeader {
        FrameHeader {
            message_type: 17,
            encoded_len: 20,
            peer_id: 23,
            process_id: 29,
        }
    }

    #[test]
    fn copied_binary_payload_is_independently_owned() {
        let mut payload = [0xff, 0, 0x80, b'\n'];
        let message = PeerMessage::received(header(), &payload, false);
        payload.fill(0);
        assert_eq!(message.payload(), &[0xff, 0, 0x80, b'\n']);
        assert_eq!(message.header(), header());
    }

    #[test]
    fn only_a_marked_header_claims_a_descriptor_and_it_can_be_taken_once() {
        assert_eq!(PeerMessage::received(header(), b"", false).descriptor_claim(), None);
        let mut message = PeerMessage::received(header(), b"data", true);
        assert_eq!(message.descriptor_claim(), Some(WIRE_HEADER_LEN));
        let (passed, _other) = StdUnixStream::pair().expect("failed to create socket pair");
        message.attach(passed.into());
        assert!(
            message
                .take_descriptor()
                .is_some()
        );
        assert!(
            message
                .take_descriptor()
                .is_none()
        );
    }
}
