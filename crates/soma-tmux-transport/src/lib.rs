//! Transport of tmux's private client/server imsg protocol: framing across reads, descriptor passing, the role's peer
//! table and send capability, and the listening socket. Message layouts live in `soma-tmux-ipc`; what a frame means,
//! and whom it goes to, is decided by the endpoint that keeps the peer (docs/transport-extraction-design.md).

#![forbid(unsafe_code)]

/// Accepted socket ownership and peer credentials before registration in the peer table.
pub mod accepted_connection;
/// Bounded listener-to-role connection handoff and the cancellable accept task.
pub mod accepted_input;
pub(crate) mod codec;
pub(crate) mod encoded_peer_frame;
pub mod listener;
/// Nonblocking socket reads and writes with imsg framing and descriptor transfer.
pub mod peer_link;
/// Owned received frames with raw payloads and optional passed descriptors.
pub mod peer_message;
/// Cloneable send capabilities that enqueue frames without borrowing the peer table.
pub mod peer_sender;
/// Role-local peer identities, I/O steps, version checks, and deferred retirement.
pub mod peers;
pub(crate) mod received_descriptors;
