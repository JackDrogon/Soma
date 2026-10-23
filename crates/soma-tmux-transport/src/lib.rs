//! Transport of tmux's private client/server imsg protocol: framing across reads, descriptor passing, the role's peer
//! table and send capability, and the listening socket. Message layouts live in `soma-tmux-ipc`; what a frame means,
//! and whom it goes to, is decided by the endpoint that keeps the peer (docs/transport-extraction-design.md).

#![forbid(unsafe_code)]

use soma_runtime as runtime;

mod accepted_connection;
mod accepted_input;
pub(crate) mod codec;
mod encoded_peer_frame;
mod listener;
mod peer_link;
mod peer_message;
mod peer_sender;
mod peers;
mod received_descriptors;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use accepted_connection::AcceptedConnection;
pub(crate) use accepted_connection::PeerCredentials;
pub use accepted_input::{
    AcceptedInput, AcceptedInputReceiver, AcceptedInputSender, accepted_input_channel, run_listener,
};
pub(crate) use codec::{DecodeProgress, EncodeError, PeerMessageCodec};
pub(crate) use encoded_peer_frame::EncodedPeerFrame;
pub use listener::{SOCKET_PATH_CAPACITY, SocketAccess, create_listener};
pub(crate) use peer_link::PeerLink;
pub use peer_link::PeerRead;
pub use peer_message::PeerMessage;
pub use peer_sender::PeerSender;
pub use peers::{AddPeerError, Peer, PeerId, PeerWrite, Peers};
pub(crate) use received_descriptors::ReceivedDescriptors;
