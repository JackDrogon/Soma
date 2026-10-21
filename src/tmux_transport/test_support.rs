use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as StdUnixStream;

use crate::runtime::IoResources;
use crate::tmux_transport::{PeerSender, PeerTarget, Peers};

/// A closed socket peer of the test's own role, for role-state tests that do not perform I/O.
pub(crate) fn closed_sender(peers: &mut Peers, resources: &mut IoResources) -> PeerSender {
    let (stream, _other) = StdUnixStream::pair().unwrap();
    let sender = peers.add_peer_fd(OwnedFd::from(stream), PeerTarget::Client, resources);
    sender.close();
    sender
}
