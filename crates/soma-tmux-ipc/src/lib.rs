//! The private protocol between a tmux client and server, as stateless rules.
//!
//! Holds what the protocol itself defines: message type numbers, the frame header layout and its length rules,
//! the protocol version rule, and each message's payload layout. It performs no I/O, keeps no connection state and
//! logs nothing; framing across reads, descriptor passing and peer bookkeeping belong to the transport.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod frame;
pub mod message;
pub mod message_type;
pub mod outgoing;
pub mod payload;
