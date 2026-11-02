use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::rc::Rc;

use soma_slots::slot_map::SlotMap;
use tokio::io::unix::AsyncFd;
use tokio::net::{UnixListener, UnixStream};
use tokio::task;

use super::fd_lease::FdLease;
use super::lifecycle::{QuiesceIntent, QuiesceOutcome, ResourceLifecycle, TaskFailure};
use super::rooted::Rooted;
use crate::fd::FdClass;
use crate::flow::core_flow_state::{CoreFlowState, ExitObservation, FlowProtocolError, IoTaskExit};
use crate::flow::transport_progress::TransportProgress;
use crate::flow::write_protocol::{DataFact, ResourceEpoch};
use crate::identity::{IoEpoch, ResourceId};
use crate::io_resources::lifecycle::ResourceFault;
use crate::witness::descriptor::Descriptor;
use crate::witness::join_debt::JoinDebt;
use crate::witness::lifetime::{Lifetime, Tracked};

/// Tokio task identity used to match a driver's join result to resource metadata.
/// Copying the identity neither owns the task nor fulfils its join obligation.
pub(crate) type TaskId = task::Id;

/// Supervised task role, used to validate resource kind and lifecycle before spawning.
/// Quiesce tasks run while quiescing and are accounted separately from active transport progress.
///
/// # Examples
///
/// ```
/// use soma_runtime::io_resources::io_resources::{
///     IoResources, IoTaskKind, TaskMetadata, UnregisteredResource,
/// };
///
/// let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// let mut resources = IoResources::default();
/// let resource = resources
///     .try_register(UnregisteredResource::fd(socket.into()))
///     .unwrap();
/// let source = resources
///     .source(resource)
///     .unwrap();
/// let metadata = TaskMetadata::new(source, IoTaskKind::Pollable);
/// assert_eq!(metadata.kind(), IoTaskKind::Pollable);
/// assert_ne!(metadata.kind(), IoTaskKind::QuiesceTask);
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IoTaskKind {
    /// Active connected-socket I/O, admitted only against a native stream root.
    Transport,
    /// Active connection acceptance, admitted only against a native listener root.
    ListenerAccept,
    /// Active readiness-driven I/O on a raw pollable descriptor root.
    Pollable,
    /// Active chunked output on a pollable root; a failed join requests close instead of faulting the root.
    ChunkedWriter,
    /// Cleanup on a quiescing pollable root; its exit bypasses the active transport's write fence.
    QuiesceTask,
}

/// Task admission rejection for a missing/stale resource, incompatible task role, or occupied epoch.
///
/// # Examples
///
/// An incompatible role is rejected before the future can be spawned:
///
/// ```
/// use soma_runtime::flow::core_flow_state::IoTaskExit;
/// use soma_runtime::io_context::IoContext;
/// use soma_runtime::io_resources::io_resources::{
///     IoResources, IoTaskKind, TaskMetadata, TrackTaskError, UnregisteredResource,
/// };
/// use tokio::task::JoinSet;
///
/// let mut resources = IoResources::default();
/// let file = std::fs::File::open("/dev/null").unwrap();
/// let resource = resources
///     .try_register(UnregisteredResource::fd(file.into()))
///     .unwrap();
/// let metadata = TaskMetadata::new(
///     resources
///         .source(resource)
///         .unwrap(),
///     IoTaskKind::Transport,
/// );
/// let mut tasks = JoinSet::new();
/// let result = IoContext::try_spawn_io_task(
///     &mut resources,
///     &mut tasks,
///     metadata,
///     std::future::pending::<IoTaskExit>(),
/// );
/// assert!(matches!(result, Err(TrackTaskError::Resource)));
/// assert!(tasks.is_empty());
/// assert_eq!(resources.tracked_task_count(), 0);
/// ```
pub enum TrackTaskError {
    /// The resource is absent, stale, incompatible with the task, or already has a task in this epoch.
    Resource,
}

/// Join observation failure: unknown task identity or a current task's invalid exit protocol.
/// A known task's join debt is settled before its returned source and fence are validated.
///
/// # Examples
///
/// Joining a task that was never admitted does not create a resource-table obligation:
///
/// ```
/// use soma_runtime::io_resources::io_resources::{IoResources, ObserveTaskError};
/// use soma_runtime::io_resources::lifecycle::TaskFailure;
/// use tokio::task::JoinSet;
///
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # runtime.block_on(async {
/// let mut tasks = JoinSet::new();
/// let task = tasks
///     .spawn(async {})
///     .id();
/// tasks
///     .join_next()
///     .await
///     .unwrap()
///     .unwrap();
/// let mut resources = IoResources::default();
/// assert!(matches!(
///     resources.observe_task_failure(task, TaskFailure::Cancelled),
///     Err(ObserveTaskError::UnknownTask)
/// ));
/// assert_eq!(resources.tracked_task_count(), 0);
/// # });
/// ```
#[derive(Debug)]
pub enum ObserveTaskError {
    /// No tracked join obligation matches the supplied Tokio task identity.
    UnknownTask,
    /// The task's returned resource incarnation differs from the metadata recorded at admission.
    MismatchedExit,
    /// A current task returned an invalid or duplicate write fence, faulting its resource.
    ProtocolViolation,
}

/// Whether an observed join still targets a live current epoch; neither outcome promises a drained fence.
///
/// # Examples
///
/// ```
/// use soma_runtime::flow::core_flow_state::IoTaskExit;
/// use soma_runtime::flow::data_entry_receiver::data_entry;
/// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
/// use soma_runtime::flow::write_protocol::TerminalCause;
/// use soma_runtime::io_context::IoContext;
/// use soma_runtime::io_resources::io_resources::{
///     IoResources, IoTaskKind, ObservedTaskExit, TaskMetadata, UnregisteredResource,
/// };
/// use tokio::task::{JoinSet, LocalSet};
///
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # runtime.block_on(LocalSet::new().run_until(async {
/// # let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::stream(socket)).unwrap();
/// let source = resources
///     .source(resource)
///     .unwrap();
/// let metadata = TaskMetadata::new(source, IoTaskKind::Transport);
/// # let (sender, _receiver) = data_entry();
/// # let producer = ResourceFlowProducer::new(source, sender);
/// # let exit = IoTaskExit::new(source, producer.write_fence(TerminalCause::Drained));
/// let mut tasks = JoinSet::new();
/// let admitted =
///     IoContext::try_spawn_io_task(&mut resources, &mut tasks, metadata, async move { exit });
/// assert!(admitted.is_ok());
/// let (task, exit) = tasks
///     .join_next_with_id()
///     .await
///     .unwrap()
///     .unwrap();
/// assert!(matches!(resources.observe_task_exit(task, exit), Ok(ObservedTaskExit::Current)));
/// assert_eq!(resources.tracked_task_count(), 0);
/// # }));
/// ```
pub enum ObservedTaskExit {
    /// The joined task belongs to the resource's current epoch; queued write facts may still remain.
    Current,
    /// The joined task's resource was removed or advanced to another epoch, so current state is unchanged.
    Stale,
}

/// Resource epoch and purpose attached to a supervised task's join identity.
/// This routes exits without owning a lease, fd, task future, or join handle.
///
/// # Examples
///
/// ```
/// use soma_runtime::io_resources::io_resources::IoResources;
/// use soma_runtime::io_resources::io_resources::IoTaskKind;
/// use soma_runtime::io_resources::io_resources::TaskMetadata;
/// use soma_runtime::io_resources::io_resources::UnregisteredResource;
///
/// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
/// let source = resources.source(resource).unwrap();
/// let metadata = TaskMetadata::new(source, IoTaskKind::Pollable);
/// assert_eq!(metadata.source(), source);
/// assert_eq!(metadata.kind(), IoTaskKind::Pollable);
/// assert_eq!(resources.tracked_task_count(), 0);
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskMetadata {
    source: ResourceEpoch,
    kind: IoTaskKind,
}

impl TaskMetadata {
    /// Label a task for admission and exit observation; compatibility is checked by the resource table.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::io_resources::IoTaskKind;
    /// use soma_runtime::io_resources::io_resources::TaskMetadata;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    ///
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// let source = resources.source(resource).unwrap();
    /// let metadata = TaskMetadata::new(source, IoTaskKind::QuiesceTask);
    /// assert_eq!(metadata.source(), source);
    /// assert_eq!(metadata.kind(), IoTaskKind::QuiesceTask);
    /// ```
    pub const fn new(source: ResourceEpoch, kind: IoTaskKind) -> Self {
        Self {
            source,
            kind,
        }
    }

    /// Resource incarnation to route this task's join result to; retaining it does not pin the root.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::io_resources::IoTaskKind;
    /// use soma_runtime::io_resources::io_resources::TaskMetadata;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    ///
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// let metadata = TaskMetadata::new(resources.source(resource).unwrap(), IoTaskKind::Pollable);
    /// assert_eq!(metadata.source().resource(), resource);
    /// assert_eq!(metadata.source().epoch().get(), 1);
    /// ```
    pub const fn source(self) -> ResourceEpoch {
        self.source
    }

    /// Supervised task purpose, used to distinguish active transport exits from quiesce tasks.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::io_resources::IoTaskKind;
    /// use soma_runtime::io_resources::io_resources::TaskMetadata;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    ///
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// # let source = resources.source(resource).unwrap();
    /// let active = TaskMetadata::new(source, IoTaskKind::ChunkedWriter);
    /// let cleanup = TaskMetadata::new(source, IoTaskKind::QuiesceTask);
    /// assert_eq!(active.kind(), IoTaskKind::ChunkedWriter);
    /// assert_eq!(cleanup.kind(), IoTaskKind::QuiesceTask);
    /// ```
    pub const fn kind(self) -> IoTaskKind {
        self.kind
    }
}

/// Resource operation failure, including lifecycle, kind, registration, and retirement barriers.
/// A pending barrier leaves the root retained; an outstanding borrower is an invariant failure,
/// not permission to duplicate the descriptor as a fallback.
///
/// # Examples
///
/// ```
/// use soma_runtime::io_resources::io_resources::{
///     IoResources, ResourceOperationError, UnregisteredResource,
/// };
/// use soma_runtime::io_resources::lifecycle::ResourceLifecycle;
///
/// let mut resources = IoResources::default();
/// let file = std::fs::File::open("/dev/null").unwrap();
/// let resource = resources
///     .try_register(UnregisteredResource::fd(file.into()))
///     .unwrap();
/// assert!(matches!(
///     resources.try_lease_transport(resource),
///     Err(ResourceOperationError::WrongResourceKind)
/// ));
/// assert_eq!(
///     resources
///         .lifecycle(resource)
///         .unwrap(),
///     ResourceLifecycle::Active
/// );
/// ```
#[derive(Debug)]
pub enum ResourceOperationError {
    /// The generational key or descriptor root required by this operation is no longer present.
    MissingResource,
    /// The root's descriptor representation cannot support the requested operation or lease.
    WrongResourceKind,
    /// The resource's current admission or retirement state does not permit this operation.
    InvalidLifecycle,
    /// Another handle already pins the root that this operation needs to borrow exclusively.
    ResourceBusy,
    /// Retirement must wait for a tracked join or consumption of an observed terminal write fence.
    TaskBarrierPending,
    /// Resuming would overflow the I/O incarnation counter, so the suspended root remains unchanged.
    EpochExhausted,
    /// Creating the raw descriptor's reactor registration failed; the table retains its root.
    Registration,
    /// Retirement found a root still borrowed after its task and data barriers had cleared.
    InvariantOutstandingLease,
}

/// Rejected descriptor classification that retains ownership for caller-directed cleanup or retry.
/// The underlying classification error is not stored in this result.
///
/// # Examples
///
/// Handle the error through the registration result without naming its type. This valid descriptor
/// exercises successful admission; the recovery closure is used only if classification fails.
///
/// ```
/// use std::os::fd::AsRawFd;
///
/// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
///
/// let file = std::fs::File::open("/dev/null").unwrap();
/// let original = file.as_raw_fd();
/// let mut resources = IoResources::default();
/// let admission = resources
///     .try_register(UnregisteredResource::fd(file.into()))
///     .map_err(|error| error.into_resource());
/// let resource = admission.unwrap();
/// assert_eq!(
///     resources
///         .descriptor(resource)
///         .unwrap()
///         .as_raw_fd(),
///     original
/// );
/// ```
#[derive(Debug)]
pub enum ResourceRegistrationError {
    /// The descriptor could not be classified; it is handed back still open.
    Classification {
        /// The rejected descriptor.
        resource: Descriptor<OwnedFd>,
    },
}

impl ResourceRegistrationError {
    /// Recover the still-owned descriptor from rejected admission without closing it.
    ///
    /// # Examples
    ///
    /// This valid descriptor takes the success branch; a classification failure can return the
    /// original owned descriptor through the same public registration API.
    ///
    /// ```
    /// use std::os::fd::AsRawFd;
    ///
    /// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    ///
    /// let file = std::fs::File::open("/dev/null").unwrap();
    /// let original = file.as_raw_fd();
    /// let mut resources = IoResources::default();
    /// match resources.try_register(UnregisteredResource::fd(file.into())) {
    ///     Ok(resource) => assert_eq!(
    ///         resources
    ///             .descriptor(resource)
    ///             .unwrap()
    ///             .as_raw_fd(),
    ///         original
    ///     ),
    ///     Err(error) => {
    ///         let UnregisteredResource::Fd(descriptor) = error.into_resource() else {
    ///             panic!("raw descriptor rejection returned another resource kind");
    ///         };
    ///         assert_eq!(descriptor.as_raw_fd(), original);
    ///     }
    /// }
    /// ```
    pub fn into_resource(self) -> UnregisteredResource {
        match self {
            Self::Classification {
                resource,
                ..
            } => UnregisteredResource::Fd(resource),
        }
    }
}

/// A descriptor the role owns but has not admitted to its resource table yet.
///
/// Each variant carries the census witness for its descriptor, so the count
/// follows the descriptor through registration, a rejected admission that
/// hands it back, and eventual close.
///
/// # Examples
///
/// ```
/// use std::os::fd::AsRawFd;
///
/// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
/// use soma_runtime::io_resources::lifecycle::ResourceLifecycle;
///
/// let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// let original = socket.as_raw_fd();
/// let unregistered = UnregisteredResource::fd(socket.into());
/// let mut resources = IoResources::default();
/// let resource = resources
///     .try_register(unregistered)
///     .unwrap();
/// assert_eq!(
///     resources
///         .descriptor(resource)
///         .unwrap()
///         .as_raw_fd(),
///     original
/// );
/// assert_eq!(
///     resources
///         .lifecycle(resource)
///         .unwrap(),
///     ResourceLifecycle::Active
/// );
/// ```
#[derive(Debug)]
pub enum UnregisteredResource {
    /// An owned connected Unix socket whose descriptor witness includes its existing Tokio registration.
    Stream(Descriptor<UnixStream>),
    /// An owned Unix listener whose descriptor witness includes its existing Tokio registration.
    Listener(Descriptor<UnixListener>),
    /// An owned raw descriptor awaiting classification, with no reactor registration yet.
    Fd(Descriptor<OwnedFd>),
}

impl UnregisteredResource {
    /// A connected socket the role now owns. Tokio registers it with the
    /// reactor as it is built and keeps it registered for its whole life, so
    /// the registration is witnessed together with the descriptor.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::os::fd::AsRawFd;
    ///
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
    /// let original = socket.as_raw_fd();
    /// let UnregisteredResource::Stream(descriptor) = UnregisteredResource::stream(socket) else {
    ///     panic!("expected a native stream");
    /// };
    /// assert_eq!(descriptor.as_raw_fd(), original);
    /// ```
    pub fn stream(stream: UnixStream) -> Self {
        Self::Stream(Descriptor::registered(stream))
    }

    /// Take ownership of a listener whose Tokio registration already lives with the descriptor.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::os::fd::AsRawFd;
    ///
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// # use std::os::linux::net::SocketAddrExt;
    /// # use std::os::unix::net::{SocketAddr, UnixListener};
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// # let name = format!("runtime-doc-unregistered-listener-{}", std::process::id());
    /// # let address = SocketAddr::from_abstract_name(name).unwrap();
    /// # let listener = UnixListener::bind_addr(&address).unwrap();
    /// # listener.set_nonblocking(true).unwrap();
    /// # let listener = tokio::net::UnixListener::from_std(listener).unwrap();
    /// let original = listener.as_raw_fd();
    /// let UnregisteredResource::Listener(descriptor) = UnregisteredResource::listener(listener)
    /// else {
    ///     panic!("expected a native listener");
    /// };
    /// assert_eq!(descriptor.as_raw_fd(), original);
    /// ```
    pub fn listener(listener: UnixListener) -> Self {
        Self::Listener(Descriptor::registered(listener))
    }

    /// A raw descriptor, which registers only when a task builds an `AsyncFd`
    /// over it -- and never at all when it is an immediate descriptor.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::os::fd::AsRawFd;
    ///
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    ///
    /// let file = std::fs::File::open("/dev/null").unwrap();
    /// let original = file.as_raw_fd();
    /// let UnregisteredResource::Fd(descriptor) = UnregisteredResource::fd(file.into()) else {
    ///     panic!("expected a raw descriptor");
    /// };
    /// assert_eq!(descriptor.as_raw_fd(), original);
    /// ```
    pub fn fd(descriptor: OwnedFd) -> Self {
        Self::Fd(Descriptor::owned(descriptor))
    }
}

/// A stream root the role core polls itself. It carries no witness of its own:
/// it is no lease, and a Tokio stream registered with the reactor when it was
/// built, which the root's descriptor already witnesses -- another
/// registration here would count that one registration twice.
///
/// # Examples
///
/// ```
/// use soma_runtime::io_resources::io_resources::{
///     IoResources, ResourceOperationError, UnregisteredResource,
/// };
///
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # let _context = runtime.enter();
/// # let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::stream(socket)).unwrap();
/// let core_stream = resources
///     .try_borrow_stream(resource)
///     .unwrap();
/// assert!(matches!(
///     resources.try_lease_transport(resource),
///     Err(ResourceOperationError::ResourceBusy)
/// ));
/// drop(core_stream);
/// assert!(
///     resources
///         .try_lease_transport(resource)
///         .is_ok()
/// );
/// ```
pub struct CoreStream(Rc<Rooted<UnixStream>>);

impl CoreStream {
    /// Borrows the root's registered stream without duplicating its descriptor or creating a task lease.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::os::fd::AsRawFd;
    ///
    /// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// # let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::stream(socket)).unwrap();
    /// let original = resources
    ///     .descriptor(resource)
    ///     .unwrap()
    ///     .as_raw_fd();
    /// let core_stream = resources
    ///     .try_borrow_stream(resource)
    ///     .unwrap();
    /// assert_eq!(
    ///     core_stream
    ///         .get()
    ///         .as_raw_fd(),
    ///     original
    /// );
    /// assert_eq!(resources.tracked_task_count(), 0);
    /// ```
    pub fn get(&self) -> &UnixStream {
        self.0
            .get()
    }
}

/// Owner of one raw-fd reactor registration and its non-cloneable root borrower.
/// Used by tasks and fused-core endpoints alike; dropping it deregisters readiness and releases
/// the borrow, while the resource table may continue to own the descriptor.
///
/// # Examples
///
/// ```
/// use soma_runtime::io_resources::io_resources::IoResources;
/// use soma_runtime::io_resources::io_resources::ResourceOperationError;
/// use soma_runtime::io_resources::io_resources::UnregisteredResource;
///
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # let _context = runtime.enter();
/// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # socket.set_nonblocking(true).unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
/// let pollable = resources.try_lease_pollable(resource).unwrap();
/// assert!(matches!(resources.try_lease_pollable(resource), Err(ResourceOperationError::ResourceBusy)));
/// drop(pollable);
/// assert!(resources.try_lease_pollable(resource).is_ok());
/// ```
pub struct PollableTaskResource {
    registration: AsyncFd<FdLease>,
    /// The `AsyncFd` above *is* the reactor registration, so this witnesses it
    /// for exactly as long as it exists -- never inferred from the task that
    /// happens to hold it.
    #[expect(dead_code, reason = "the witness is the point; it is never read")]
    registered: Lifetime,
}

impl PollableTaskResource {
    /// Borrow the one reactor registration owned by this resource.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// use std::io::Write;
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// # let (socket, mut peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # socket.set_nonblocking(true).unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// let pollable = resources.try_lease_pollable(resource).unwrap();
    /// peer.write_all(b"x").unwrap();
    /// runtime.block_on(async {
    ///     let mut ready = pollable.registration().readable().await.unwrap();
    ///     let mut byte = [0];
    ///     let read = ready.try_io(|registration| {
    ///         rustix::io::read(registration.get_ref(), &mut byte).map_err(std::io::Error::from)
    ///     }).unwrap().unwrap();
    ///     assert_eq!(read, 1);
    ///     assert_eq!(byte, [b'x']);
    /// });
    /// ```
    pub fn registration(&self) -> &AsyncFd<FdLease> {
        &self.registration
    }

    /// Borrows the leased descriptor for this registration's lifetime; ownership stays with its root.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// use std::os::fd::AsRawFd;
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # socket.set_nonblocking(true).unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// let original = resources.descriptor(resource).unwrap().as_raw_fd();
    /// let pollable = resources.try_lease_pollable(resource).unwrap();
    /// assert_eq!(pollable.as_fd().as_raw_fd(), original);
    /// ```
    pub fn as_fd(&self) -> BorrowedFd<'_> {
        self.registration
            .get_ref()
            .as_fd()
    }
}

/// Task fd pin without a readiness registration, acquired from a quiescing root.
/// It keeps the descriptor available until the supervised quiesce task drops it.
///
/// # Examples
///
/// ```
/// use soma_runtime::io_resources::io_resources::IoResources;
/// use soma_runtime::io_resources::lifecycle::QuiesceIntent;
/// use soma_runtime::io_resources::lifecycle::QuiesceOutcome;
/// use soma_runtime::io_resources::io_resources::UnregisteredResource;
///
/// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
/// resources.begin_quiesce(resource, QuiesceIntent::Suspend).unwrap();
/// let lease = resources.try_lease_quiescing(resource).unwrap();
/// drop(lease);
/// assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Suspended)));
/// assert!(resources.descriptor(resource).is_ok());
/// ```
pub struct QuiescingLease {
    lease: FdLease,
}

impl QuiescingLease {
    /// Borrows the quiescing descriptor without registering readiness.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::lifecycle::QuiesceIntent;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// use std::os::fd::AsRawFd;
    ///
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// let original = resources.descriptor(resource).unwrap().as_raw_fd();
    /// resources.begin_quiesce(resource, QuiesceIntent::Close).unwrap();
    /// let lease = resources.try_lease_quiescing(resource).unwrap();
    /// assert_eq!(lease.as_fd().as_raw_fd(), original);
    /// ```
    pub fn as_fd(&self) -> BorrowedFd<'_> {
        self.lease
            .as_fd()
    }
}

/// Non-cloneable task-side pin of a native socket root and its existing Tokio registration.
/// The descriptor remains open until the table and this borrower both release their references.
enum TransportLease {
    Stream(Rc<Rooted<UnixStream>>),
    Listener(Rc<Rooted<UnixListener>>),
}

/// Task-owned native socket lease with diagnostic lifetime accounting, not a join handle.
/// It creates no extra registration and must drop before the table can suspend or close its root.
///
/// # Examples
///
/// ```
/// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
/// use soma_runtime::io_resources::lifecycle::{QuiesceIntent, QuiesceOutcome};
///
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # let _context = runtime.enter();
/// # let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::stream(socket)).unwrap();
/// let lease = resources
///     .try_lease_transport(resource)
///     .unwrap();
/// resources
///     .begin_quiesce(resource, QuiesceIntent::Close)
///     .unwrap();
/// drop(lease);
/// assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Closed)));
/// ```
pub struct TransportTaskResource {
    lease: TransportLease,
    /// Witnessed on the borrower, so a task that forgot to drop its lease
    /// stays visible even after the table that handed it out is gone.
    #[expect(dead_code, reason = "the witness is the point; it is never read")]
    leased: Lifetime,
}

impl TransportTaskResource {
    /// Borrow a connected stream, or return `None` when this task lease is for a listener.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::os::fd::AsRawFd;
    ///
    /// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// # let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::stream(socket)).unwrap();
    /// let original = resources
    ///     .descriptor(resource)
    ///     .unwrap()
    ///     .as_raw_fd();
    /// let lease = resources
    ///     .try_lease_transport(resource)
    ///     .unwrap();
    /// assert_eq!(
    ///     lease
    ///         .stream()
    ///         .unwrap()
    ///         .as_raw_fd(),
    ///     original
    /// );
    /// assert!(
    ///     lease
    ///         .listener()
    ///         .is_none()
    /// );
    /// ```
    pub fn stream(&self) -> Option<&UnixStream> {
        match &self.lease {
            TransportLease::Stream(stream) => Some(stream.get()),
            TransportLease::Listener(_) => None,
        }
    }

    /// Borrow a listener, or return `None` when this task lease is for a connected stream.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::os::fd::AsRawFd;
    ///
    /// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    /// # use std::os::linux::net::SocketAddrExt;
    /// # use std::os::unix::net::{SocketAddr, UnixListener};
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// # let name = format!("runtime-doc-transport-listener-{}", std::process::id());
    /// # let address = SocketAddr::from_abstract_name(name).unwrap();
    /// # let listener = UnixListener::bind_addr(&address).unwrap();
    /// # listener.set_nonblocking(true).unwrap();
    /// # let listener = tokio::net::UnixListener::from_std(listener).unwrap();
    /// let original = listener.as_raw_fd();
    /// # let mut resources = IoResources::default();
    /// let resource = resources
    ///     .try_register(UnregisteredResource::listener(listener))
    ///     .unwrap();
    /// let lease = resources
    ///     .try_lease_transport(resource)
    ///     .unwrap();
    /// assert_eq!(
    ///     lease
    ///         .listener()
    ///         .unwrap()
    ///         .as_raw_fd(),
    ///     original
    /// );
    /// assert!(
    ///     lease
    ///         .stream()
    ///         .is_none()
    /// );
    /// ```
    pub fn listener(&self) -> Option<&UnixListener> {
        match &self.lease {
            TransportLease::Stream(_) => None,
            TransportLease::Listener(listener) => Some(listener.get()),
        }
    }
}

/// Role-owned generational resource roots and metadata for tasks the driver has not joined yet.
///
/// The driver's `JoinSet`, not this table, owns task supervision. Close requires observed joins,
/// consumed published write facts, and a unique root; dropping the table cannot settle join debt
/// or close a descriptor that a lease or fused-core handle still retains.
///
/// # Examples
///
/// ```
/// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
/// use soma_runtime::io_resources::lifecycle::{QuiesceIntent, QuiesceOutcome, ResourceLifecycle};
///
/// let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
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
/// assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Closed)));
/// assert_eq!(
///     resources
///         .lifecycle(resource)
///         .unwrap(),
///     ResourceLifecycle::Closed
/// );
/// ```
#[derive(Default)]
pub struct IoResources {
    entries: SlotMap<ResourceId, ResourceEntry>,
    tasks: Vec<TrackedTask>,
}

/// Descriptor root representation: native sockets/raw pollable fds may be pinned by one borrower,
/// while immediate fds remain directly owned and never acquire a readiness registration here.
enum ResourceRoot {
    Stream(Rc<Rooted<UnixStream>>),
    Listener(Rc<Rooted<UnixListener>>),
    Pollable(Rc<Rooted<OwnedFd>>),
    Immediate(Rooted<OwnedFd>),
}

impl ResourceRoot {
    /// Check that table ownership is the last reference, so dropping it really releases the descriptor.
    fn is_unique(&self) -> bool {
        match self {
            Self::Stream(root) => Rc::strong_count(root) == 1,
            Self::Listener(root) => Rc::strong_count(root) == 1,
            Self::Pollable(root) => Rc::strong_count(root) == 1,
            Self::Immediate(_) => true,
        }
    }
}

/// Table-owned root and lifecycle state for one generational slot's current epoch.
/// The flow ledger fences task termination behind data consumption; shared chunk accounting
/// does not own the descriptor. Domain object ownership is not stored here.
struct ResourceEntry {
    root: Option<ResourceRoot>,
    lifecycle: ResourceLifecycle,
    epoch: IoEpoch,
    flow: Option<CoreFlowState>,
    transport_progress: Rc<TransportProgress>,
}

impl ResourceEntry {
    /// Classify and take ownership of an admission, retaining its descriptor witness.
    /// Raw-fd classification failure returns the descriptor; success starts active at the initial
    /// epoch, with flow state installed later once the table has assigned a resource identity.
    fn try_new(resource: UnregisteredResource) -> Result<Self, ResourceRegistrationError> {
        let root = match resource {
            UnregisteredResource::Stream(stream) => ResourceRoot::Stream(Rooted::share(stream)),
            UnregisteredResource::Listener(listener) => ResourceRoot::Listener(Rooted::share(listener)),
            UnregisteredResource::Fd(descriptor) => match FdClass::of(descriptor.as_fd()) {
                Ok(FdClass::Pollable) => ResourceRoot::Pollable(Rooted::share(descriptor)),
                Ok(FdClass::Immediate(_)) => ResourceRoot::Immediate(Rooted::new(descriptor)),
                Err(_) => {
                    return Err(ResourceRegistrationError::Classification {
                        resource: descriptor,
                    });
                }
            },
        };
        Ok(Self {
            root: Some(root),
            lifecycle: ResourceLifecycle::Active,
            epoch: IoEpoch::INITIAL,
            flow: None,
            transport_progress: Rc::new(TransportProgress::default()),
        })
    }

    fn source(&self, resource: ResourceId) -> ResourceEpoch {
        ResourceEpoch::new(resource, self.epoch)
    }

    /// Check the lifecycle/root pairing for a task kind; only quiesce tasks are admitted while quiescing.
    fn accepts_task(&self, kind: IoTaskKind) -> bool {
        matches!(
            (
                kind,
                self.lifecycle,
                self.root
                    .as_ref()
            ),
            (IoTaskKind::Transport, ResourceLifecycle::Active, Some(ResourceRoot::Stream(_)))
                | (IoTaskKind::ListenerAccept, ResourceLifecycle::Active, Some(ResourceRoot::Listener(_)))
                | (IoTaskKind::Pollable, ResourceLifecycle::Active, Some(ResourceRoot::Pollable(_)))
                | (IoTaskKind::ChunkedWriter, ResourceLifecycle::Active, Some(ResourceRoot::Pollable(_)))
                | (IoTaskKind::QuiesceTask, ResourceLifecycle::Quiescing(_), Some(ResourceRoot::Pollable(_)))
        )
    }
}

/// A task the role spawned and has not joined yet.
///
/// The join debt witness travels with the entry but is not released by
/// dropping it. Losing the table is not joining, so a role that threw its
/// tasks away keeps owing every exit it never observed.
struct TrackedTask {
    task: TaskId,
    metadata: TaskMetadata,
    debt: JoinDebt,
}

impl TrackedTask {
    /// Record a spawned task identity and incur join debt until an actual exit is observed.
    fn incur(task: TaskId, metadata: TaskMetadata) -> Self {
        Self {
            task,
            metadata,
            debt: JoinDebt::incur(),
        }
    }

    /// Record that this task's exit really was observed.
    fn settle(self) -> TaskMetadata {
        self.debt
            .settle();
        self.metadata
    }
}

impl IoResources {
    /// Admit an owned resource at its initial epoch and initialize the core-side write fence ledger.
    /// Raw descriptors are classified without changing flags; classification failure returns their
    /// ownership in the error. Native Tokio sockets retain their existing registration.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    /// use soma_runtime::io_resources::lifecycle::ResourceLifecycle;
    ///
    /// let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// let mut resources = IoResources::default();
    /// let resource = resources
    ///     .try_register(UnregisteredResource::fd(socket.into()))
    ///     .unwrap();
    /// let source = resources
    ///     .source(resource)
    ///     .unwrap();
    /// assert_eq!(source.resource(), resource);
    /// assert_eq!(
    ///     source
    ///         .epoch()
    ///         .get(),
    ///     1
    /// );
    /// assert_eq!(
    ///     resources
    ///         .lifecycle(resource)
    ///         .unwrap(),
    ///     ResourceLifecycle::Active
    /// );
    /// assert_eq!(resources.tracked_task_count(), 0);
    /// ```
    pub fn try_register(
        &mut self,
        resource: UnregisteredResource,
    ) -> Result<ResourceId, ResourceRegistrationError> {
        let entry = ResourceEntry::try_new(resource)?;
        let resource = self
            .entries
            .insert(entry);
        let entry = self
            .entries
            .get_mut(resource)
            .expect("newly registered resource disappeared");
        entry.flow = Some(CoreFlowState::new(entry.source(resource)));
        Ok(resource)
    }

    /// Resolve a live generational key to its current epoch, or reject a missing/removed entry.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::lifecycle::QuiesceIntent;
    /// use soma_runtime::io_resources::io_resources::ResourceOperationError;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    ///
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// let source = resources.source(resource).unwrap();
    /// assert_eq!(source.resource(), resource);
    /// resources.begin_quiesce(resource, QuiesceIntent::Close).unwrap();
    /// # resources.finish_quiesce(resource).unwrap();
    /// assert!(matches!(resources.source(resource), Err(ResourceOperationError::MissingResource)));
    /// ```
    pub fn source(&self, resource: ResourceId) -> Result<ResourceEpoch, ResourceOperationError> {
        self.entries
            .get(resource)
            .map(|entry| entry.source(resource))
            .ok_or(ResourceOperationError::MissingResource)
    }

    /// Borrow a stream or raw descriptor while its entry remains owned by this table.
    /// Listener roots reject this operation, absent roots return `MissingResource`, and
    /// the borrow does not grant a task lease or check that the lifecycle is active.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::os::fd::AsRawFd;
    ///
    /// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    /// use soma_runtime::io_resources::lifecycle::QuiesceIntent;
    ///
    /// let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// let original = socket.as_raw_fd();
    /// # let mut resources = IoResources::default();
    /// let resource = resources
    ///     .try_register(UnregisteredResource::fd(socket.into()))
    ///     .unwrap();
    /// assert_eq!(
    ///     resources
    ///         .descriptor(resource)
    ///         .unwrap()
    ///         .as_raw_fd(),
    ///     original
    /// );
    /// resources
    ///     .begin_quiesce(resource, QuiesceIntent::Suspend)
    ///     .unwrap();
    /// # resources.finish_quiesce(resource).unwrap();
    /// assert_eq!(
    ///     resources
    ///         .descriptor(resource)
    ///         .unwrap()
    ///         .as_raw_fd(),
    ///     original
    /// );
    /// ```
    pub fn descriptor(&self, resource: ResourceId) -> Result<BorrowedFd<'_>, ResourceOperationError> {
        let entry = self
            .entries
            .get(resource)
            .ok_or(ResourceOperationError::MissingResource)?;
        match entry
            .root
            .as_ref()
        {
            Some(ResourceRoot::Stream(stream)) => Ok(stream.as_fd()),
            Some(ResourceRoot::Pollable(descriptor)) => Ok(descriptor.as_fd()),
            Some(ResourceRoot::Immediate(descriptor)) => Ok(descriptor.as_fd()),
            Some(ResourceRoot::Listener(_)) => Err(ResourceOperationError::WrongResourceKind),
            None => Err(ResourceOperationError::MissingResource),
        }
    }

    /// Inspect a live entry's state, or report `Closed` for a recognized retired generation.
    /// Unknown identities return `MissingResource`; table retirement is distinct from a leaked borrow's lifetime.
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
    /// assert_eq!(resources.lifecycle(resource).unwrap(), ResourceLifecycle::Active);
    /// resources.begin_quiesce(resource, QuiesceIntent::Close).unwrap();
    /// assert_eq!(resources.lifecycle(resource).unwrap(), ResourceLifecycle::Quiescing(QuiesceIntent::Close));
    /// # resources.finish_quiesce(resource).unwrap();
    /// assert_eq!(resources.lifecycle(resource).unwrap(), ResourceLifecycle::Closed);
    /// ```
    pub fn lifecycle(&self, resource: ResourceId) -> Result<ResourceLifecycle, ResourceOperationError> {
        if let Some(entry) = self
            .entries
            .get(resource)
        {
            return Ok(entry.lifecycle);
        }
        // Only a close or a handoff removes an entry. Either way the table no
        // longer holds the resource, which it reports as closed.
        if self
            .entries
            .is_removed(resource)
        {
            return Ok(ResourceLifecycle::Closed);
        }
        Err(ResourceOperationError::MissingResource)
    }

    /// Pin one active native stream/listener root for a task, without making another Tokio registration.
    /// Missing/inactive entries, raw descriptors, and a root already borrowed by another handle are
    /// rejected. The non-cloneable lease must drop before retirement can complete.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::{
    ///     IoResources, ResourceOperationError, UnregisteredResource,
    /// };
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// # let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::stream(socket)).unwrap();
    /// let lease = resources
    ///     .try_lease_transport(resource)
    ///     .unwrap();
    /// assert!(
    ///     lease
    ///         .stream()
    ///         .is_some()
    /// );
    /// assert!(
    ///     lease
    ///         .listener()
    ///         .is_none()
    /// );
    /// assert!(matches!(
    ///     resources.try_lease_transport(resource),
    ///     Err(ResourceOperationError::ResourceBusy)
    /// ));
    /// drop(lease);
    /// assert!(
    ///     resources
    ///         .try_lease_transport(resource)
    ///         .is_ok()
    /// );
    /// ```
    pub fn try_lease_transport(
        &self,
        resource: ResourceId,
    ) -> Result<TransportTaskResource, ResourceOperationError> {
        let entry = self.active_entry(resource)?;
        let root = entry
            .root
            .as_ref()
            .ok_or(ResourceOperationError::MissingResource)?;
        let lease = match root {
            ResourceRoot::Stream(stream) if Rc::strong_count(stream) == 1 => {
                TransportLease::Stream(Rc::clone(stream))
            }
            ResourceRoot::Listener(listener) if Rc::strong_count(listener) == 1 => {
                TransportLease::Listener(Rc::clone(listener))
            }
            ResourceRoot::Stream(_) | ResourceRoot::Listener(_) => {
                return Err(ResourceOperationError::ResourceBusy);
            }
            ResourceRoot::Pollable(_) | ResourceRoot::Immediate(_) => {
                return Err(ResourceOperationError::WrongResourceKind);
            }
        };
        Ok(TransportTaskResource {
            lease,
            leased: Lifetime::begin(Tracked::Lease),
        })
    }

    /// The stream root for an owner the role core services itself (a fused
    /// IPC peer). It pins the root exactly like a transport lease, so the root
    /// cannot close under it, but no task holds it: it is not witnessed as a
    /// lease waiting for a task to join.
    /// Missing/inactive entries, non-stream roots, and outstanding borrowers are rejected.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::os::fd::AsRawFd;
    ///
    /// use soma_runtime::io_resources::io_resources::{
    ///     IoResources, ResourceOperationError, UnregisteredResource,
    /// };
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// # let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::stream(socket)).unwrap();
    /// let original = resources
    ///     .descriptor(resource)
    ///     .unwrap()
    ///     .as_raw_fd();
    /// let stream = resources
    ///     .try_borrow_stream(resource)
    ///     .unwrap();
    /// assert_eq!(
    ///     stream
    ///         .get()
    ///         .as_raw_fd(),
    ///     original
    /// );
    /// assert!(matches!(
    ///     resources.try_borrow_stream(resource),
    ///     Err(ResourceOperationError::ResourceBusy)
    /// ));
    /// assert_eq!(resources.tracked_task_count(), 0);
    /// drop(stream);
    /// assert!(
    ///     resources
    ///         .try_borrow_stream(resource)
    ///         .is_ok()
    /// );
    /// ```
    pub fn try_borrow_stream(&self, resource: ResourceId) -> Result<CoreStream, ResourceOperationError> {
        match self
            .active_entry(resource)?
            .root
            .as_ref()
        {
            Some(ResourceRoot::Stream(stream)) if Rc::strong_count(stream) == 1 => {
                Ok(CoreStream(Rc::clone(stream)))
            }
            Some(ResourceRoot::Stream(_)) => Err(ResourceOperationError::ResourceBusy),
            Some(_) => Err(ResourceOperationError::WrongResourceKind),
            None => Err(ResourceOperationError::MissingResource),
        }
    }

    /// Create the active raw descriptor's unique `AsyncFd` registration and task lease.
    /// The caller must have prepared nonblocking I/O. Missing/inactive, wrong-kind, busy,
    /// and reactor-registration failures are returned without removing the table's root.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::os::fd::AsRawFd;
    ///
    /// use soma_runtime::io_resources::io_resources::{
    ///     IoResources, ResourceOperationError, UnregisteredResource,
    /// };
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// socket
    ///     .set_nonblocking(true)
    ///     .unwrap();
    /// # let mut resources = IoResources::default();
    /// let resource = resources
    ///     .try_register(UnregisteredResource::fd(socket.into()))
    ///     .unwrap();
    /// let original = resources
    ///     .descriptor(resource)
    ///     .unwrap()
    ///     .as_raw_fd();
    /// let pollable = resources
    ///     .try_lease_pollable(resource)
    ///     .unwrap();
    /// assert_eq!(
    ///     pollable
    ///         .as_fd()
    ///         .as_raw_fd(),
    ///     original
    /// );
    /// assert!(matches!(
    ///     resources.try_lease_pollable(resource),
    ///     Err(ResourceOperationError::ResourceBusy)
    /// ));
    /// drop(pollable);
    /// assert!(
    ///     resources
    ///         .try_lease_pollable(resource)
    ///         .is_ok()
    /// );
    /// ```
    pub fn try_lease_pollable(
        &self,
        resource: ResourceId,
    ) -> Result<PollableTaskResource, ResourceOperationError> {
        self.pollable_registration(resource, FdLease::borrow)
    }

    /// The same reactor registration for an owner the role core polls itself
    /// (a fused endpoint). It pins the root exactly like a task lease, so the
    /// root cannot close under it, but no task holds it: it is witnessed as a
    /// registration only, never as a lease waiting for a task to join.
    /// Requires an active, uniquely held pollable root and a caller-prepared nonblocking fd;
    /// kind, lifecycle, borrow, and reactor-registration failures leave the root retained.
    pub(crate) fn try_register_polled(
        &self,
        resource: ResourceId,
    ) -> Result<PollableTaskResource, ResourceOperationError> {
        self.pollable_registration(resource, FdLease::borrow_for_core)
    }

    /// Register a uniquely held active pollable root with the caller-selected lease accounting.
    /// A failed `AsyncFd` construction drops its temporary borrower while retaining table ownership.
    fn pollable_registration(
        &self,
        resource: ResourceId,
        borrow: fn(&Rc<Rooted<OwnedFd>>) -> FdLease,
    ) -> Result<PollableTaskResource, ResourceOperationError> {
        let entry = self.active_entry(resource)?;
        let root = entry
            .root
            .as_ref()
            .ok_or(ResourceOperationError::MissingResource)?;
        let ResourceRoot::Pollable(descriptor) = root else {
            return Err(ResourceOperationError::WrongResourceKind);
        };
        if Rc::strong_count(descriptor) != 1 {
            return Err(ResourceOperationError::ResourceBusy);
        }
        #[allow(unsafe_code, reason = "Tokio's only non-deprecated AsyncFd constructor is unsafe (I/O safety)")]
        // SAFETY: the lease holds a strong reference to the rooted `OwnedFd`, so the descriptor stays open and names
        // the same open file description for as long as the `AsyncFd` owns the lease, and `FdLease::as_raw_fd`
        // always returns that root's descriptor.
        let registration = unsafe { AsyncFd::register(borrow(descriptor)) }
            .map_err(|_| ResourceOperationError::Registration)?;
        Ok(PollableTaskResource {
            registration,
            registered: Lifetime::begin(Tracked::Registration),
        })
    }

    /// Pin a uniquely held pollable root while it is quiescing, without reactor registration.
    /// Missing, non-quiescing, wrong-kind, or already borrowed roots are rejected; the caller must
    /// supervise and observe the quiesce task before finishing suspension or close.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::lifecycle::QuiesceIntent;
    /// use soma_runtime::io_resources::io_resources::ResourceOperationError;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// use std::os::fd::AsRawFd;
    ///
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// assert!(matches!(resources.try_lease_quiescing(resource), Err(ResourceOperationError::InvalidLifecycle)));
    /// let original = resources.descriptor(resource).unwrap().as_raw_fd();
    /// resources.begin_quiesce(resource, QuiesceIntent::Suspend).unwrap();
    /// let lease = resources.try_lease_quiescing(resource).unwrap();
    /// assert_eq!(lease.as_fd().as_raw_fd(), original);
    /// drop(lease);
    /// # resources.finish_quiesce(resource).unwrap();
    /// ```
    pub fn try_lease_quiescing(&self, resource: ResourceId) -> Result<QuiescingLease, ResourceOperationError> {
        let entry = self
            .entries
            .get(resource)
            .ok_or(ResourceOperationError::MissingResource)?;
        if !matches!(entry.lifecycle, ResourceLifecycle::Quiescing(_)) {
            return Err(ResourceOperationError::InvalidLifecycle);
        }
        let Some(ResourceRoot::Pollable(descriptor)) = entry
            .root
            .as_ref()
        else {
            return Err(ResourceOperationError::WrongResourceKind);
        };
        if Rc::strong_count(descriptor) != 1 {
            return Err(ResourceOperationError::ResourceBusy);
        }
        Ok(QuiescingLease {
            lease: FdLease::borrow(descriptor),
        })
    }

    /// Share the chunk byte-settlement ledger for an existing resource without leasing its descriptor.
    /// The ledger may outlive the entry; a missing entry returns `MissingResource`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::lifecycle::QuiesceIntent;
    /// use soma_runtime::io_resources::lifecycle::QuiesceOutcome;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    ///
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// let progress = resources.transport_progress(resource).unwrap();
    /// let shared = resources.transport_progress(resource).unwrap();
    /// let chunk = progress.submit(5).unwrap();
    /// assert_eq!(shared.outstanding(), 5);
    /// assert!(shared.record_physical(chunk, 2));
    /// assert_eq!(progress.outstanding(), 3);
    /// resources.begin_quiesce(resource, QuiesceIntent::Close).unwrap();
    /// assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Closed)));
    /// progress.retire(chunk);
    /// assert_eq!(shared.outstanding(), 0);
    /// ```
    pub fn transport_progress(
        &self,
        resource: ResourceId,
    ) -> Result<Rc<TransportProgress>, ResourceOperationError> {
        self.entries
            .get(resource)
            .map(|entry| Rc::clone(&entry.transport_progress))
            .ok_or(ResourceOperationError::MissingResource)
    }

    /// Check for an unobserved join in exactly this epoch, not whether its future is still running.
    ///
    /// # Examples
    ///
    /// A completed task remains tracked until its join result is observed:
    ///
    /// ```
    /// use soma_runtime::io_context::IoContext;
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::io_resources::IoTaskKind;
    /// use soma_runtime::io_resources::io_resources::TaskMetadata;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// # use soma_runtime::flow::core_flow_state::IoTaskExit;
    /// # use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
    /// # use soma_runtime::flow::write_protocol::TerminalCause;
    /// # use soma_runtime::flow::data_entry_receiver::data_entry;
    /// # use tokio::task::{JoinSet, LocalSet};
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(LocalSet::new().run_until(async {
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// let source = resources.source(resource).unwrap();
    /// assert!(!resources.has_task(source));
    /// # let (sender, _receiver) = data_entry();
    /// # let producer = ResourceFlowProducer::new(source, sender);
    /// # let exit = IoTaskExit::new(source, producer.write_fence(TerminalCause::Drained));
    /// # let mut tasks = JoinSet::new();
    /// let metadata = TaskMetadata::new(source, IoTaskKind::Pollable);
    /// assert!(IoContext::try_spawn_io_task(&mut resources, &mut tasks, metadata, async move { exit }).is_ok());
    /// let (task, exit) = tasks.join_next_with_id().await.unwrap().unwrap();
    /// assert!(resources.has_task(source));
    /// resources.observe_task_exit(task, exit).unwrap();
    /// assert!(!resources.has_task(source));
    /// # }));
    /// ```
    pub fn has_task(&self, source: ResourceEpoch) -> bool {
        self.tasks
            .iter()
            .any(|tracked| {
                tracked
                    .metadata
                    .source
                    == source
            })
    }

    /// Validate task admission and reserve metadata storage before the driver spawns it.
    /// Reject missing/stale epochs, incompatible kinds/lifecycles, and an already tracked task
    /// for this epoch. Success reserves storage, not a task identity or join debt; the caller
    /// must follow with spawn and `track_reserved_task` without interleaving another admission.
    pub(crate) fn try_reserve_task(&mut self, metadata: TaskMetadata) -> Result<(), TrackTaskError> {
        let entry = self
            .entries
            .get(
                metadata
                    .source
                    .resource(),
            )
            .ok_or(TrackTaskError::Resource)?;
        if entry.source(
            metadata
                .source
                .resource(),
        ) != metadata.source
        {
            return Err(TrackTaskError::Resource);
        }
        if !entry.accepts_task(metadata.kind) {
            return Err(TrackTaskError::Resource);
        }
        if self
            .tasks
            .iter()
            .any(|tracked| {
                tracked
                    .metadata
                    .source
                    == metadata.source
            })
        {
            return Err(TrackTaskError::Resource);
        }
        self.tasks
            .reserve(1);
        Ok(())
    }

    /// Record a newly spawned task after successful reservation and incur its join obligation.
    /// A duplicate task ID panics; the driver retains the actual join handle in its `JoinSet`.
    pub(crate) fn track_reserved_task(&mut self, task: TaskId, metadata: TaskMetadata) {
        assert!(
            !self
                .tasks
                .iter()
                .any(|tracked| tracked.task == task),
            "reserved task ID is already tracked"
        );
        self.tasks
            .push(TrackedTask::incur(task, metadata));
    }

    /// Copies a still-tracked task's routing labels; reaped or unknown task IDs yield `None`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_context::IoContext;
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::io_resources::IoTaskKind;
    /// use soma_runtime::io_resources::io_resources::TaskMetadata;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// # use soma_runtime::flow::core_flow_state::IoTaskExit;
    /// # use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
    /// # use soma_runtime::flow::write_protocol::TerminalCause;
    /// # use soma_runtime::flow::data_entry_receiver::data_entry;
    /// # use tokio::task::{JoinSet, LocalSet};
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(LocalSet::new().run_until(async {
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// # let source = resources.source(resource).unwrap();
    /// # let (sender, _receiver) = data_entry();
    /// # let producer = ResourceFlowProducer::new(source, sender);
    /// # let exit = IoTaskExit::new(source, producer.write_fence(TerminalCause::Drained));
    /// # let mut tasks = JoinSet::new();
    /// let metadata = TaskMetadata::new(source, IoTaskKind::Pollable);
    /// let handle = IoContext::try_spawn_io_task(&mut resources, &mut tasks, metadata, async move { exit })
    ///     .unwrap_or_else(|_| panic!("task admission rejected"));
    /// assert_eq!(resources.task_metadata(handle.id()), Some(metadata));
    /// # let (task, exit) = tasks.join_next_with_id().await.unwrap().unwrap();
    /// resources.observe_task_exit(task, exit).unwrap();
    /// assert_eq!(resources.task_metadata(handle.id()), None);
    /// # }));
    /// ```
    pub fn task_metadata(&self, task: TaskId) -> Option<TaskMetadata> {
        self.tasks
            .iter()
            .find_map(|tracked| (tracked.task == task).then_some(tracked.metadata))
    }

    /// Number of joins still owed observation, including tasks whose futures already completed.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_context::IoContext;
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::io_resources::IoTaskKind;
    /// use soma_runtime::io_resources::io_resources::TaskMetadata;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// # use soma_runtime::flow::core_flow_state::IoTaskExit;
    /// # use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
    /// # use soma_runtime::flow::write_protocol::TerminalCause;
    /// # use soma_runtime::flow::data_entry_receiver::data_entry;
    /// # use tokio::task::{JoinSet, LocalSet};
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(LocalSet::new().run_until(async {
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// let mut resources = IoResources::default();
    /// assert_eq!(resources.tracked_task_count(), 0);
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// # let source = resources.source(resource).unwrap();
    /// # let (sender, _receiver) = data_entry();
    /// # let producer = ResourceFlowProducer::new(source, sender);
    /// # let exit = IoTaskExit::new(source, producer.write_fence(TerminalCause::Drained));
    /// # let metadata = TaskMetadata::new(source, IoTaskKind::Pollable);
    /// # let mut tasks = JoinSet::new();
    /// # assert!(IoContext::try_spawn_io_task(&mut resources, &mut tasks, metadata, async move { exit }).is_ok());
    /// let (task, exit) = tasks.join_next_with_id().await.unwrap().unwrap();
    /// assert_eq!(resources.tracked_task_count(), 1);
    /// resources.observe_task_exit(task, exit).unwrap();
    /// assert_eq!(resources.tracked_task_count(), 0);
    /// # }));
    /// ```
    pub fn tracked_task_count(&self) -> usize {
        self.tasks
            .len()
    }

    /// Settle a known task's join debt, then validate its returned source and write fence.
    /// Removed or replaced epochs are stale and do not mutate current resources. A quiesce-task
    /// exit skips the active flow fence; other current exits retain their fence until data
    /// consumption catches up. Source/fence violations fault the matching current resource.
    ///
    /// # Examples
    ///
    /// Observing a join settles the task, but queued write progress still blocks close:
    ///
    /// ```
    /// use soma_runtime::flow::core_flow_state::IoTaskExit;
    /// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
    /// use soma_runtime::flow::write_protocol::TerminalCause;
    /// use soma_runtime::flow::data_entry_receiver::TryDataEntry;
    /// use soma_runtime::flow::data_entry_receiver::data_entry;
    /// use soma_runtime::io_context::IoContext;
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::io_resources::IoTaskKind;
    /// use soma_runtime::io_resources::io_resources::ObservedTaskExit;
    /// use soma_runtime::io_resources::lifecycle::QuiesceIntent;
    /// use soma_runtime::io_resources::lifecycle::QuiesceOutcome;
    /// use soma_runtime::io_resources::io_resources::ResourceOperationError;
    /// use soma_runtime::io_resources::io_resources::TaskMetadata;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// # use tokio::task::{JoinSet, LocalSet};
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(LocalSet::new().run_until(async {
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// # let source = resources.source(resource).unwrap();
    /// let (sender, mut receiver) = data_entry();
    /// let mut producer = ResourceFlowProducer::new(source, sender);
    /// producer.report_write(3).await.unwrap();
    /// let exit = IoTaskExit::new(source, producer.write_fence(TerminalCause::Drained));
    /// # let metadata = TaskMetadata::new(source, IoTaskKind::Pollable);
    /// # let mut tasks = JoinSet::new();
    /// # assert!(IoContext::try_spawn_io_task(&mut resources, &mut tasks, metadata, async move { exit }).is_ok());
    /// # resources.begin_quiesce(resource, QuiesceIntent::Close).unwrap();
    /// let (task, exit) = tasks.join_next_with_id().await.unwrap().unwrap();
    /// assert!(matches!(resources.observe_task_exit(task, exit), Ok(ObservedTaskExit::Current)));
    /// assert_eq!(resources.tracked_task_count(), 0);
    /// assert!(matches!(resources.finish_quiesce(resource), Err(ResourceOperationError::TaskBarrierPending)));
    /// let TryDataEntry::Ready(fact) = receiver.try_recv_entry() else {
    ///     panic!("published write disappeared");
    /// };
    /// assert_eq!(resources.observe_data(fact).unwrap(), Some(true));
    /// assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Closed)));
    /// # }));
    /// ```
    pub fn observe_task_exit(
        &mut self,
        task: TaskId,
        exit: IoTaskExit,
    ) -> Result<ObservedTaskExit, ObserveTaskError> {
        let index = self
            .tasks
            .iter()
            .position(|tracked| tracked.task == task)
            .ok_or(ObserveTaskError::UnknownTask)?;
        let metadata = self
            .tasks
            .swap_remove(index)
            .settle();
        let actual_source = exit.source();
        if metadata.source != actual_source {
            self.fault_source(metadata.source, ResourceFault::ProtocolViolation);
            return Err(ObserveTaskError::MismatchedExit);
        }
        let Some(entry) = self
            .entries
            .get_mut(
                metadata
                    .source
                    .resource(),
            )
        else {
            return Ok(ObservedTaskExit::Stale);
        };
        if entry.source(
            metadata
                .source
                .resource(),
        ) != metadata.source
        {
            return Ok(ObservedTaskExit::Stale);
        }
        if metadata.kind == IoTaskKind::QuiesceTask {
            return Ok(ObservedTaskExit::Current);
        }
        let flow = entry
            .flow
            .as_mut()
            .expect("registered resource has no flow state");
        match flow.observe_exit(exit) {
            Ok(ExitObservation::Current) => Ok(ObservedTaskExit::Current),
            Ok(ExitObservation::Stale) => Ok(ObservedTaskExit::Stale),
            Err(_) => {
                entry.lifecycle = ResourceLifecycle::Faulted(ResourceFault::ProtocolViolation);
                Err(ObserveTaskError::ProtocolViolation)
            }
        }
    }

    /// Settle a failed join and return its metadata plus whether the resource epoch is stale.
    /// A current chunked-writer task leaves its root quiescing for cleanup; other current
    /// failures mark a fault without releasing the root or replaying unconfirmed writes.
    /// Unknown task IDs return an error without settling anything.
    ///
    /// # Examples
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
    /// let (observed, stale) = resources.observe_task_failure(error.id(), TaskFailure::Cancelled).unwrap();
    /// assert_eq!(observed, metadata);
    /// assert!(!stale);
    /// assert_eq!(resources.tracked_task_count(), 0);
    /// assert_eq!(resources.lifecycle(resource).unwrap(), ResourceLifecycle::Faulted(ResourceFault::TaskFailed(TaskFailure::Cancelled)));
    /// assert!(resources.descriptor(resource).is_ok());
    /// # }));
    /// ```
    pub fn observe_task_failure(
        &mut self,
        task: TaskId,
        failure: TaskFailure,
    ) -> Result<(TaskMetadata, bool), ObserveTaskError> {
        let index = self
            .tasks
            .iter()
            .position(|tracked| tracked.task == task)
            .ok_or(ObserveTaskError::UnknownTask)?;
        let metadata = self
            .tasks
            .swap_remove(index)
            .settle();
        if let Some(entry) = self
            .entries
            .get_mut(
                metadata
                    .source
                    .resource(),
            )
            && entry.source(
                metadata
                    .source
                    .resource(),
            ) == metadata.source
        {
            entry.lifecycle = if metadata.kind == IoTaskKind::ChunkedWriter {
                ResourceLifecycle::Quiescing(QuiesceIntent::Close)
            } else {
                ResourceLifecycle::Faulted(ResourceFault::TaskFailed(failure))
            };
            return Ok((metadata, false));
        }
        Ok((metadata, true))
    }

    /// Consume a current epoch's write fact and report whether its terminal fence is satisfied.
    /// Missing/stale epochs yield `None`; current progress yields `Some(terminal_ready)`.
    /// Protocol errors fault the entry and return the source and error without accepting the fact.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
    /// use soma_runtime::flow::data_entry_receiver::TryDataEntry;
    /// use soma_runtime::flow::data_entry_receiver::data_entry;
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::lifecycle::QuiesceIntent;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(async {
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// # let source = resources.source(resource).unwrap();
    /// let (sender, mut receiver) = data_entry();
    /// let mut producer = ResourceFlowProducer::new(source, sender);
    /// producer.report_write(3).await.unwrap();
    /// let TryDataEntry::Ready(fact) = receiver.try_recv_entry() else {
    ///     panic!("published write disappeared");
    /// };
    /// assert_eq!(resources.observe_data(fact).unwrap(), Some(false));
    /// resources.begin_quiesce(resource, QuiesceIntent::Suspend).unwrap();
    /// # resources.finish_quiesce(resource).unwrap();
    /// let resumed = resources.resume(resource).unwrap();
    /// assert_ne!(resumed, source);
    /// assert_eq!(resources.observe_data(fact).unwrap(), None);
    /// # });
    /// ```
    pub fn observe_data(&mut self, fact: DataFact) -> Result<Option<bool>, (ResourceEpoch, FlowProtocolError)> {
        let source = fact.source();
        let Some(entry) = self
            .entries
            .get_mut(source.resource())
        else {
            return Ok(None);
        };
        if entry.source(source.resource()) != source {
            return Ok(None);
        }
        let flow = entry
            .flow
            .as_mut()
            .expect("registered resource has no flow state");
        match flow.consume(fact) {
            Ok(terminal_ready) => Ok(Some(terminal_ready)),
            Err(error) => {
                entry.lifecycle = ResourceLifecycle::Faulted(ResourceFault::ProtocolViolation);
                Err((source, error))
            }
        }
    }

    /// Mark only a still-current epoch as faulted, retaining its root for explicit cleanup.
    fn fault_source(&mut self, source: ResourceEpoch, fault: ResourceFault) {
        if let Some(entry) = self
            .entries
            .get_mut(source.resource())
            && entry.source(source.resource()) == source
        {
            entry.lifecycle = ResourceLifecycle::Faulted(fault);
        }
    }

    /// Close task/lease admission by recording a suspend or close intent on an active resource.
    /// A suspended resource may also begin close; missing entries or other lifecycle transitions
    /// fail. This does not signal tasks, drain output, drop registrations, or observe joins.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::lifecycle::QuiesceIntent;
    /// use soma_runtime::io_resources::lifecycle::ResourceLifecycle;
    /// use soma_runtime::io_resources::io_resources::ResourceOperationError;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    ///
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// resources.begin_quiesce(resource, QuiesceIntent::Suspend).unwrap();
    /// assert_eq!(resources.lifecycle(resource).unwrap(), ResourceLifecycle::Quiescing(QuiesceIntent::Suspend));
    /// assert!(matches!(resources.try_lease_pollable(resource), Err(ResourceOperationError::InvalidLifecycle)));
    /// assert!(resources.descriptor(resource).is_ok());
    /// ```
    pub fn begin_quiesce(
        &mut self,
        resource: ResourceId,
        intent: QuiesceIntent,
    ) -> Result<(), ResourceOperationError> {
        let entry = self
            .entries
            .get_mut(resource)
            .ok_or(ResourceOperationError::MissingResource)?;
        if entry.lifecycle == ResourceLifecycle::Suspended && intent == QuiesceIntent::Close {
            entry.lifecycle = ResourceLifecycle::Quiescing(intent);
            return Ok(());
        }
        if entry.lifecycle != ResourceLifecycle::Active {
            return Err(ResourceOperationError::InvalidLifecycle);
        }
        entry.lifecycle = ResourceLifecycle::Quiescing(intent);
        Ok(())
    }

    /// Complete a quiescing intent only after tracked joins and observed write fences are settled.
    /// Pending work returns `TaskBarrierPending`; a still-borrowed root is marked faulted and
    /// returns `InvariantOutstandingLease`. A unique root is retained on suspend or removed
    /// and dropped on close. The caller controls cancellation, draining, and registration release.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::lifecycle::QuiesceIntent;
    /// use soma_runtime::io_resources::lifecycle::QuiesceOutcome;
    /// use soma_runtime::io_resources::lifecycle::ResourceLifecycle;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    ///
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// resources.begin_quiesce(resource, QuiesceIntent::Suspend).unwrap();
    /// assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Suspended)));
    /// assert_eq!(resources.lifecycle(resource).unwrap(), ResourceLifecycle::Suspended);
    /// assert!(resources.descriptor(resource).is_ok());
    /// resources.begin_quiesce(resource, QuiesceIntent::Close).unwrap();
    /// assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Closed)));
    /// assert_eq!(resources.lifecycle(resource).unwrap(), ResourceLifecycle::Closed);
    /// ```
    pub fn finish_quiesce(&mut self, resource: ResourceId) -> Result<QuiesceOutcome, ResourceOperationError> {
        let entry = self
            .entries
            .get(resource)
            .ok_or(ResourceOperationError::MissingResource)?;
        let source = entry.source(resource);
        let ResourceLifecycle::Quiescing(intent) = entry.lifecycle else {
            return Err(ResourceOperationError::InvalidLifecycle);
        };
        if self
            .tasks
            .iter()
            .any(|tracked| {
                tracked
                    .metadata
                    .source
                    == source
            })
        {
            return Err(ResourceOperationError::TaskBarrierPending);
        }
        if entry
            .flow
            .as_ref()
            .is_some_and(CoreFlowState::terminal_pending)
        {
            return Err(ResourceOperationError::TaskBarrierPending);
        }

        let entry = self
            .entries
            .get_mut(resource)
            .expect("resource checked above disappeared");
        if !entry
            .root
            .as_ref()
            .is_some_and(ResourceRoot::is_unique)
        {
            entry.lifecycle = ResourceLifecycle::Faulted(ResourceFault::OutstandingLease);
            return Err(ResourceOperationError::InvariantOutstandingLease);
        }

        match intent {
            QuiesceIntent::Suspend => {
                entry.lifecycle = ResourceLifecycle::Suspended;
                Ok(QuiesceOutcome::Suspended)
            }
            QuiesceIntent::Close => {
                drop(
                    self.entries
                        .remove(resource),
                );
                Ok(QuiesceOutcome::Closed)
            }
        }
    }

    /// Drop a faulted resource only after its joins/data fences and all root borrowers are gone.
    /// Missing/non-faulted entries or pending barriers return errors while retaining ownership;
    /// this cleanup performs no replay and does not itself cancel or join a task.
    pub(crate) fn try_close_failed(&mut self, resource: ResourceId) -> Result<(), ResourceOperationError> {
        let entry = self
            .entries
            .get(resource)
            .ok_or(ResourceOperationError::MissingResource)?;
        let source = entry.source(resource);
        if !matches!(entry.lifecycle, ResourceLifecycle::Faulted(_)) {
            return Err(ResourceOperationError::InvalidLifecycle);
        }
        if self.has_task(source)
            || entry
                .flow
                .as_ref()
                .is_some_and(CoreFlowState::terminal_pending)
        {
            return Err(ResourceOperationError::TaskBarrierPending);
        }
        if !entry
            .root
            .as_ref()
            .is_some_and(ResourceRoot::is_unique)
        {
            return Err(ResourceOperationError::InvariantOutstandingLease);
        }

        drop(
            self.entries
                .remove(resource),
        );
        Ok(())
    }

    /// Reactivate a suspended root with a new epoch and fresh consumed-write state.
    /// Missing/non-suspended entries or exhausted epochs fail without changing the state.
    /// The caller must create any new registration/task; resume does not spawn or replay output.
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
    /// # resources.finish_quiesce(resource).unwrap();
    /// let resumed = resources.resume(resource).unwrap();
    /// assert_eq!(resumed.resource(), previous.resource());
    /// assert_eq!(resumed.epoch().get(), previous.epoch().get() + 1);
    /// assert_eq!(resources.source(resource).unwrap(), resumed);
    /// assert_eq!(resources.lifecycle(resource).unwrap(), ResourceLifecycle::Active);
    /// assert_eq!(resources.tracked_task_count(), 0);
    /// ```
    pub fn resume(&mut self, resource: ResourceId) -> Result<ResourceEpoch, ResourceOperationError> {
        let entry = self
            .entries
            .get_mut(resource)
            .ok_or(ResourceOperationError::MissingResource)?;
        if entry.lifecycle != ResourceLifecycle::Suspended {
            return Err(ResourceOperationError::InvalidLifecycle);
        }
        entry.epoch = entry
            .epoch
            .checked_next()
            .ok_or(ResourceOperationError::EpochExhausted)?;
        entry.lifecycle = ResourceLifecycle::Active;
        entry.flow = Some(CoreFlowState::new(entry.source(resource)));
        Ok(entry.source(resource))
    }

    /// Borrow a live active entry, rejecting removed keys and all non-active lifecycles.
    fn active_entry(&self, resource: ResourceId) -> Result<&ResourceEntry, ResourceOperationError> {
        let entry = self
            .entries
            .get(resource)
            .ok_or(ResourceOperationError::MissingResource)?;
        if entry.lifecycle != ResourceLifecycle::Active {
            return Err(ResourceOperationError::InvalidLifecycle);
        }
        Ok(entry)
    }

    /// Report the one thing only this table knows: how many tasks it is still
    /// expecting to join.
    ///
    /// Roots, leases, descriptors and registrations are deliberately absent.
    /// Every one of them is counted by a witness inside the value itself,
    /// because a root whose entry has been dropped while a lease still holds
    /// the allocation -- like a descriptor leased out of that entry or moved
    /// into a handoff endpoint -- is still alive at a moment when this table
    /// can no longer see it. Walking the entries here would report those as
    /// zero, which is the leak the gate exists to catch.
    ///
    /// The tracked count is what the census cross-checks the witnessed leases
    /// against: a lease belongs to a running task, so more leases than tasks
    /// means a borrower outlived the task it was leased for.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::OwnerFamily;
    /// use soma_runtime::census::resource_census::ResourceCensus;
    /// use soma_runtime::flow::core_flow_state::IoTaskExit;
    /// use soma_runtime::io_context::IoContext;
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::io_resources::IoTaskKind;
    /// use soma_runtime::io_resources::lifecycle::TaskFailure;
    /// use soma_runtime::io_resources::io_resources::TaskMetadata;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// use tokio::task::{JoinSet, LocalSet};
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(LocalSet::new().run_until(async {
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// # let source = resources.source(resource).unwrap();
    /// let mut tasks = JoinSet::new();
    /// let admitted = IoContext::try_spawn_io_task(
    ///     &mut resources,
    ///     &mut tasks,
    ///     TaskMetadata::new(source, IoTaskKind::Pollable),
    ///     std::future::pending::<IoTaskExit>(),
    /// );
    /// assert!(admitted.is_ok());
    /// let mut census = ResourceCensus::new(&[OwnerFamily::RESOURCES]);
    /// resources.census(&mut census);
    /// let snapshot = census.finish();
    /// assert_eq!(snapshot.tracked_tasks, 1);
    /// assert_eq!(snapshot.join_debt, 1);
    /// assert_eq!(snapshot.reported, 1);
    /// assert_eq!(snapshot.faults, 0);
    /// # tasks.abort_all();
    /// # let Err(error) = tasks.join_next().await.unwrap() else { panic!("aborted task returned") };
    /// # resources.observe_task_failure(error.id(), TaskFailure::Cancelled).unwrap();
    /// # }));
    /// ```
    #[cfg(soma_internal_resource_probe)]
    pub fn census(&self, census: &mut crate::census::resource_census::ResourceCensus) {
        census.add_tracked_tasks(
            self.tasks
                .len(),
        );
        census.cover(crate::census::resource_census::OwnerFamily::RESOURCES);
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::future::pending;
    use std::os::fd::{AsRawFd, OwnedFd};
    use std::os::unix::net::UnixStream as StdUnixStream;

    use tokio::net::UnixStream;
    use tokio::task::{JoinSet, LocalSet};

    use super::*;
    use crate::flow::data_entry_receiver::data_entry;
    use crate::flow::resource_flow_producer::ResourceFlowProducer;
    use crate::flow::write_protocol::TerminalCause;
    use crate::runtime_startup::build_current_thread;

    fn tokio_stream(stream: StdUnixStream) -> UnixStream {
        stream
            .set_nonblocking(true)
            .expect("failed to make test stream nonblocking");
        UnixStream::from_std(stream).expect("failed to create Tokio test stream")
    }

    fn task_exit(source: ResourceEpoch) -> IoTaskExit {
        let (sender, _receiver) = data_entry();
        let producer = ResourceFlowProducer::new(source, sender);
        IoTaskExit::new(source, producer.write_fence(TerminalCause::Drained))
    }

    mod pollable_io {
        use std::io::Write;

        use super::*;

        /// Given a leased nonblocking socket, when readable bytes arrive, then readiness I/O preserves raw bytes.
        #[test]
        fn readiness_reads_the_leased_descriptor_without_changing_bytes() {
            use std::io as std_io;

            use rustix::io;
            // Given
            let runtime = build_current_thread().expect("test runtime");
            runtime.block_on(async {
                let (descriptor, mut peer) = StdUnixStream::pair().expect("socket pair");
                descriptor
                    .set_nonblocking(true)
                    .expect("nonblocking socket");
                let mut resources = IoResources::default();
                let resource = resources
                    .try_register(UnregisteredResource::fd(OwnedFd::from(descriptor)))
                    .expect("register socket");
                let lease = resources
                    .try_lease_pollable(resource)
                    .expect("pollable lease");
                peer.write_all(b"\xff\0ready")
                    .expect("write peer bytes");
                // When
                let mut ready = lease
                    .registration()
                    .readable()
                    .await
                    .expect("readiness");
                let mut bytes = [0; 7];
                let read = ready
                    .try_io(|registration| {
                        io::read(registration.get_ref(), &mut bytes).map_err(std_io::Error::from)
                    })
                    .expect("socket still ready")
                    .expect("read socket");
                // Then
                assert_eq!(read, bytes.len(), "short socket read");
                assert_eq!(&bytes, b"\xff\0ready", "descriptor bytes changed");
                assert_eq!(
                    lease
                        .as_fd()
                        .as_raw_fd(),
                    lease
                        .registration()
                        .get_ref()
                        .as_raw_fd(),
                    "different descriptor"
                );
            });
        }
    }

    mod lifecycle {
        use super::*;

        /// Given a suspended immediate descriptor, when a lease is requested, then its lifecycle rejects it.
        #[test]
        fn suspended_descriptor_rejects_a_lease_and_can_still_close() {
            // Given
            let descriptor = OwnedFd::from(File::open("/dev/null").expect("null descriptor"));
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::fd(descriptor))
                .expect("register immediate descriptor");
            resources
                .begin_quiesce(resource, QuiesceIntent::Suspend)
                .expect("begin suspend");
            assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Suspended)));

            // When / Then
            assert!(matches!(
                resources.try_lease_pollable(resource),
                Err(ResourceOperationError::InvalidLifecycle)
            ));
            assert_eq!(
                resources
                    .lifecycle(resource)
                    .expect("suspended resource"),
                ResourceLifecycle::Suspended
            );
            resources
                .begin_quiesce(resource, QuiesceIntent::Close)
                .expect("begin close");
            assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Closed)));
            assert_eq!(
                resources
                    .lifecycle(resource)
                    .expect("closed resource"),
                ResourceLifecycle::Closed
            );
        }
    }

    #[test]
    fn resource_ownership_join_is_the_close_barrier() {
        let runtime = build_current_thread().expect("failed to build test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let (stream, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::stream(tokio_stream(stream)))
                .expect("failed to register stream root");
            let source = resources
                .source(resource)
                .expect("resource disappeared");
            let lease = resources
                .try_lease_transport(resource)
                .expect("failed to create transport lease");

            let mut tasks = JoinSet::new();
            let metadata = TaskMetadata::new(source, IoTaskKind::Transport);
            resources
                .try_reserve_task(metadata)
                .unwrap_or_else(|_| panic!("failed to reserve transport task"));
            let handle = tasks.spawn_local(async move {
                assert!(
                    lease
                        .stream()
                        .is_some()
                );
                task_exit(source)
            });
            let task = handle.id();
            resources.track_reserved_task(task, metadata);
            resources
                .begin_quiesce(resource, QuiesceIntent::Close)
                .expect("failed to begin close");

            assert!(matches!(
                resources.finish_quiesce(resource),
                Err(ResourceOperationError::TaskBarrierPending)
            ));

            let (joined_task, exit) = tasks
                .join_next_with_id()
                .await
                .expect("tracked task vanished")
                .expect("tracked task failed");
            assert_eq!(joined_task, task);
            let ObservedTaskExit::Current = resources
                .observe_task_exit(joined_task, exit)
                .expect("joined task did not release its barrier")
            else {
                panic!("current task exit was treated as stale");
            };
            assert_eq!(resources.task_metadata(joined_task), None);
            let QuiesceOutcome::Closed = resources
                .finish_quiesce(resource)
                .expect("unique stream close failed")
            else {
                panic!("stream did not close");
            };
            assert_eq!(
                resources
                    .lifecycle(resource)
                    .unwrap(),
                ResourceLifecycle::Closed
            );
        }));
    }

    #[test]
    fn resource_ownership_untracked_lease_faults_instead_of_dup_fallback() {
        let runtime = build_current_thread().expect("failed to build test runtime");
        let _entered = runtime.enter();
        let (stream, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(UnregisteredResource::stream(tokio_stream(stream)))
            .expect("failed to register stream root");
        let _outstanding = resources
            .try_lease_transport(resource)
            .expect("failed to create outstanding lease");
        resources
            .begin_quiesce(resource, QuiesceIntent::Close)
            .expect("failed to begin close");

        assert!(matches!(
            resources.finish_quiesce(resource),
            Err(ResourceOperationError::InvariantOutstandingLease)
        ));
        assert_eq!(
            resources
                .lifecycle(resource)
                .unwrap(),
            ResourceLifecycle::Faulted(ResourceFault::OutstandingLease)
        );
    }

    #[test]
    fn resource_ownership_pollable_has_one_registration_and_epoch_is_separate() {
        let runtime = build_current_thread().expect("failed to build test runtime");
        let _entered = runtime.enter();
        let (descriptor, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
        descriptor
            .set_nonblocking(true)
            .expect("failed to make descriptor nonblocking");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(UnregisteredResource::fd(OwnedFd::from(descriptor)))
            .expect("failed to register pollable descriptor");
        assert!(matches!(
            resources
                .entries
                .get(resource)
                .unwrap()
                .root,
            Some(ResourceRoot::Pollable(_))
        ));
        let first_source = resources
            .source(resource)
            .unwrap();
        let registration = resources
            .try_lease_pollable(resource)
            .expect("failed to create unique AsyncFd registration");
        assert!(
            registration
                .as_fd()
                .as_raw_fd()
                >= 0
        );
        assert!(matches!(resources.try_lease_pollable(resource), Err(ResourceOperationError::ResourceBusy)));
        drop(registration);

        resources
            .begin_quiesce(resource, QuiesceIntent::Suspend)
            .expect("failed to begin suspension");
        assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Suspended)));
        let resumed = resources
            .resume(resource)
            .expect("failed to resume resource");
        assert_eq!(resumed.resource(), first_source.resource());
        assert_ne!(resumed.epoch(), first_source.epoch());
        assert_eq!(
            resources
                .lifecycle(resource)
                .unwrap(),
            ResourceLifecycle::Active
        );
        assert_eq!(
            resources
                .source(resource)
                .unwrap(),
            resumed
        );
        assert_eq!(
            resumed
                .epoch()
                .get(),
            first_source
                .epoch()
                .get()
                + 1
        );
    }

    #[test]
    fn resource_ownership_immediate_fd_never_builds_asyncfd() {
        let runtime = build_current_thread().expect("failed to build test runtime");
        let _entered = runtime.enter();
        let descriptor = OwnedFd::from(File::open("/dev/null").expect("failed to open /dev/null"));
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(UnregisteredResource::fd(descriptor))
            .expect("failed to register immediate descriptor");

        assert!(matches!(
            resources
                .entries
                .get(resource)
                .unwrap()
                .root,
            Some(ResourceRoot::Immediate(_))
        ));
        assert!(matches!(
            resources.try_lease_pollable(resource),
            Err(ResourceOperationError::WrongResourceKind)
        ));
        resources
            .begin_quiesce(resource, QuiesceIntent::Close)
            .expect("failed to begin immediate close");
        assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Closed)));
    }

    #[test]
    fn resource_ownership_restore_task_is_tracked_and_failure_faults_resource() {
        let runtime = build_current_thread().expect("failed to build test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let (descriptor, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
            descriptor
                .set_nonblocking(true)
                .expect("failed to make descriptor nonblocking");
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::fd(OwnedFd::from(descriptor)))
                .expect("failed to register pollable descriptor");
            let source = resources
                .source(resource)
                .unwrap();
            resources
                .begin_quiesce(resource, QuiesceIntent::Suspend)
                .expect("failed to enter quiescing state");

            let mut tasks = JoinSet::new();
            let metadata = TaskMetadata::new(source, IoTaskKind::QuiesceTask);
            resources
                .try_reserve_task(metadata)
                .unwrap_or_else(|_| panic!("failed to reserve restore task"));
            let handle = tasks.spawn_local(async { pending::<()>().await });
            let task = handle.id();
            resources.track_reserved_task(task, metadata);
            assert_eq!(
                resources
                    .task_metadata(task)
                    .unwrap()
                    .kind(),
                IoTaskKind::QuiesceTask
            );

            handle.abort();
            let join_error = tasks
                .join_next_with_id()
                .await
                .expect("restore task vanished")
                .expect_err("aborted restore task unexpectedly succeeded");
            assert_eq!(join_error.id(), task);
            resources
                .observe_task_failure(task, TaskFailure::Cancelled)
                .expect("restore failure was not observed");
            assert_eq!(
                resources
                    .lifecycle(resource)
                    .unwrap(),
                ResourceLifecycle::Faulted(ResourceFault::TaskFailed(TaskFailure::Cancelled))
            );
        }));
    }

    mod closed_slot {
        use std::os::unix::net::UnixStream as StdUnixStream;

        use soma_slots::key::Key;
        use tokio::net::UnixStream;

        use super::super::*;
        use crate::runtime_startup::build_current_thread;

        fn register_stream(resources: &mut IoResources) -> ResourceId {
            let (stream, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
            stream
                .set_nonblocking(true)
                .expect("failed to make test stream nonblocking");
            let stream = UnixStream::from_std(stream).expect("failed to create Tokio test stream");
            resources
                .try_register(UnregisteredResource::stream(stream))
                .expect("failed to register stream root")
        }

        /// Every accepted client registers a resource, so a closed one has to give
        /// its slot back: otherwise the table grows with every connection the
        /// server ever saw. Its key keeps answering `Closed`, including after the
        /// slot serves a newer resource.
        #[test]
        fn a_closed_resource_releases_its_slot_and_keeps_reporting_closed() {
            let runtime = build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut resources = IoResources::default();

            let quiesced = register_stream(&mut resources);
            resources
                .begin_quiesce(quiesced, QuiesceIntent::Close)
                .expect("failed to begin close");
            assert!(matches!(resources.finish_quiesce(quiesced), Ok(QuiesceOutcome::Closed)));
            assert_eq!(
                resources
                    .lifecycle(quiesced)
                    .unwrap(),
                ResourceLifecycle::Closed
            );

            let failed = register_stream(&mut resources);
            assert_eq!(
                failed
                    .data()
                    .slot(),
                quiesced
                    .data()
                    .slot()
            );
            let lease = resources
                .try_lease_transport(failed)
                .expect("failed to create outstanding lease");
            resources
                .begin_quiesce(failed, QuiesceIntent::Close)
                .expect("failed to begin close");
            assert!(
                resources
                    .finish_quiesce(failed)
                    .is_err()
            );
            drop(lease);
            resources
                .try_close_failed(failed)
                .expect("unique failed resource did not close");

            let reused = register_stream(&mut resources);
            assert_eq!(
                reused
                    .data()
                    .slot(),
                quiesced
                    .data()
                    .slot()
            );
            for closed in [quiesced, failed] {
                assert_eq!(
                    resources
                        .lifecycle(closed)
                        .unwrap(),
                    ResourceLifecycle::Closed
                );
            }
            assert_eq!(
                resources
                    .lifecycle(reused)
                    .unwrap(),
                ResourceLifecycle::Active
            );
        }

        /// Given a closed stream key, when its slot is reused, then task reservation still rejects the stale key.
        #[test]
        fn stale_task_reservation_does_not_affect_the_replacement_root() {
            // Given
            let runtime = build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut resources = IoResources::default();
            let original = register_stream(&mut resources);
            let source = resources
                .source(original)
                .unwrap();
            resources
                .begin_quiesce(original, QuiesceIntent::Close)
                .unwrap();
            assert!(matches!(resources.finish_quiesce(original), Ok(QuiesceOutcome::Closed)));
            let replacement = register_stream(&mut resources);

            // When / Then
            assert!(matches!(
                resources.try_reserve_task(TaskMetadata::new(source, IoTaskKind::Transport)),
                Err(TrackTaskError::Resource)
            ));
            let replacement_source = resources
                .source(replacement)
                .unwrap();
            assert!(
                resources
                    .try_reserve_task(TaskMetadata::new(replacement_source, IoTaskKind::Transport))
                    .is_ok()
            );
            assert_eq!(resources.tracked_task_count(), 0);
        }
    }

    mod continuation {
        use std::future::pending;
        use std::os::unix::net::UnixStream as StdUnixStream;

        use tokio::net::UnixStream;
        use tokio::task::{JoinSet, LocalSet};

        use super::super::*;
        use crate::flow::data_entry_receiver::{TryDataEntry, data_entry};
        use crate::flow::resource_flow_producer::ResourceFlowProducer;
        use crate::flow::write_protocol::TerminalCause;
        use crate::runtime_startup::build_current_thread;

        fn tokio_stream(stream: StdUnixStream) -> UnixStream {
            stream
                .set_nonblocking(true)
                .expect("failed to make test stream nonblocking");
            UnixStream::from_std(stream).expect("failed to create Tokio test stream")
        }

        #[test]
        fn failed_close_preserves_live_task_and_unique_root_barriers() {
            let runtime = build_current_thread().expect("failed to build test runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let (stream, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
                let mut resources = IoResources::default();
                let resource = resources
                    .try_register(UnregisteredResource::stream(tokio_stream(stream)))
                    .expect("failed to register failed-close stream");
                let source = resources
                    .source(resource)
                    .expect("resource disappeared");
                let lease = resources
                    .try_lease_transport(resource)
                    .expect("failed to lease failed-close stream");

                let metadata = TaskMetadata::new(source, IoTaskKind::Transport);
                resources
                    .try_reserve_task(metadata)
                    .unwrap_or_else(|_| panic!("failed to reserve failed-close task"));
                let mut tasks = JoinSet::new();
                let handle = tasks.spawn_local(async { pending::<IoTaskExit>().await });
                let task = handle.id();
                resources.track_reserved_task(task, metadata);
                resources.fault_source(source, ResourceFault::ProtocolViolation);

                assert!(matches!(
                    resources.try_close_failed(resource),
                    Err(ResourceOperationError::TaskBarrierPending)
                ));

                handle.abort();
                let error = match tasks
                    .join_next_with_id()
                    .await
                    .expect("failed-close task vanished")
                {
                    Ok(_) => panic!("aborted failed-close task succeeded"),
                    Err(error) => error,
                };
                resources
                    .observe_task_failure(error.id(), TaskFailure::Cancelled)
                    .expect("failed-close task failure was not observed");
                assert!(matches!(
                    resources.try_close_failed(resource),
                    Err(ResourceOperationError::InvariantOutstandingLease)
                ));

                drop(lease);
                resources
                    .try_close_failed(resource)
                    .expect("unique failed resource did not close");
                assert_eq!(
                    resources
                        .lifecycle(resource)
                        .unwrap(),
                    ResourceLifecycle::Closed
                );
            }));
        }

        #[test]
        fn failed_close_waits_for_terminal_fences() {
            let runtime = build_current_thread().expect("failed to build test runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let (stream, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
                let mut resources = IoResources::default();
                let resource = resources
                    .try_register(UnregisteredResource::stream(tokio_stream(stream)))
                    .expect("failed to register terminal-fence stream");
                let source = resources
                    .source(resource)
                    .expect("resource disappeared");
                let (data, mut receiver) = data_entry();
                let mut producer = ResourceFlowProducer::new(source, data);
                producer
                    .report_write(1)
                    .await
                    .expect("failed to publish terminal-fence data");
                let exit = IoTaskExit::new(source, producer.write_fence(TerminalCause::Drained));

                let metadata = TaskMetadata::new(source, IoTaskKind::Transport);
                resources
                    .try_reserve_task(metadata)
                    .unwrap_or_else(|_| panic!("failed to reserve terminal-fence task"));
                let mut tasks = JoinSet::new();
                let handle = tasks.spawn_local(async move { exit });
                let task = handle.id();
                resources.track_reserved_task(task, metadata);
                let (joined, exit) = tasks
                    .join_next_with_id()
                    .await
                    .expect("terminal-fence task vanished")
                    .unwrap_or_else(|_| panic!("terminal-fence task failed"));
                let ObservedTaskExit::Current = resources
                    .observe_task_exit(joined, exit)
                    .expect("terminal-fence exit was not observed")
                else {
                    panic!("terminal-fence exit became stale");
                };
                assert!(
                    resources
                        .entries
                        .get(resource)
                        .unwrap()
                        .flow
                        .as_ref()
                        .unwrap()
                        .terminal_pending()
                );
                resources.fault_source(source, ResourceFault::ProtocolViolation);
                assert!(matches!(
                    resources.try_close_failed(resource),
                    Err(ResourceOperationError::TaskBarrierPending)
                ));

                let TryDataEntry::Ready(fact) = receiver.try_recv_entry() else {
                    panic!("terminal-fence data disappeared");
                };
                assert!(
                    resources
                        .observe_data(fact)
                        .expect("terminal-fence data was rejected")
                        .is_some_and(|terminal_ready| terminal_ready)
                );
                resources
                    .try_close_failed(resource)
                    .expect("failed resource did not close after terminal fence");
            }));
        }
    }
}
