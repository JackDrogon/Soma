use std::os::fd::{AsRawFd, OwnedFd};

use tokio::net::UnixStream;

use crate::platform::libc_bindings::{getpeereid, gid_t, uid_t};
use crate::runtime::witness::{Descriptor, Payload};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PeerCredentials {
    Known { uid: uid_t, gid: gid_t },
    Unavailable,
}

impl PeerCredentials {
    fn read(stream: &UnixStream) -> Self {
        let mut uid = 0;
        let mut gid = 0;
        // SAFETY: getpeereid only borrows the live stream descriptor and writes
        // the two supplied scalar outputs. Failure preserves the old tmux
        // behavior by recording unavailable credentials rather than rejecting.
        if unsafe { getpeereid(stream.as_raw_fd(), &raw mut uid, &raw mut gid) } == 0 {
            Self::Known { uid, gid }
        } else {
            Self::Unavailable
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

    pub(crate) const fn credentials(&self) -> PeerCredentials {
        self.credentials
    }

    pub(crate) fn into_parts(self) -> (Descriptor<UnixStream>, PeerCredentials) {
        (self.stream, self.credentials)
    }

    pub(crate) const fn from_parts(
        stream: Descriptor<UnixStream>,
        credentials: PeerCredentials,
    ) -> Self {
        Self {
            stream,
            credentials,
        }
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PeerMessageAllocationErrorKind {
    StorageUnavailable,
}

#[derive(Debug)]
pub(crate) struct PeerMessageAllocationError {
    kind: PeerMessageAllocationErrorKind,
    descriptor: Option<Descriptor<OwnedFd>>,
}

impl PeerMessageAllocationError {
    pub(crate) const fn kind(&self) -> PeerMessageAllocationErrorKind {
        self.kind
    }

    /// Hand the descriptor back still counted, so a caller that retries keeps
    /// the same witness rather than restarting the accounting.
    pub(crate) fn into_descriptor(self) -> Option<Descriptor<OwnedFd>> {
        self.descriptor
    }
}

/// A message waiting in a channel has left the peer backlog that used to be
/// walked to it, and is not yet in any owner's hands, so the channel is the one
/// place left that can report its payload. The `SCM_RIGHTS` descriptor it may
/// carry is left out for the same reason as everywhere else: it has a witness
/// of its own.
impl crate::runtime::channel::Queued for PeerMessage {
    fn queued_payload(&self) -> (usize, usize) {
        self.payload_shape()
    }
}

impl PeerMessage {
    /// Report the payload this message carries.
    ///
    /// The `SCM_RIGHTS` descriptor it may also carry is not reported here, and
    /// not because it is unaccounted: it carries its own lifetime witness from
    /// the moment the role acquired it, so the census already counts it
    /// wherever it currently sits -- this queue, an encoded frame, or a
    /// decoded message on its way to a dispatcher. Reporting it again would
    /// count one descriptor twice.
    #[cfg(any(test, soma_internal_resource_probe))]
    pub(crate) fn census(&self, census: &mut crate::runtime::census::ResourceCensus) {
        let (bytes, storage) = self.payload_shape();
        census.add_payload(bytes, storage);
    }

    /// Take a witness for this message's payload, for an owner the census
    /// cannot walk to -- a transport task parking a decoded message the input
    /// route was too full to accept.
    ///
    /// Only one of the two ways of counting a message may be used at a time: a
    /// message a peer backlog can still be walked to reports through `census`,
    /// and a message that has left every such table reports through this.
    pub(crate) fn hold_payload(&self) -> Payload {
        let (bytes, storage) = self.payload_shape();
        Payload::hold(bytes, storage)
    }

    fn payload_shape(&self) -> (usize, usize) {
        (self.payload.len(), self.payload.capacity())
    }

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

    pub(crate) fn try_copy(
        header: PeerMessageHeader,
        payload: &[u8],
        descriptor: Option<Descriptor<OwnedFd>>,
    ) -> Result<Self, PeerMessageAllocationError> {
        Self::try_copy_with(header, payload, descriptor, |bytes, length| {
            bytes.try_reserve_exact(length).map_err(|_| ())
        })
    }

    fn try_copy_with(
        header: PeerMessageHeader,
        payload: &[u8],
        descriptor: Option<Descriptor<OwnedFd>>,
        reserve: impl FnOnce(&mut Vec<u8>, usize) -> Result<(), ()>,
    ) -> Result<Self, PeerMessageAllocationError> {
        let mut bytes = Vec::new();
        if reserve(&mut bytes, payload.len()).is_err() {
            return Err(PeerMessageAllocationError {
                kind: PeerMessageAllocationErrorKind::StorageUnavailable,
                descriptor,
            });
        }
        bytes.extend_from_slice(payload);
        Ok(Self {
            header,
            payload: bytes,
            descriptor,
        })
    }

    pub(crate) const fn header(&self) -> PeerMessageHeader {
        self.header
    }

    pub(crate) fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// The payload as the dispatch consumers see it: still the role's own
    /// bytes, writable in place, so a consumer that has to terminate a string
    /// or reinterpret the frame works on the message instead of casting a
    /// shared borrow back to a mutable pointer.
    pub(crate) fn payload_mut(&mut self) -> &mut [u8] {
        &mut self.payload
    }

    pub(crate) fn descriptor(&self) -> Option<&OwnedFd> {
        self.descriptor.as_deref()
    }

    /// Hand the carried descriptor, witness intact, to a consumer that keeps
    /// it. What stays behind is closed when the message is dropped, so exactly
    /// one owner ever closes it.
    pub(crate) fn take_descriptor(&mut self) -> Option<Descriptor<OwnedFd>> {
        self.descriptor.take()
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

    fn header() -> PeerMessageHeader {
        PeerMessageHeader {
            message_type: 17,
            encoded_len: 20,
            peer_id: 23,
            process_id: 29,
        }
    }

    #[test]
    fn resource_ownership_accepted_connection_keeps_getpeereid_credentials() {
        let runtime = build_current_thread().expect("failed to build test runtime");
        let _entered = runtime.enter();
        let (stream, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
        stream
            .set_nonblocking(true)
            .expect("failed to make socket nonblocking");
        let connection = AcceptedConnection::new(
            UnixStream::from_std(stream).expect("failed to create Tokio stream"),
        );

        assert!(matches!(
            connection.credentials(),
            PeerCredentials::Known { .. }
        ));
    }

    #[test]
    fn resource_ownership_peer_message_groups_header_payload_and_owned_fd() {
        let (descriptor, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
        let descriptor = Some(Descriptor::owned(OwnedFd::from(descriptor)));
        let message = PeerMessage::try_copy(header(), b"data", descriptor)
            .expect("owned message allocation failed");

        assert_eq!(message.header(), header());
        assert_eq!(message.payload(), b"data");
        let (actual_header, payload, descriptor) = message.into_parts();
        assert_eq!(actual_header, header());
        assert_eq!(payload, b"data");
        assert!(descriptor.is_some());
    }

    #[test]
    fn resource_ownership_message_allocation_failure_returns_owned_fd() {
        let (descriptor, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
        let descriptor = Some(Descriptor::owned(OwnedFd::from(descriptor)));
        let error = PeerMessage::try_copy_with(header(), b"data", descriptor, |_, _| Err(()))
            .err()
            .expect("injected allocation failure was ignored");

        assert_eq!(
            error.kind(),
            PeerMessageAllocationErrorKind::StorageUnavailable
        );
        assert!(error.into_descriptor().is_some());
    }
}
