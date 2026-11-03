//! Soma's Tokio adapters: descriptor streams, signals and the role's current-thread runtime.
//!
//! One role (client or server) runs one turn loop on one thread. The resource table and the generic read/write loop
//! live in `soma-resource`, the phase scheduler in `soma-turn`; this crate supplies what touches Tokio and the OS
//! under them. It names no Soma domain concept (no pane, client or job).
//!
//! # What is here
//!
//! - **Streams** ([`stream`]) — [`PtyStream`], [`FdStream`], [`TtyStream`] and [`PeerSocket`] adapt a descriptor to
//!   the `soma-resource` stream trait over the reactor; [`BlockingFdStream`] serves regular files and memory devices
//!   that the reactor cannot wait on. [`fd::open_stream`] picks one by descriptor class.
//! - **Descriptor opener** ([`fd::ReactorOpener`]) — supplies the role's stream and listener adapters through `Io`.
//! - **Listener** ([`listener`]) — [`ListenerSocket`] registers a listening socket and accepts unregistered,
//!   nonblocking descriptors for their next owner.
//! - **Signals** — [`SignalReceivers`] counts signals in handlers and wakes the loop through one socket;
//!   [`BootstrapSignals`] carries the signal mask across daemon fork.
//! - **Terminal controls** ([`terminal`]) — descriptor-level controls shared by stream adapters and child startup.
//! - **Runtime builder** ([`runtime_startup`]) — the role's current-thread Tokio runtime.
//!
//! [`PtyStream`]: stream::pty_stream::PtyStream
//! [`FdStream`]: stream::fd_stream::FdStream
//! [`TtyStream`]: stream::tty_stream::TtyStream
//! [`PeerSocket`]: stream::peer_socket::PeerSocket
//! [`BlockingFdStream`]: stream::blocking_fd_stream::BlockingFdStream
//! [`ListenerSocket`]: listener::ListenerSocket
//! [`SignalReceivers`]: signal::SignalReceivers
//! [`BootstrapSignals`]: bootstrap_signals::BootstrapSignals

#![warn(missing_docs)]

pub mod bootstrap_signals;
/// Descriptor classification: pollable descriptors go through the reactor, immediate ones (regular files, memory
/// devices) through synchronous I/O.
pub mod fd;
/// Reactor registration for a Unix listener, accepting descriptors without registering them.
pub mod listener;
/// The role's current-thread runtime builder.
pub mod runtime_startup;
pub mod signal;
/// Tokio descriptor stream adapters for the generic resource I/O loop.
pub mod stream;
pub mod terminal;

/// Fixtures for this crate's own tests.
#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixture: a failed setup step fails the test that called it")]
mod test_fixtures;
