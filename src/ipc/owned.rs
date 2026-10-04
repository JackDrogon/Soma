use std::os::fd::OwnedFd;

use tokio::net::UnixStream;

use crate::runtime::witness::Descriptor;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PeerCredentials {
    Known {
        uid: u32,
        gid: u32,
    },
    Unavailable,
}

impl PeerCredentials {
    fn read(stream: &UnixStream) -> Self {
        match stream.peer_cred() {
            Ok(credentials) => Self::Known {
                uid: credentials.uid(),
                gid: credentials.gid(),
            },
            Err(_) => Self::Unavailable,
        }
    }
}

/// A connection the listener has accepted and the role now owns.
///
/// The socket carries its own census witnesses, so the accepted descriptor is
/// counted from the moment it exists until it is really closed -- including
/// the window before it reaches the resource table.
#[derive(Debug)]
pub(crate) struct AcceptedConnection {
    stream: Descriptor<UnixStream>,
    credentials: PeerCredentials,
}

impl AcceptedConnection {
    pub(crate) fn new(stream: UnixStream) -> Self {
        let credentials = PeerCredentials::read(&stream);
        Self {
            stream: Descriptor::registered(stream),
            credentials,
        }
    }

    pub(crate) fn into_parts(self) -> (Descriptor<UnixStream>, PeerCredentials) {
        (self.stream, self.credentials)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PeerMessageHeader {
    pub(crate) message_type: u32,
    pub(crate) encoded_len: u32,
    pub(crate) peer_id: u32,
    pub(crate) process_id: u32,
}

#[derive(Debug)]
pub(crate) struct PeerMessage {
    header: PeerMessageHeader,
    payload: Vec<u8>,
    descriptor: Option<Descriptor<OwnedFd>>,
}

impl PeerMessage {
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
    pub(crate) fn new(
        header: PeerMessageHeader,
        payload: &[u8],
        descriptor: Option<Descriptor<OwnedFd>>,
    ) -> Self {
        Self {
            header,
            payload: payload.to_vec(),
            descriptor,
        }
    }

    pub(crate) const fn header(&self) -> PeerMessageHeader {
        self.header
    }

    pub(crate) fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Hand the carried descriptor, witness intact, to a consumer that keeps
    /// it. What stays behind is closed when the message is dropped, so exactly
    /// one owner ever closes it.
    pub(crate) fn take_descriptor(&mut self) -> Option<Descriptor<OwnedFd>> {
        self.descriptor
            .take()
    }

    pub(crate) fn into_parts(self) -> (PeerMessageHeader, Vec<u8>, Option<Descriptor<OwnedFd>>) {
        (self.header, self.payload, self.descriptor)
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream as StdUnixStream;

    use super::*;
    use crate::runtime::build_current_thread;

    mod payload_copy {
        use super::*;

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
    fn resource_ownership_accepted_connection_keeps_peer_credentials() {
        let runtime = build_current_thread().expect("failed to build test runtime");
        let _entered = runtime.enter();
        let (stream, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
        stream
            .set_nonblocking(true)
            .expect("failed to make socket nonblocking");
        let connection =
            AcceptedConnection::new(UnixStream::from_std(stream).expect("failed to create Tokio stream"));

        let (_, credentials) = connection.into_parts();
        assert!(matches!(credentials, PeerCredentials::Known { .. }));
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
