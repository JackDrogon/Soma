mod native_endpoint;

mod bootstrap_signals;
pub mod buffer;
/// Native resource accounting for the internal diagnostic probe.
#[cfg(soma_internal_resource_probe)]
pub mod census;
/// Bounded owner channels that report their own slots and queued payload.
pub mod channel;
pub mod deadline_state;
mod deadlines;
pub mod deferred_frees;
pub mod fd;
pub mod flow;
mod io_context;
mod io_resources;
mod io_terminal;
pub mod pending_work;
/// The internal resource probe; ordinary builds get its empty twin.
pub mod probe;
mod runtime_startup;
mod signal;
#[cfg(feature = "usdt-probes")]
pub mod trace;
mod turn_clock;
pub mod turn_queue;
pub mod witness;

pub use bootstrap_signals::BootstrapSignals;
pub use buffer::BufferLineEnding;
pub use deadlines::{
    DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DeadlineRevision, Deadlines, DueDeadline,
    InputDeadlineOwner, ModeInstance,
};
pub use io_context::IoContext;
pub use io_resources::{
    CoreStream, IoResources, IoTaskKind, ModelLink, PollableTaskResource, QuiesceIntent, QuiesceOutcome,
    ResourceLifecycle, TaskFailure, TaskMetadata, TrackTaskError, TransportTaskResource, TtyRestoreResource,
    UnregisteredResource,
};
pub use io_resources::{FdLease, ResourceFault, ResourceOperationError};
pub use io_terminal::{JOB_READ_QUANTUM, JobTerminalCause, terminal_from_error};
pub use native_endpoint::{
    EndpointCloseError, EndpointEvent, EndpointOwner, EndpointReadyQueue, NativeEndpoint, begin_close_set,
    poll_close_set,
};
pub use runtime_startup::build_current_thread;
pub use signal::RoleSignalReceivers;
pub use turn_clock::TurnClock;

#[cfg(test)]
pub(crate) mod test_support;
