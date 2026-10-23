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
//! - `test-support` — compiles `test_support`, the fixtures other crates' unit tests use. Only dev-dependencies
//!   enable it, so it never reaches the product binary.

#![warn(missing_docs)]

mod native_endpoint;

mod bootstrap_signals;
pub mod buffer;
/// Native resource accounting for the internal diagnostic probe.
#[cfg(soma_internal_resource_probe)]
pub mod census;
/// Bounded owner channels that report their own slots and queued payload.
pub mod channel;
mod deadlines;
/// Safe-point reclamation queue: values freed only at a turn boundary, never inside a callback.
pub mod deferred_frees;
/// Descriptor classification: pollable descriptors go through the reactor, immediate ones (regular files, memory
/// devices) through synchronous I/O.
pub mod fd;
pub mod flow;
/// Resource identities: [`identity::ResourceId`] (slot and generation in the resource table), [`identity::IoEpoch`]
/// (one I/O incarnation of a resource) and physical write offsets.
pub mod identity;
mod io_context;
mod io_resources;
mod io_terminal;
/// The role's single pending-work fence and waker, shared by every queue that asks for another turn.
pub mod pending_work;
mod runtime_startup;
mod signal;
#[cfg(feature = "usdt-probes")]
pub mod trace;
mod turn_clock;
/// A FIFO drained in turn-bounded batches: items pushed during a turn wait for the next one.
pub mod turn_queue;
pub mod witness;

pub use bootstrap_signals::BootstrapSignals;
pub use buffer::BufferLineEnding;
pub use deadlines::{DeadlineDispatchOrder, DeadlineRevision, Deadlines, DueDeadline, TimerKind};
pub use io_context::IoContext;
pub use io_resources::{
    CoreStream, IoResources, IoTaskKind, PollableTaskResource, QuiesceIntent, QuiesceOutcome, QuiescingLease,
    ResourceLifecycle, TaskFailure, TaskMetadata, TrackTaskError, TransportTaskResource, UnregisteredResource,
};
pub use io_resources::{FdLease, ObserveTaskError, ObservedTaskExit, ResourceFault, ResourceOperationError};
pub use io_terminal::{READ_QUANTUM, StreamTerminalCause};
pub use native_endpoint::{EndpointCloseError, EndpointEvent, EndpointReadyQueue, NativeEndpoint};
pub use runtime_startup::build_current_thread;
pub use signal::SignalReceivers;
pub use turn_clock::TurnClock;

/// Fixtures for this crate's tests and other crates' unit tests through `test-support`; absent from ordinary builds.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
