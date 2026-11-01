/// Resource admission and retirement state, not a statement that all OS resources are gone.
/// Quiescing retains its intent while joins, data fences, and outstanding borrowers are checked;
/// suspended resources keep their root and faulted ones require explicit cleanup.
///
/// # Examples
///
/// ```
/// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
/// use soma_runtime::io_resources::lifecycle::{QuiesceIntent, ResourceLifecycle};
///
/// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// let mut resources = IoResources::default();
/// let resource = resources
///     .try_register(UnregisteredResource::fd(socket.into()))
///     .unwrap();
/// assert_eq!(
///     resources
///         .lifecycle(resource)
///         .unwrap(),
///     ResourceLifecycle::Active
/// );
/// resources
///     .begin_quiesce(resource, QuiesceIntent::Close)
///     .unwrap();
/// assert_eq!(
///     resources
///         .lifecycle(resource)
///         .unwrap(),
///     ResourceLifecycle::Quiescing(QuiesceIntent::Close),
/// );
/// resources
///     .finish_quiesce(resource)
///     .unwrap();
/// assert_eq!(
///     resources
///         .lifecycle(resource)
///         .unwrap(),
///     ResourceLifecycle::Closed
/// );
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceLifecycle {
    /// Normal task and lease admission is open for the resource's current I/O epoch.
    Active,
    /// Normal admission has stopped while the attached suspend or close intent waits on retirement barriers.
    Quiescing(QuiesceIntent),
    /// The root is retained without active admission and can resume under a fresh I/O epoch.
    Suspended,
    /// The table has retired the resource identity and no longer owns its root.
    Closed,
    /// An invariant or task failure stopped normal use; the retained root requires explicit cleanup.
    Faulted(ResourceFault),
}

/// Requested outcome after task/data barriers and borrowed roots have been released.
/// Suspend retains the descriptor for a new epoch; close removes and drops the root.
///
/// # Examples
///
/// ```
/// use soma_runtime::io_resources::io_resources::IoResources;
/// use soma_runtime::io_resources::lifecycle::QuiesceIntent;
/// use soma_runtime::io_resources::lifecycle::ResourceLifecycle;
/// use soma_runtime::io_resources::io_resources::UnregisteredResource;
///
/// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
/// let previous = resources.source(resource).unwrap();
/// resources.begin_quiesce(resource, QuiesceIntent::Suspend).unwrap();
/// assert_eq!(
///     resources.lifecycle(resource).unwrap(),
///     ResourceLifecycle::Quiescing(QuiesceIntent::Suspend),
/// );
/// resources.finish_quiesce(resource).unwrap();
/// let resumed = resources.resume(resource).unwrap();
/// assert_eq!(resumed.resource(), previous.resource());
/// assert_eq!(resumed.epoch().get(), previous.epoch().get() + 1);
/// assert_eq!(resources.lifecycle(resource).unwrap(), ResourceLifecycle::Active);
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QuiesceIntent {
    /// Retain the descriptor after retirement barriers clear, allowing a later resume with a new epoch.
    Suspend,
    /// Remove the table entry and drop its descriptor root after retirement barriers clear.
    Close,
}

/// Completed retirement intent: either a retained suspended root or a removed, dropped root.
///
/// # Examples
///
/// ```
/// use soma_runtime::io_resources::io_resources::IoResources;
/// use soma_runtime::io_resources::lifecycle::QuiesceIntent;
/// use soma_runtime::io_resources::lifecycle::QuiesceOutcome;
/// use soma_runtime::io_resources::io_resources::ResourceOperationError;
/// use soma_runtime::io_resources::io_resources::UnregisteredResource;
///
/// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
/// resources.begin_quiesce(resource, QuiesceIntent::Suspend).unwrap();
/// assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Suspended)));
/// assert!(resources.descriptor(resource).is_ok());
/// resources.begin_quiesce(resource, QuiesceIntent::Close).unwrap();
/// assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Closed)));
/// assert!(matches!(resources.descriptor(resource), Err(ResourceOperationError::MissingResource)));
/// ```
pub enum QuiesceOutcome {
    /// Retirement barriers cleared and the root remains owned in the suspended state.
    Suspended,
    /// Retirement barriers cleared and the uniquely owned descriptor root was removed and dropped.
    Closed,
}

/// Terminal resource fault recorded for explicit cleanup rather than transparent task restart.
/// Recording a fault does not itself close the descriptor or settle tracked joins.
///
/// # Examples
///
/// Retiring a still-borrowed root faults the resource instead of closing the descriptor:
///
/// ```
/// use soma_runtime::io_resources::io_resources::IoResources;
/// use soma_runtime::io_resources::lifecycle::QuiesceIntent;
/// use soma_runtime::io_resources::lifecycle::ResourceFault;
/// use soma_runtime::io_resources::lifecycle::ResourceLifecycle;
/// use soma_runtime::io_resources::io_resources::ResourceOperationError;
/// use soma_runtime::io_resources::io_resources::UnregisteredResource;
///
/// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
/// resources.begin_quiesce(resource, QuiesceIntent::Close).unwrap();
/// let lease = resources.try_lease_quiescing(resource).unwrap();
/// assert!(matches!(
///     resources.finish_quiesce(resource),
///     Err(ResourceOperationError::InvariantOutstandingLease),
/// ));
/// assert_eq!(
///     resources.lifecycle(resource).unwrap(),
///     ResourceLifecycle::Faulted(ResourceFault::OutstandingLease),
/// );
/// drop(lease);
/// assert!(resources.descriptor(resource).is_ok());
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceFault {
    /// A root was still borrowed when retirement expected unique ownership after its task/data barriers.
    OutstandingLease,
    /// A supervised task failed to join successfully; the attached classification identifies why.
    TaskFailed(TaskFailure),
    /// Task identity, write acknowledgement ordering, or terminal fence validation failed.
    ProtocolViolation,
}

/// Driver classification of a failed Tokio join, separate from a task's returned I/O cause.
///
/// # Examples
///
/// A cancelled task's observed join records its failure on the retained resource:
///
/// ```
/// use soma_runtime::flow::core_flow_state::IoTaskExit;
/// use soma_runtime::io_context::IoContext;
/// use soma_runtime::io_resources::io_resources::IoResources;
/// use soma_runtime::io_resources::io_resources::IoTaskKind;
/// use soma_runtime::io_resources::lifecycle::ResourceFault;
/// use soma_runtime::io_resources::lifecycle::ResourceLifecycle;
/// use soma_runtime::io_resources::lifecycle::TaskFailure;
/// use soma_runtime::io_resources::io_resources::TaskMetadata;
/// use soma_runtime::io_resources::io_resources::UnregisteredResource;
/// # use tokio::task::{JoinSet, LocalSet};
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # runtime.block_on(LocalSet::new().run_until(async {
/// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
/// # let source = resources.source(resource).unwrap();
/// # let mut tasks = JoinSet::new();
/// let metadata = TaskMetadata::new(source, IoTaskKind::Pollable);
/// let handle = IoContext::try_spawn_io_task(
///     &mut resources, &mut tasks, metadata, std::future::pending::<IoTaskExit>(),
/// ).unwrap_or_else(|_| panic!("task admission rejected"));
/// handle.abort();
/// let Err(error) = tasks.join_next_with_id().await.unwrap() else {
///     panic!("cancelled task returned an exit");
/// };
/// assert!(error.is_cancelled());
/// resources.observe_task_failure(error.id(), TaskFailure::Cancelled).unwrap();
/// assert_eq!(
///     resources.lifecycle(resource).unwrap(),
///     ResourceLifecycle::Faulted(ResourceFault::TaskFailed(TaskFailure::Cancelled)),
/// );
/// assert!(resources.descriptor(resource).is_ok());
/// # }));
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskFailure {
    /// Tokio reported cancellation before the task returned its normal exit value.
    Cancelled,
    /// Tokio reported that the task unwound with a panic instead of returning an exit value.
    Panicked,
    /// The join failed without being classified as cancellation or panic.
    JoinError,
}
