mod fd_lease;
mod io_resources;
mod lifecycle;
mod rooted;

pub use fd_lease::FdLease;
pub use io_resources::{
    CoreStream, IoResources, IoTaskKind, PollableTaskResource, QuiescingLease, TaskMetadata, TrackTaskError,
    TransportTaskResource, UnregisteredResource,
};
pub use io_resources::{ObserveTaskError, ObservedTaskExit, ResourceOperationError};
pub use lifecycle::ResourceFault;
pub use lifecycle::{QuiesceIntent, QuiesceOutcome, ResourceLifecycle, TaskFailure};
