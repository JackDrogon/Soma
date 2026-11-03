//! Soma's Tokio adapters: descriptor streams, signals and the role's current-thread runtime.
//!
//! One role (client or server) runs one turn loop on one thread. The resource table and the generic read/write loop
//! live in `soma-resource`, the phase scheduler in `soma-turn`; this crate supplies what touches Tokio and the OS
//! under them. It names no Soma domain concept (no pane, client, job or terminal).
//!
//! # What is here
//!
//! - **Streams** ([`stream`]) — [`PtyStream`], [`FdStream`], [`TtyStream`] and [`PeerSocket`] adapt a descriptor to
//!   the `soma-resource` stream trait over the reactor; [`BlockingFdStream`] serves regular files and memory devices
//!   that the reactor cannot wait on. [`fd::open_stream`] picks one by descriptor class.
//! - **Signals** — [`SignalReceivers`] counts signals in handlers and wakes the loop through one socket;
//!   [`BootstrapSignals`] carries the signal mask across daemon fork.
//! - **Bytes** — the byte [`buffer`] with end-of-line splitting.
//!
//! # Features and cfgs
//!
//! - `usdt-probes` — compiles the USDT provider in `trace`; ordinary builds have no probes.
//! - `--cfg soma_internal_resource_probe` — compiles the lifetime witness ledger and the resource `census`
//!   (diagnostics only); ordinary builds get zero-sized twins with the same signatures.
//!
//! [`PtyStream`]: stream::pty_stream::PtyStream
//! [`FdStream`]: stream::fd_stream::FdStream
//! [`TtyStream`]: stream::tty_stream::TtyStream
//! [`PeerSocket`]: stream::peer_socket::PeerSocket
//! [`BlockingFdStream`]: stream::blocking_fd_stream::BlockingFdStream
//! [`SignalReceivers`]: signal::SignalReceivers
//! [`BootstrapSignals`]: bootstrap_signals::BootstrapSignals

#![warn(missing_docs)]

pub mod bootstrap_signals;
pub mod buffer;
/// Native resource accounting for the internal diagnostic probe.
#[cfg(soma_internal_resource_probe)]
pub mod census;
/// Descriptor classification: pollable descriptors go through the reactor, immediate ones (regular files, memory
/// devices) through synchronous I/O.
pub mod fd;
/// The role's current-thread runtime builder.
pub mod runtime_startup;
pub mod signal;
/// Tokio descriptor stream adapters for the generic resource I/O loop.
pub mod stream;
#[cfg(feature = "usdt-probes")]
pub mod trace;
pub mod witness;

/// Fixtures for this crate's own tests.
#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixture: a failed setup step fails the test that called it")]
mod test_fixtures;
