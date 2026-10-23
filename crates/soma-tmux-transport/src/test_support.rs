//! Fixtures for unit tests here and in the endpoint contexts (`test-support` feature; ordinary builds never compile
//! them). They open only the seams those tests need: a received frame built from parts, and a raw-type send.

use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as StdUnixStream;

use soma_tmux_ipc::{FrameHeader, MessageType};

use crate::runtime::IoResources;
use crate::runtime::witness::Descriptor;
use crate::{PeerMessage, PeerSender, Peers};

/// A closed socket peer of the test's own role, for role-state tests that do not perform I/O.
pub fn closed_sender(peers: &mut Peers, resources: &mut IoResources) -> PeerSender {
    let (stream, _other) = StdUnixStream::pair().unwrap();
    let sender = peers
        .add_peer_fd(OwnedFd::from(stream), resources)
        .unwrap();
    sender.close();
    sender
}

/// A frame as a dispatch receives it, built from parts without checking its length or payload layout.
pub fn received_message(
    header: FrameHeader,
    payload: &[u8],
    descriptor: Option<Descriptor<OwnedFd>>,
) -> PeerMessage {
    PeerMessage::new(header, payload, descriptor)
}

/// Queues a frame of any type with an arbitrary payload, bypassing the message catalogue, for tests that feed a peer
/// frames production never sends. Fails as [`PeerSender::send`] does.
pub fn send_raw(sender: &PeerSender, message_type: MessageType, payload: &[u8]) -> Result<(), Option<OwnedFd>> {
    sender.send_payload(message_type, payload, None)
}
