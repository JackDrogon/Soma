//! Transport of tmux's private client/server imsg protocol: framing across reads, descriptor passing, the role's peer
//! table and send capability, and the listening socket. Message layouts live in `soma-tmux-ipc`; what a frame means,
//! and whom it goes to, is decided by the endpoint that keeps the peer (docs/transport-extraction-design.md).

#![forbid(unsafe_code)]

/// Accepted socket ownership and peer credentials before registration in the peer table.
pub mod accepted_connection;
pub(crate) mod imsg_codec;
pub mod listener;
/// The accept loop and its one-connection handoff to the role.
pub mod listener_session;
/// Owned received frames with raw payloads and optional passed descriptors.
pub mod peer_message;
/// Cloneable send capabilities that stage frames without borrowing the peer table.
pub mod peer_sender;
/// Each peer's read loop and the reports it leaves for the role's peer phase.
pub mod peer_session;
pub(crate) mod peer_stage;
/// Role-local peer identities, frame and lifecycle steps, version checks, and deferred retirement.
pub mod peers;
