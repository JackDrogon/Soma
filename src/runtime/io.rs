use std::alloc::AllocError;
use std::io;
use std::ops::Deref;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd, RawFd};
use std::rc::Rc;

use tokio::io::unix::AsyncFd;
use tokio::net::{UnixListener, UnixStream};

use crate::ipc::owned::{AcceptedConnection, PeerCredentials};
use crate::mux::model::ClientKey;
use crate::mux::{PaneId, SessionId, WindowId};

use super::fd::{FdClass, classify};
use super::flow::{
    CoreFlowState, DataFact, ExitObservation, FlowProtocolError, IoTaskExit, ResourceEpoch, TaskResiduals,
    TransportProgress,
};
use super::identity::{IoEpoch, JobId, ResourceId};
use super::slots::ResourceSlots;
use super::witness::{Descriptor, JoinDebt, Lifetime, Tracked};

pub(crate) type TaskId = tokio::task::Id;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum ModelLink {
    Role,
    Client(ResourceId),
    Session(SessionId),
    Window(WindowId),
    Pane(PaneId),
    Job(JobId),
    File(core::ffi::c_int),
    Control(ClientKey),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum QuiesceIntent {
    Suspend,
    Close,
    Handoff,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ResourceFault {
    OutstandingLease,
    TaskFailed(TaskFailure),
    ProtocolViolation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TaskFailure {
    Cancelled,
    Panicked,
    JoinError,
    Shutdown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ResourceLifecycle {
    Active,
    Quiescing(QuiesceIntent),
    Suspended,
    Closed,
    Faulted(ResourceFault),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ResourceBarrierState {
    Pending,
    Ready,
    Faulted(ResourceFault),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ResourceKind {
    Stream,
    Listener,
    PollableFd,
    ImmediateFd,
}

/// A descriptor the role owns but has not registered yet.
///
/// Each variant carries the census witness for its descriptor, so the count
/// follows the descriptor through registration, a rejected admission that
/// hands it back, and eventual close.
#[derive(Debug)]
pub(crate) enum UnregisteredResource {
    Accepted(AcceptedConnection),
    Stream(Descriptor<UnixStream>),
    Listener(Descriptor<UnixListener>),
    Fd(Descriptor<OwnedFd>),
}

impl UnregisteredResource {
    /// A connected socket the role now owns. Tokio registers it with the
    /// reactor as it is built and keeps it registered for its whole life, so
    /// the registration is witnessed together with the descriptor.
    pub(crate) fn stream(stream: UnixStream) -> Self {
        Self::Stream(Descriptor::registered(stream))
    }

    pub(crate) fn listener(listener: UnixListener) -> Self {
        Self::Listener(Descriptor::registered(listener))
    }

    /// A raw descriptor, which registers only when a task builds an `AsyncFd`
    /// over it -- and never at all when it is an immediate descriptor.
    pub(crate) fn fd(descriptor: OwnedFd) -> Self {
        Self::Fd(Descriptor::owned(descriptor))
    }
}

#[derive(Debug)]
pub(crate) enum ResourceRegistrationError {
    Classification {
        error: io::Error,
        resource: Descriptor<OwnedFd>,
    },
    RootStorageUnavailable,
    StorageUnavailable(UnregisteredResource),
}

impl ResourceRegistrationError {
    pub(crate) fn into_resource(self) -> Option<UnregisteredResource> {
        match self {
            Self::Classification {
                resource,
                ..
            } => Some(UnregisteredResource::Fd(resource)),
            Self::RootStorageUnavailable => None,
            Self::StorageUnavailable(resource) => Some(resource),
        }
    }
}

#[derive(Debug)]
pub(crate) enum ResourceOperationError {
    MissingResource,
    WrongResourceKind,
    InvalidLifecycle(ResourceLifecycle),
    ResourceBusy,
    TaskBarrierPending,
    EpochExhausted,
    Registration(io::Error),
    InvariantOutstandingLease,
}

/// A descriptor the resource table has released to a new owner.
///
/// Handing a descriptor off is not closing it, so each variant keeps carrying
/// the census witness; the count falls only when the new owner drops it.
pub(crate) enum HandoffEndpoint {
    Stream(Descriptor<UnixStream>),
    Listener(Descriptor<UnixListener>),
    PollableFd(Descriptor<OwnedFd>),
    ImmediateFd(Descriptor<OwnedFd>),
}

pub(crate) enum QuiesceOutcome {
    Suspended,
    Closed,
    HandedOff(HandoffEndpoint),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum IoTaskKind {
    Transport,
    ListenerAccept,
    Pollable,
    TtyActive,
    TtyRestore,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct TaskMetadata {
    source: ResourceEpoch,
    kind: IoTaskKind,
}

impl TaskMetadata {
    pub(crate) const fn new(source: ResourceEpoch, kind: IoTaskKind) -> Self {
        Self {
            source,
            kind,
        }
    }

    pub(crate) const fn source(self) -> ResourceEpoch {
        self.source
    }

    pub(crate) const fn kind(self) -> IoTaskKind {
        self.kind
    }
}

pub(crate) enum TrackTaskError {
    DuplicateTask(TaskMetadata),
    StorageUnavailable(TaskMetadata),
    Resource(ResourceOperationError, TaskMetadata),
}

#[derive(Debug)]
pub(crate) enum ObserveTaskError {
    UnknownTask,
    MismatchedExit {
        expected: ResourceEpoch,
        actual: ResourceEpoch,
    },
    ProtocolViolation {
        source: ResourceEpoch,
        error: FlowProtocolError,
    },
}

pub(crate) enum ObservedTaskExit {
    Current {
        metadata: TaskMetadata,
        terminal_ready: bool,
    },
    Stale(TaskMetadata),
}

pub(crate) struct DataObservation {
    pub(crate) source: ResourceEpoch,
    pub(crate) terminal_ready: bool,
}

/// The admission steps that production code only fails on allocator pressure.
/// Tests arm one at a time to reach the rollback paths deterministically.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AdmissionStage {
    Registration,
    TaskReservation,
}

pub(crate) struct IoResources {
    entries: ResourceSlots<ResourceEntry>,
    tasks: Vec<TrackedTask>,
    #[cfg(test)]
    injected_failure: Option<AdmissionStage>,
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

impl Default for IoResources {
    fn default() -> Self {
        Self {
            entries: ResourceSlots::default(),
            tasks: Vec::new(),
            #[cfg(test)]
            injected_failure: None,
        }
    }
}

impl IoResources {
    pub(crate) fn try_register(
        &mut self,
        resource: UnregisteredResource,
        model: ModelLink,
    ) -> Result<ResourceId, ResourceRegistrationError> {
        let entry = ResourceEntry::try_new(resource, model)?;
        #[cfg(test)]
        if self.take_injected_failure(AdmissionStage::Registration) {
            return Err(ResourceRegistrationError::StorageUnavailable(entry.into_resource()));
        }
        let resource = self
            .entries
            .try_reserve(entry)
            .map_err(|entry| ResourceRegistrationError::StorageUnavailable(entry.into_resource()))?;
        let entry = self
            .entries
            .get_mut(resource)
            .expect("newly registered resource disappeared");
        entry.flow = Some(CoreFlowState::new(entry.source(resource)));
        Ok(resource)
    }

    pub(crate) fn source(&self, resource: ResourceId) -> Result<ResourceEpoch, ResourceOperationError> {
        self.entries
            .get(resource)
            .map(|entry| entry.source(resource))
            .ok_or(ResourceOperationError::MissingResource)
    }

    pub(crate) fn model(&self, resource: ResourceId) -> Result<ModelLink, ResourceOperationError> {
        self.entries
            .get(resource)
            .map(|entry| entry.model)
            .ok_or(ResourceOperationError::MissingResource)
    }

    pub(crate) fn credentials(
        &self,
        resource: ResourceId,
    ) -> Result<Option<PeerCredentials>, ResourceOperationError> {
        self.entries
            .get(resource)
            .map(|entry| entry.credentials)
            .ok_or(ResourceOperationError::MissingResource)
    }

    pub(crate) fn kind(&self, resource: ResourceId) -> Result<ResourceKind, ResourceOperationError> {
        self.entries
            .get(resource)
            .map(ResourceEntry::kind)
            .ok_or(ResourceOperationError::MissingResource)
    }

    pub(crate) fn descriptor(&self, resource: ResourceId) -> Result<BorrowedFd<'_>, ResourceOperationError> {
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

    pub(crate) fn lifecycle(&self, resource: ResourceId) -> Result<ResourceLifecycle, ResourceOperationError> {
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

    pub(crate) fn try_lease_transport(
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
    pub(crate) fn try_borrow_stream(&self, resource: ResourceId) -> Result<CoreStream, ResourceOperationError> {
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

    pub(crate) fn try_lease_pollable(
        &self,
        resource: ResourceId,
    ) -> Result<PollableTaskResource, ResourceOperationError> {
        self.pollable_registration(resource, FdLease::borrow)
    }

    /// The same reactor registration for an owner the role core polls itself
    /// (a fused endpoint). It pins the root exactly like a task lease, so the
    /// root cannot close under it, but no task holds it: it is witnessed as a
    /// registration only, never as a lease waiting for a task to join.
    pub(crate) fn try_register_polled(
        &self,
        resource: ResourceId,
    ) -> Result<PollableTaskResource, ResourceOperationError> {
        self.pollable_registration(resource, FdLease::borrow_for_core)
    }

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
        let registration = AsyncFd::new(borrow(descriptor)).map_err(ResourceOperationError::Registration)?;
        Ok(PollableTaskResource {
            registration,
            registered: Lifetime::begin(Tracked::Registration),
        })
    }

    pub(crate) fn try_lease_tty_restore(
        &self,
        resource: ResourceId,
    ) -> Result<TtyRestoreResource, ResourceOperationError> {
        let entry = self
            .entries
            .get(resource)
            .ok_or(ResourceOperationError::MissingResource)?;
        if !matches!(entry.lifecycle, ResourceLifecycle::Quiescing(_)) {
            return Err(ResourceOperationError::InvalidLifecycle(entry.lifecycle));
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
        Ok(TtyRestoreResource {
            lease: FdLease::borrow(descriptor),
        })
    }

    pub(crate) fn transport_progress(
        &self,
        resource: ResourceId,
    ) -> Result<Rc<TransportProgress>, ResourceOperationError> {
        self.entries
            .get(resource)
            .map(|entry| Rc::clone(&entry.transport_progress))
            .ok_or(ResourceOperationError::MissingResource)
    }

    pub(crate) fn has_task(&self, source: ResourceEpoch) -> bool {
        self.tasks
            .iter()
            .any(|tracked| {
                tracked
                    .metadata
                    .source
                    == source
            })
    }

    pub(crate) fn barrier_state(
        &self,
        source: ResourceEpoch,
    ) -> Result<ResourceBarrierState, ResourceOperationError> {
        let entry = self
            .entries
            .get(source.resource())
            .ok_or(ResourceOperationError::MissingResource)?;
        if entry.source(source.resource()) != source {
            return Err(ResourceOperationError::MissingResource);
        }
        if let ResourceLifecycle::Faulted(fault) = entry.lifecycle {
            return Ok(ResourceBarrierState::Faulted(fault));
        }
        if entry
            .flow
            .as_ref()
            .is_some_and(CoreFlowState::terminal_ready)
        {
            return Ok(ResourceBarrierState::Ready);
        }
        Ok(ResourceBarrierState::Pending)
    }

    pub(crate) fn try_track_task(&mut self, task: TaskId, metadata: TaskMetadata) -> Result<(), TrackTaskError> {
        self.try_reserve_task(metadata)?;
        if self
            .tasks
            .iter()
            .any(|tracked| tracked.task == task)
        {
            return Err(TrackTaskError::DuplicateTask(metadata));
        }
        self.tasks
            .push(TrackedTask::incur(task, metadata));
        Ok(())
    }

    pub(crate) fn try_reserve_task(&mut self, metadata: TaskMetadata) -> Result<(), TrackTaskError> {
        let entry = self
            .entries
            .get(
                metadata
                    .source
                    .resource(),
            )
            .ok_or_else(|| TrackTaskError::Resource(ResourceOperationError::MissingResource, metadata))?;
        if entry.source(
            metadata
                .source
                .resource(),
        ) != metadata.source
        {
            return Err(TrackTaskError::Resource(ResourceOperationError::MissingResource, metadata));
        }
        if !entry.accepts_task(metadata.kind) {
            return Err(TrackTaskError::Resource(
                ResourceOperationError::InvalidLifecycle(entry.lifecycle),
                metadata,
            ));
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
            return Err(TrackTaskError::Resource(ResourceOperationError::ResourceBusy, metadata));
        }
        #[cfg(test)]
        if self.take_injected_failure(AdmissionStage::TaskReservation) {
            return Err(TrackTaskError::StorageUnavailable(metadata));
        }
        self.tasks
            .try_reserve(1)
            .map_err(|_| TrackTaskError::StorageUnavailable(metadata))?;
        Ok(())
    }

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

    pub(crate) fn task_metadata(&self, task: TaskId) -> Option<TaskMetadata> {
        self.tasks
            .iter()
            .find_map(|tracked| (tracked.task == task).then_some(tracked.metadata))
    }

    pub(crate) fn tracked_task_count(&self) -> usize {
        self.tasks
            .len()
    }

    pub(crate) fn observe_task_exit(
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
            return Err(ObserveTaskError::MismatchedExit {
                expected: metadata.source,
                actual: actual_source,
            });
        }
        let Some(entry) = self
            .entries
            .get_mut(
                metadata
                    .source
                    .resource(),
            )
        else {
            return Ok(ObservedTaskExit::Stale(metadata));
        };
        if entry.source(
            metadata
                .source
                .resource(),
        ) != metadata.source
        {
            return Ok(ObservedTaskExit::Stale(metadata));
        }
        if metadata.kind == IoTaskKind::TtyRestore {
            entry.residuals = exit.into_residuals();
            return Ok(ObservedTaskExit::Current {
                metadata,
                terminal_ready: true,
            });
        }
        let flow = entry
            .flow
            .as_mut()
            .expect("registered resource has no flow state");
        match flow.observe_exit(exit) {
            Ok(ExitObservation::Current {
                residuals,
                terminal_ready,
            }) => {
                entry.residuals = residuals;
                Ok(ObservedTaskExit::Current {
                    metadata,
                    terminal_ready,
                })
            }
            Ok(ExitObservation::Stale) => Ok(ObservedTaskExit::Stale(metadata)),
            Err(error) => {
                entry.lifecycle = ResourceLifecycle::Faulted(ResourceFault::ProtocolViolation);
                Err(ObserveTaskError::ProtocolViolation {
                    source: metadata.source,
                    error,
                })
            }
        }
    }

    pub(crate) fn observe_task_failure(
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
            entry.lifecycle = if metadata.kind == IoTaskKind::TtyActive {
                ResourceLifecycle::Quiescing(QuiesceIntent::Close)
            } else {
                ResourceLifecycle::Faulted(ResourceFault::TaskFailed(failure))
            };
            return Ok((metadata, false));
        }
        Ok((metadata, true))
    }

    pub(crate) fn observe_data(
        &mut self,
        fact: DataFact,
    ) -> Result<Option<DataObservation>, (ResourceEpoch, FlowProtocolError)> {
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
            Ok(terminal_ready) => Ok(Some(DataObservation {
                source,
                terminal_ready,
            })),
            Err(error) => {
                entry.lifecycle = ResourceLifecycle::Faulted(ResourceFault::ProtocolViolation);
                Err((source, error))
            }
        }
    }

    fn fault_source(&mut self, source: ResourceEpoch, fault: ResourceFault) {
        if let Some(entry) = self
            .entries
            .get_mut(source.resource())
            && entry.source(source.resource()) == source
        {
            entry.lifecycle = ResourceLifecycle::Faulted(fault);
        }
    }

    pub(crate) fn take_task_residuals(
        &mut self,
        resource: ResourceId,
    ) -> Result<TaskResiduals, ResourceOperationError> {
        let entry = self
            .entries
            .get_mut(resource)
            .ok_or(ResourceOperationError::MissingResource)?;
        if entry
            .flow
            .as_ref()
            .is_some_and(CoreFlowState::terminal_pending)
        {
            return Err(ResourceOperationError::TaskBarrierPending);
        }
        Ok(std::mem::take(&mut entry.residuals))
    }

    pub(crate) fn begin_quiesce(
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
            return Err(ResourceOperationError::InvalidLifecycle(entry.lifecycle));
        }
        entry.lifecycle = ResourceLifecycle::Quiescing(intent);
        Ok(())
    }

    pub(crate) fn finish_quiesce(
        &mut self,
        resource: ResourceId,
    ) -> Result<QuiesceOutcome, ResourceOperationError> {
        let entry = self
            .entries
            .get(resource)
            .ok_or(ResourceOperationError::MissingResource)?;
        let source = entry.source(resource);
        let ResourceLifecycle::Quiescing(intent) = entry.lifecycle else {
            return Err(ResourceOperationError::InvalidLifecycle(entry.lifecycle));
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
            || !entry
                .residuals
                .is_empty()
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
                        .take(resource),
                );
                Ok(QuiesceOutcome::Closed)
            }
            QuiesceIntent::Handoff => {
                let root = entry
                    .root
                    .take()
                    .expect("active resource has no owned root");
                match root.try_into_handoff() {
                    // The endpoint now belongs to its new owner; the entry
                    // holds nothing, so its slot is released like a close's.
                    Ok(endpoint) => {
                        drop(
                            self.entries
                                .take(resource),
                        );
                        Ok(QuiesceOutcome::HandedOff(endpoint))
                    }
                    Err(root) => {
                        entry.root = Some(root);
                        entry.lifecycle = ResourceLifecycle::Faulted(ResourceFault::OutstandingLease);
                        Err(ResourceOperationError::InvariantOutstandingLease)
                    }
                }
            }
        }
    }

    pub(crate) fn try_close_failed(&mut self, resource: ResourceId) -> Result<(), ResourceOperationError> {
        let entry = self
            .entries
            .get(resource)
            .ok_or(ResourceOperationError::MissingResource)?;
        let source = entry.source(resource);
        if !matches!(entry.lifecycle, ResourceLifecycle::Faulted(_)) {
            return Err(ResourceOperationError::InvalidLifecycle(entry.lifecycle));
        }
        if self.has_task(source)
            || entry
                .flow
                .as_ref()
                .is_some_and(CoreFlowState::terminal_pending)
            || !entry
                .residuals
                .is_empty()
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
                .take(resource),
        );
        Ok(())
    }

    pub(crate) fn resume(&mut self, resource: ResourceId) -> Result<ResourceEpoch, ResourceOperationError> {
        let entry = self
            .entries
            .get_mut(resource)
            .ok_or(ResourceOperationError::MissingResource)?;
        if entry.lifecycle != ResourceLifecycle::Suspended {
            return Err(ResourceOperationError::InvalidLifecycle(entry.lifecycle));
        }
        entry.epoch = entry
            .epoch
            .checked_next()
            .ok_or(ResourceOperationError::EpochExhausted)?;
        entry.lifecycle = ResourceLifecycle::Active;
        entry.flow = Some(CoreFlowState::new(entry.source(resource)));
        Ok(entry.source(resource))
    }

    fn active_entry(&self, resource: ResourceId) -> Result<&ResourceEntry, ResourceOperationError> {
        let entry = self
            .entries
            .get(resource)
            .ok_or(ResourceOperationError::MissingResource)?;
        if entry.lifecycle != ResourceLifecycle::Active {
            return Err(ResourceOperationError::InvalidLifecycle(entry.lifecycle));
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
    #[cfg(any(test, soma_internal_resource_probe))]
    pub(crate) fn census(&self, census: &mut super::census::ResourceCensus) {
        census.add_tracked_tasks(
            self.tasks
                .len(),
        );
        census.cover(super::census::OwnerFamily::Resources);
    }

    #[cfg(test)]
    pub(crate) fn fail_next_admission_for_test(&mut self, stage: AdmissionStage) {
        self.injected_failure = Some(stage);
    }

    #[cfg(test)]
    fn take_injected_failure(&mut self, stage: AdmissionStage) -> bool {
        if self.injected_failure != Some(stage) {
            return false;
        }
        self.injected_failure = None;
        true
    }

    #[cfg(test)]
    pub(crate) fn advance_epoch_for_test(
        &mut self,
        resource: ResourceId,
    ) -> Result<ResourceEpoch, ResourceOperationError> {
        let entry = self
            .entries
            .get_mut(resource)
            .ok_or(ResourceOperationError::MissingResource)?;
        entry.epoch = entry
            .epoch
            .checked_next()
            .ok_or(ResourceOperationError::EpochExhausted)?;
        let source = entry.source(resource);
        entry.flow = Some(CoreFlowState::new(source));
        Ok(source)
    }
}

struct ResourceEntry {
    root: Option<ResourceRoot>,
    kind: ResourceKind,
    credentials: Option<PeerCredentials>,
    model: ModelLink,
    lifecycle: ResourceLifecycle,
    epoch: IoEpoch,
    flow: Option<CoreFlowState>,
    residuals: TaskResiduals,
    transport_progress: Rc<TransportProgress>,
}

impl ResourceEntry {
    fn try_new(resource: UnregisteredResource, model: ModelLink) -> Result<Self, ResourceRegistrationError> {
        let (root, kind, credentials) = match resource {
            UnregisteredResource::Accepted(connection) => {
                let (stream, credentials) = connection.into_parts();
                (ResourceRoot::Stream(Rooted::share(stream)?), ResourceKind::Stream, Some(credentials))
            }
            UnregisteredResource::Stream(stream) => {
                (ResourceRoot::Stream(Rooted::share(stream)?), ResourceKind::Stream, None)
            }
            UnregisteredResource::Listener(listener) => {
                (ResourceRoot::Listener(Rooted::share(listener)?), ResourceKind::Listener, None)
            }
            UnregisteredResource::Fd(descriptor) => match classify(descriptor.as_raw_fd()) {
                Ok(FdClass::Pollable) => {
                    (ResourceRoot::Pollable(Rooted::share(descriptor)?), ResourceKind::PollableFd, None)
                }
                Ok(FdClass::Immediate(_)) => {
                    (ResourceRoot::Immediate(Rooted::new(descriptor)), ResourceKind::ImmediateFd, None)
                }
                Err(error) => {
                    return Err(ResourceRegistrationError::Classification {
                        error,
                        resource: descriptor,
                    });
                }
            },
        };
        Ok(Self {
            root: Some(root),
            kind,
            credentials,
            model,
            lifecycle: ResourceLifecycle::Active,
            epoch: IoEpoch::INITIAL,
            flow: None,
            residuals: TaskResiduals::default(),
            transport_progress: Rc::new(TransportProgress::default()),
        })
    }

    fn source(&self, resource: ResourceId) -> ResourceEpoch {
        ResourceEpoch::new(resource, self.epoch)
    }

    fn kind(&self) -> ResourceKind {
        self.kind
    }

    fn accepts_task(&self, kind: IoTaskKind) -> bool {
        match (
            kind,
            self.lifecycle,
            self.root
                .as_ref(),
        ) {
            (IoTaskKind::Transport, ResourceLifecycle::Active, Some(ResourceRoot::Stream(_)))
            | (IoTaskKind::ListenerAccept, ResourceLifecycle::Active, Some(ResourceRoot::Listener(_)))
            | (IoTaskKind::Pollable, ResourceLifecycle::Active, Some(ResourceRoot::Pollable(_)))
            | (IoTaskKind::TtyActive, ResourceLifecycle::Active, Some(ResourceRoot::Pollable(_)))
            | (IoTaskKind::TtyRestore, ResourceLifecycle::Quiescing(_), Some(ResourceRoot::Pollable(_))) => true,
            _ => false,
        }
    }

    fn into_resource(self) -> UnregisteredResource {
        match self
            .root
            .expect("unregistered entry has no root")
        {
            ResourceRoot::Stream(stream) => {
                let stream = Rc::into_inner(stream)
                    .expect("unregistered stream was leased")
                    .into_descriptor();
                match self.credentials {
                    Some(credentials) => {
                        UnregisteredResource::Accepted(AcceptedConnection::from_parts(stream, credentials))
                    }
                    None => UnregisteredResource::Stream(stream),
                }
            }
            ResourceRoot::Listener(listener) => UnregisteredResource::Listener(
                Rc::into_inner(listener)
                    .expect("unregistered listener was leased")
                    .into_descriptor(),
            ),
            ResourceRoot::Pollable(descriptor) => UnregisteredResource::Fd(
                Rc::into_inner(descriptor)
                    .expect("unregistered descriptor was leased")
                    .into_descriptor(),
            ),
            ResourceRoot::Immediate(root) => UnregisteredResource::Fd(root.into_descriptor()),
        }
    }
}

/// A descriptor that is a resource root, carrying the census witness for the
/// root itself.
///
/// The witness lives here, inside the allocation the root shares with its
/// leases, rather than in the table entry that points at it. That is the whole
/// difference between the two questions the gate asks: the entry can be
/// dropped while a borrower still holds the allocation, and a root nobody can
/// reach any more is precisely a root that was never released.
struct Rooted<T> {
    descriptor: Descriptor<T>,
    #[expect(dead_code, reason = "the witness is the point; it is never read")]
    root: Lifetime,
}

impl<T> Rooted<T> {
    fn new(descriptor: Descriptor<T>) -> Self {
        Self {
            descriptor,
            root: Lifetime::begin(Tracked::Root),
        }
    }

    /// A root in the shared allocation its leases will point at.
    fn share(descriptor: Descriptor<T>) -> Result<Rc<Self>, ResourceRegistrationError> {
        Rc::try_new(Self::new(descriptor))
            .map_err(|AllocError| ResourceRegistrationError::RootStorageUnavailable)
    }

    /// Stop being a root while the descriptor itself lives on, which is what a
    /// handoff and a rolled-back admission both do.
    fn into_descriptor(self) -> Descriptor<T> {
        self.descriptor
    }
}

impl<T> Deref for Rooted<T> {
    type Target = Descriptor<T>;

    fn deref(&self) -> &Descriptor<T> {
        &self.descriptor
    }
}

enum ResourceRoot {
    Stream(Rc<Rooted<UnixStream>>),
    Listener(Rc<Rooted<UnixListener>>),
    Pollable(Rc<Rooted<OwnedFd>>),
    Immediate(Rooted<OwnedFd>),
}

impl ResourceRoot {
    fn is_unique(&self) -> bool {
        match self {
            Self::Stream(root) => Rc::strong_count(root) == 1,
            Self::Listener(root) => Rc::strong_count(root) == 1,
            Self::Pollable(root) => Rc::strong_count(root) == 1,
            Self::Immediate(_) => true,
        }
    }

    fn try_into_handoff(self) -> Result<HandoffEndpoint, Self> {
        match self {
            Self::Stream(root) => Rc::try_unwrap(root)
                .map(|root| HandoffEndpoint::Stream(root.into_descriptor()))
                .map_err(Self::Stream),
            Self::Listener(root) => Rc::try_unwrap(root)
                .map(|root| HandoffEndpoint::Listener(root.into_descriptor()))
                .map_err(Self::Listener),
            Self::Pollable(root) => Rc::try_unwrap(root)
                .map(|root| HandoffEndpoint::PollableFd(root.into_descriptor()))
                .map_err(Self::Pollable),
            Self::Immediate(root) => Ok(HandoffEndpoint::ImmediateFd(root.into_descriptor())),
        }
    }
}

enum TransportLease {
    Stream(Rc<Rooted<UnixStream>>),
    Listener(Rc<Rooted<UnixListener>>),
}

pub(crate) struct TransportTaskResource {
    lease: TransportLease,
    /// Witnessed on the borrower, so a task that forgot to drop its lease
    /// stays visible even after the table that handed it out is gone.
    #[expect(dead_code, reason = "the witness is the point; it is never read")]
    leased: Lifetime,
}

impl TransportTaskResource {
    pub(crate) fn stream(&self) -> Option<&UnixStream> {
        match &self.lease {
            TransportLease::Stream(stream) => Some(stream.get()),
            TransportLease::Listener(_) => None,
        }
    }

    pub(crate) fn listener(&self) -> Option<&UnixListener> {
        match &self.lease {
            TransportLease::Stream(_) => None,
            TransportLease::Listener(listener) => Some(listener.get()),
        }
    }
}

/// A stream root the role core polls itself. It carries no witness of its own:
/// it is no lease, and a Tokio stream registered with the reactor when it was
/// built, which the root's descriptor already witnesses -- another
/// registration here would count that one registration twice.
pub(crate) struct CoreStream(Rc<Rooted<UnixStream>>);

impl CoreStream {
    pub(crate) fn get(&self) -> &UnixStream {
        self.0
            .get()
    }
}

pub(crate) struct FdLease {
    root: Rc<Rooted<OwnedFd>>,
    /// Witnessed on the borrower for the same reason as a transport lease: the
    /// root can stop being reachable while this is still holding it open.
    /// `None` for a registration the core polls itself, which no task holds.
    #[expect(dead_code, reason = "the witness is the point; it is never read")]
    leased: Option<Lifetime>,
}

impl FdLease {
    fn borrow(root: &Rc<Rooted<OwnedFd>>) -> Self {
        Self {
            root: Rc::clone(root),
            leased: Some(Lifetime::begin(Tracked::Lease)),
        }
    }

    fn borrow_for_core(root: &Rc<Rooted<OwnedFd>>) -> Self {
        Self {
            root: Rc::clone(root),
            leased: None,
        }
    }
}

impl AsRawFd for FdLease {
    fn as_raw_fd(&self) -> RawFd {
        self.root
            .as_raw_fd()
    }
}

impl AsFd for FdLease {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.root
            .as_fd()
    }
}

pub(crate) struct PollableTaskResource {
    pub(crate) registration: AsyncFd<FdLease>,
    /// The `AsyncFd` above *is* the reactor registration, so this witnesses it
    /// for exactly as long as it exists -- never inferred from the task that
    /// happens to hold it.
    #[expect(dead_code, reason = "the witness is the point; it is never read")]
    registered: Lifetime,
}

pub(crate) struct TtyRestoreResource {
    lease: FdLease,
}

impl TtyRestoreResource {
    pub(crate) fn as_fd(&self) -> BorrowedFd<'_> {
        self.lease
            .as_fd()
    }
}

impl PollableTaskResource {
    pub(crate) fn as_fd(&self) -> BorrowedFd<'_> {
        self.registration
            .get_ref()
            .as_fd()
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::future::pending;
    use std::os::fd::{AsFd, AsRawFd, OwnedFd};
    use std::os::unix::net::UnixStream as StdUnixStream;

    use tokio::task::{JoinSet, LocalSet};

    use nix::pty::openpty;
    use nix::sys::termios::tcgetattr;

    use super::*;
    use crate::runtime::build_current_thread;
    use crate::runtime::flow::{ResourceFlowProducer, TaskResiduals, TerminalCause, data_entry};
    use crate::terminal::tty_driver::{RestorePlan, TtyRestore, set_nonblocking};

    fn tokio_stream(stream: StdUnixStream) -> UnixStream {
        stream
            .set_nonblocking(true)
            .expect("failed to make test stream nonblocking");
        UnixStream::from_std(stream).expect("failed to create Tokio test stream")
    }

    fn task_exit(source: ResourceEpoch) -> IoTaskExit {
        let (sender, _receiver) = data_entry();
        let producer = ResourceFlowProducer::new(source, sender);
        IoTaskExit::new(
            source,
            producer.read_fence(TerminalCause::Drained),
            producer.write_fence(TerminalCause::Drained),
            TaskResiduals::default(),
        )
    }

    #[test]
    fn resource_ownership_join_is_the_handoff_barrier() {
        let runtime = build_current_thread().expect("failed to build test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let (stream, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::stream(tokio_stream(stream)), ModelLink::Role)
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
                .begin_quiesce(resource, QuiesceIntent::Handoff)
                .expect("failed to begin handoff");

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
            let ObservedTaskExit::Current {
                metadata,
                ..
            } = resources
                .observe_task_exit(joined_task, exit)
                .expect("joined task did not release its barrier")
            else {
                panic!("current task exit was treated as stale");
            };
            assert_eq!(metadata.source(), source);
            assert_eq!(metadata.kind(), IoTaskKind::Transport);

            let QuiesceOutcome::HandedOff(HandoffEndpoint::Stream(stream)) = resources
                .finish_quiesce(resource)
                .expect("unique stream handoff failed")
            else {
                panic!("stream handoff returned the wrong endpoint kind");
            };
            assert!(stream.as_raw_fd() >= 0);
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
            .try_register(UnregisteredResource::stream(tokio_stream(stream)), ModelLink::Role)
            .expect("failed to register stream root");
        let _outstanding = resources
            .try_lease_transport(resource)
            .expect("failed to create outstanding lease");
        resources
            .begin_quiesce(resource, QuiesceIntent::Handoff)
            .expect("failed to begin handoff");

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
            .try_register(UnregisteredResource::fd(OwnedFd::from(descriptor)), ModelLink::Role)
            .expect("failed to register pollable descriptor");
        assert_eq!(
            resources
                .kind(resource)
                .unwrap(),
            ResourceKind::PollableFd
        );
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
            .try_register(UnregisteredResource::fd(descriptor), ModelLink::Role)
            .expect("failed to register immediate descriptor");

        assert_eq!(
            resources
                .kind(resource)
                .unwrap(),
            ResourceKind::ImmediateFd
        );
        assert!(matches!(
            resources.try_lease_pollable(resource),
            Err(ResourceOperationError::WrongResourceKind)
        ));
        resources
            .begin_quiesce(resource, QuiesceIntent::Handoff)
            .expect("failed to begin immediate handoff");
        let QuiesceOutcome::HandedOff(HandoffEndpoint::ImmediateFd(descriptor)) = resources
            .finish_quiesce(resource)
            .expect("immediate handoff failed")
        else {
            panic!("immediate handoff returned the wrong endpoint kind");
        };
        assert!(descriptor.as_raw_fd() >= 0);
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
                .try_register(UnregisteredResource::fd(OwnedFd::from(descriptor)), ModelLink::Role)
                .expect("failed to register pollable descriptor");
            let source = resources
                .source(resource)
                .unwrap();
            resources
                .begin_quiesce(resource, QuiesceIntent::Suspend)
                .expect("failed to enter quiescing state");

            let mut tasks = JoinSet::new();
            let metadata = TaskMetadata::new(source, IoTaskKind::TtyRestore);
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
                IoTaskKind::TtyRestore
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

    #[test]
    fn active_tty_panic_retains_root_for_tracked_restore() {
        let runtime = build_current_thread().expect("failed to build test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let pty = openpty(None, None).expect("failed to create TTY panic PTY");
            set_nonblocking(
                pty.slave
                    .as_fd(),
                true,
            )
            .expect("failed to make TTY panic PTY nonblocking");
            let saved_termios = tcgetattr(
                pty.slave
                    .as_fd(),
            )
            .expect("failed to read TTY panic termios");
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::fd(pty.slave), ModelLink::Role)
                .expect("failed to register TTY descriptor");
            let source = resources
                .source(resource)
                .unwrap();

            let mut tasks = JoinSet::new();
            let metadata = TaskMetadata::new(source, IoTaskKind::TtyActive);
            resources
                .try_reserve_task(metadata)
                .unwrap_or_else(|_| panic!("failed to reserve active TTY task"));
            let handle = tasks.spawn_local(async move {
                panic!("injected active TTY panic");
            });
            let task = handle.id();
            resources.track_reserved_task(task, metadata);
            let join_error = match tasks
                .join_next_with_id()
                .await
                .expect("active TTY task vanished")
            {
                Ok(_) => panic!("active TTY panic unexpectedly succeeded"),
                Err(error) => error,
            };
            assert!(join_error.is_panic());
            resources
                .observe_task_failure(task, TaskFailure::Panicked)
                .expect("active TTY panic was not observed");

            assert_eq!(
                resources
                    .lifecycle(resource)
                    .unwrap(),
                ResourceLifecycle::Quiescing(QuiesceIntent::Close),
            );
            let restore_lease = resources
                .try_lease_tty_restore(resource)
                .expect("panicked active TTY lost its retained root");
            assert!(
                restore_lease
                    .as_fd()
                    .as_raw_fd()
                    >= 0
            );
            let (data, _receiver) = data_entry();
            let restore = TtyRestore::new(
                source,
                restore_lease,
                RestorePlan {
                    saved_termios,
                    csr_format: None,
                    controls: Vec::new(),
                },
                ResourceFlowProducer::new(source, data),
            );
            let metadata = TaskMetadata::new(source, IoTaskKind::TtyRestore);
            resources
                .try_reserve_task(metadata)
                .unwrap_or_else(|_| panic!("failed to reserve restoration after active panic"));
            let restore_handle = tasks.spawn_local(restore.run());
            let restore_task = restore_handle.id();
            resources.track_reserved_task(restore_task, metadata);
            let (_, exit) = tasks
                .join_next_with_id()
                .await
                .expect("restore task vanished")
                .expect("restore task failed after active panic");
            assert!(matches!(
                resources.observe_task_exit(restore_task, exit),
                Ok(ObservedTaskExit::Current { .. })
            ));
            assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Closed)));
            drop(pty.master);
        }));
    }

    mod closed_slot {
        use std::os::unix::net::UnixStream as StdUnixStream;

        use super::super::*;
        use crate::runtime::build_current_thread;

        fn register_stream(resources: &mut IoResources) -> ResourceId {
            let (stream, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
            stream
                .set_nonblocking(true)
                .expect("failed to make test stream nonblocking");
            let stream = UnixStream::from_std(stream).expect("failed to create Tokio test stream");
            resources
                .try_register(UnregisteredResource::stream(stream), ModelLink::Role)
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
            assert_eq!(failed.slot(), quiesced.slot());
            let lease = resources
                .try_lease_transport(failed)
                .expect("failed to create outstanding lease");
            resources
                .begin_quiesce(failed, QuiesceIntent::Handoff)
                .expect("failed to begin handoff");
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
            assert_eq!(reused.slot(), quiesced.slot());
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

        #[test]
        fn a_handed_off_resource_releases_its_slot() {
            let runtime = build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut resources = IoResources::default();

            let handed_off = register_stream(&mut resources);
            resources
                .begin_quiesce(handed_off, QuiesceIntent::Handoff)
                .expect("failed to begin handoff");
            let Ok(QuiesceOutcome::HandedOff(endpoint)) = resources.finish_quiesce(handed_off) else {
                panic!("unique stream handoff failed");
            };
            assert_eq!(
                resources
                    .lifecycle(handed_off)
                    .unwrap(),
                ResourceLifecycle::Closed
            );

            let reused = register_stream(&mut resources);
            assert_eq!(reused.slot(), handed_off.slot());
            drop(endpoint);
        }
    }

    mod continuation {
        use std::future::pending;
        use std::os::unix::net::UnixStream as StdUnixStream;

        use tokio::net::UnixStream;
        use tokio::task::{JoinSet, LocalSet};

        use super::super::*;
        use crate::runtime::build_current_thread;
        use crate::runtime::flow::{
            DestructiveReadResult, ResourceFlowProducer, TaskResiduals, TerminalCause, TryDataEntry, data_entry,
        };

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
                    .try_register(UnregisteredResource::stream(tokio_stream(stream)), ModelLink::Role)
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
                    .try_register(UnregisteredResource::stream(tokio_stream(stream)), ModelLink::Role)
                    .expect("failed to register terminal-fence stream");
                let source = resources
                    .source(resource)
                    .expect("resource disappeared");
                let (data, mut receiver) = data_entry();
                let mut producer = ResourceFlowProducer::new(source, data);
                producer
                    .try_read_ready(1, |storage| {
                        storage[0] = b'x';
                        DestructiveReadResult::Read(1)
                    })
                    .expect("failed to publish terminal-fence data");
                let exit = IoTaskExit::new(
                    source,
                    producer.read_fence(TerminalCause::Drained),
                    producer.write_fence(TerminalCause::Drained),
                    TaskResiduals::default(),
                );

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
                let ObservedTaskExit::Current {
                    terminal_ready,
                    ..
                } = resources
                    .observe_task_exit(joined, exit)
                    .expect("terminal-fence exit was not observed")
                else {
                    panic!("terminal-fence exit became stale");
                };
                assert!(!terminal_ready);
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
                        .is_some_and(|observation| observation.terminal_ready)
                );
                resources
                    .try_close_failed(resource)
                    .expect("failed resource did not close after terminal fence");
            }));
        }
    }
}
