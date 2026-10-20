use crate::kernel::error::{Error, IpcError, Result};
use crate::platform::bytes::c_string_bytes;
use crate::runtime::witness::Descriptor;
use bstr::BString;
use std::os::fd::{AsRawFd, OwnedFd};

/// Fields of tmux's `struct imsg_hdr`; the codec interprets length and the descriptor marker.
/// Keeping a header alone does not own or validate the corresponding payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PeerMessageHeader {
    pub message_type: u32,
    pub encoded_len: u32,
    pub peer_id: u32,
    pub process_id: u32,
}

/// Owned counterpart of tmux's `struct imsg`: header, binary payload and optional passed descriptor.
/// Dropping a message closes any descriptor not transferred out, with its witness intact.
#[derive(Debug)]
pub struct PeerMessage {
    header: PeerMessageHeader,
    payload: Vec<u8>,
    descriptor: Option<Descriptor<OwnedFd>>,
}

impl PeerMessage {
    /// Takes already separated parts without validating their wire length or message-specific payload.
    /// The descriptor remains owned until taken by a consumer or dropped with this message.
    pub(crate) const fn from_parts(
        header: PeerMessageHeader,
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
    pub fn new(header: PeerMessageHeader, payload: &[u8], descriptor: Option<Descriptor<OwnedFd>>) -> Self {
        Self {
            header,
            payload: payload.to_vec(),
            descriptor,
        }
    }

    /// Copies the wire-header fields without transferring this message's payload or descriptor.
    pub const fn header(&self) -> PeerMessageHeader {
        self.header
    }

    /// Borrows the complete binary body, excluding the wire header and retaining embedded NULs.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Hand the carried descriptor, witness intact, to a consumer that keeps
    /// it. What stays behind is closed when the message is dropped, so exactly
    /// one owner ever closes it.
    pub(crate) fn take_descriptor(&mut self) -> Option<Descriptor<OwnedFd>> {
        self.descriptor
            .take()
    }

    /// Transfers all message parts, keeping any descriptor witness attached to its owned descriptor.
    pub fn into_parts(self) -> (PeerMessageHeader, Vec<u8>, Option<Descriptor<OwnedFd>>) {
        (self.header, self.payload, self.descriptor)
    }

    /// Copies identify bytes up to the first NUL, permitting trailing bytes after that terminator.
    /// Empty payloads or payloads whose final byte is not NUL are invalid client messages.
    pub fn identify_string(&self) -> Result<BString> {
        let payload = self.payload();
        if payload.is_empty() || payload.last() != Some(&0) {
            return Err(IpcError::ClientMessageInvalid.into());
        }
        Ok(BString::from(c_string_bytes(payload)))
    }

    /// Decodes a native-endian identify integer; any payload size other than four bytes is invalid.
    pub fn identify_i32(&self) -> Result<i32> {
        let bytes = self
            .payload()
            .try_into()
            .map_err(|_| Error::from(IpcError::ClientMessageInvalid))?;
        Ok(i32::from_ne_bytes(bytes))
    }

    /// Decodes a native-endian identify integer; any payload size other than eight bytes is invalid.
    pub fn identify_u64(&self) -> Result<u64> {
        let bytes = self
            .payload()
            .try_into()
            .map_err(|_| Error::from(IpcError::ClientMessageInvalid))?;
        Ok(u64::from_ne_bytes(bytes))
    }

    /// Replaces the descriptor parked for identification. The displaced
    /// descriptor is dropped because no owner remains after the last message wins.
    pub fn receive_descriptor(&mut self, slot: &mut Option<Descriptor<OwnedFd>>) -> i32 {
        let received = self.take_descriptor();
        let fd = received
            .as_ref()
            .map_or(-1, |received| received.as_raw_fd());
        *slot = received;
        fd
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream as StdUnixStream;

    use super::{Descriptor, OwnedFd, PeerMessage, PeerMessageHeader};
    use crate::ipc::test_support::peer_message;
    use crate::kernel::error::{Code, IpcError};

    #[test]
    fn raw_identify_strings() {
        let message = peer_message(b"term-\xff\0tail\0".to_vec());

        assert_eq!(
            message
                .identify_string()
                .unwrap(),
            b"term-\xff"
        );
    }

    #[test]
    fn identify_lengths_rejected() {
        for payload in [Vec::new(), b"screen-256color".to_vec()] {
            let error = peer_message(payload)
                .identify_string()
                .unwrap_err();
            assert!(matches!(error.code(), Code::Ipc(IpcError::ClientMessageInvalid)));
        }
        let error = peer_message(vec![0; 3])
            .identify_i32()
            .unwrap_err();
        assert!(matches!(error.code(), Code::Ipc(IpcError::ClientMessageInvalid)));
        let error = peer_message(vec![0; 7])
            .identify_u64()
            .unwrap_err();
        assert!(matches!(error.code(), Code::Ipc(IpcError::ClientMessageInvalid)));
    }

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

    fn header() -> PeerMessageHeader {
        PeerMessageHeader {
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
