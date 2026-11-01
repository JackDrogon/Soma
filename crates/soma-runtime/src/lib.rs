//! Soma's event and resource runtime, built on a current-thread Tokio runtime.
//!
//! One role (client or server) runs one turn loop on one thread. This crate gives that loop its primitives and
//! nothing else: it names no Soma domain concept (no pane, client, job or terminal) and depends on no Soma crate
//! except the std-only `soma-slots`. Domain owners sit above it and keep their own identities.
//!
//! # What is here
//!
//! - **Resource table** — [`IoResources`] owns descriptors as rooted resources with a [`ResourceLifecycle`]; tasks
//!   are admitted with [`TaskMetadata`] and joined through the role's `JoinSet`; [`FdLease`] and [`QuiescingLease`]
//!   lend a descriptor without moving its ownership. [`IoContext`] borrows the table, the join set and the routes for
//!   one synchronous operation, and [`IoContext::try_spawn_io_task`] is the single admission path.
//! - **Native endpoints** — [`NativeEndpoint`] is a bidirectional descriptor (a PTY, a socketpair) fused into the
//!   role's turn: readiness only queues its identity on an [`EndpointReadyQueue`], and the owner services it in its
//!   turn; [`NativeEndpoint::begin_close_set`] / [`NativeEndpoint::poll_close_set`] close several endpoints behind
//!   one barrier.
//! - **Flow control** ([`flow`]) — bounded write acknowledgements, terminal fences and payload accounting between
//!   transport tasks and their owner; bounded owner channels ([`channel`]).
//! - **Timers and signals** — [`Deadlines`] is one table of timers keyed by an owner and a [`TimerKind`], ordered by
//!   due time and owner-assigned rank, popped in bounded turns; [`SignalReceivers`] counts signals in handlers and
//!   wakes the loop through one socket; [`BootstrapSignals`] carries the signal mask across daemon fork.
//! - **Turn plumbing** — [`TurnClock`], [`pending_work::PendingWork`], [`turn_queue::TurnQueue`],
//!   [`deferred_frees::DeferredFrees`] and the byte [`buffer`].
//!
//! # Features and cfgs
//!
//! - `usdt-probes` — compiles the USDT provider in `trace`; ordinary builds have no probes.
//! - `--cfg soma_internal_resource_probe` — compiles the lifetime witness ledger and the resource `census`
//!   (diagnostics only); ordinary builds get zero-sized twins with the same signatures.
//!
//! [`IoResources`]: io_resources::io_resources::IoResources
//! [`ResourceLifecycle`]: io_resources::lifecycle::ResourceLifecycle
//! [`TaskMetadata`]: io_resources::io_resources::TaskMetadata
//! [`FdLease`]: io_resources::fd_lease::FdLease
//! [`QuiescingLease`]: io_resources::io_resources::QuiescingLease
//! [`IoContext`]: io_context::IoContext
//! [`IoContext::try_spawn_io_task`]: io_context::IoContext::try_spawn_io_task
//! [`NativeEndpoint`]: native_endpoint::native_endpoint::NativeEndpoint
//! [`NativeEndpoint::begin_close_set`]: native_endpoint::native_endpoint::NativeEndpoint::begin_close_set
//! [`NativeEndpoint::poll_close_set`]: native_endpoint::native_endpoint::NativeEndpoint::poll_close_set
//! [`EndpointReadyQueue`]: native_endpoint::endpoint_ready_queue::EndpointReadyQueue
//! [`Deadlines`]: deadlines::Deadlines
//! [`TimerKind`]: deadlines::TimerKind
//! [`SignalReceivers`]: signal::SignalReceivers
//! [`BootstrapSignals`]: bootstrap_signals::BootstrapSignals
//! [`TurnClock`]: turn_clock::TurnClock

#![warn(missing_docs)]

/// Native bidirectional endpoints fused into the role's turn, and their ready queue.
pub mod native_endpoint;

pub mod bootstrap_signals;
pub mod buffer;
/// Native resource accounting for the internal diagnostic probe.
#[cfg(soma_internal_resource_probe)]
pub mod census;
/// Bounded owner channels that report their own slots and queued payload.
pub mod channel;
/// Deadline records keyed by owner and timer kind, popped in due order with owner-assigned ranks.
pub mod deadlines;
/// Safe-point reclamation queue: values freed only at a turn boundary, never inside a callback.
pub mod deferred_frees;
/// Descriptor classification: pollable descriptors go through the reactor, immediate ones (regular files, memory
/// devices) through synchronous I/O.
pub mod fd;
pub mod flow;
/// Resource identities: [`identity::ResourceId`] (slot and generation in the resource table), [`identity::IoEpoch`]
/// (one I/O incarnation of a resource) and physical write offsets.
pub mod identity;
/// The runtime facilities one synchronous operation borrows, and task admission.
pub mod io_context;
/// The resource table and its descriptor leases and lifecycle.
pub mod io_resources;
/// The read bound and terminal causes shared by stream transports and fused endpoints.
pub mod io_terminal;
/// The role's single pending-work fence and waker, shared by every queue that asks for another turn.
pub mod pending_work;
/// The role's current-thread runtime builder.
pub mod runtime_startup;
pub mod signal;
#[cfg(feature = "usdt-probes")]
pub mod trace;
/// Unix seconds sampled once at the start of a server turn.
pub mod turn_clock;
/// A FIFO drained in turn-bounded batches: items pushed during a turn wait for the next one.
pub mod turn_queue;
pub mod witness;

/// Fixtures for this crate's own tests.
#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixture: a failed setup step fails the test that called it")]
mod test_fixtures;
