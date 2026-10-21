//! The private protocol between a tmux client and server, as stateless rules.
//!
//! Holds what the protocol itself defines: message type numbers, the frame header layout and its length rules,
//! the protocol version rule, and each message's payload layout. It performs no I/O, keeps no connection state and
//! logs nothing; framing across reads, descriptor passing and peer bookkeeping belong to the transport.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod frame;
pub mod message;
mod message_type;
mod outgoing;
mod payload;

pub use frame::{FrameHeader, IMSG_FD_MARK, MAX_IMSGSIZE, MAX_PAYLOAD_LEN, MalformedLength, WIRE_HEADER_LEN};
pub use message_type::{MessageType, PROTOCOL_VERSION, version_accepted};
pub use outgoing::Outgoing;
pub use payload::PayloadError;
