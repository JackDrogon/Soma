use std::io;

use crate::identity::{IoEpoch, PhysicalOffset, ResourceId};

/// Generational resource identity paired with its current I/O takeover epoch.
/// A copy routes progress but owns no fd, lease, or task; matching both parts rejects stale work.
///
/// # Examples
///
/// ```
/// use soma_runtime::io_resources::io_resources::IoResources;
/// use soma_runtime::io_resources::lifecycle::QuiesceIntent;
/// use soma_runtime::io_resources::io_resources::UnregisteredResource;
///
/// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
/// let before = resources.source(resource).unwrap();
/// resources.begin_quiesce(resource, QuiesceIntent::Suspend).unwrap();
/// resources.finish_quiesce(resource).unwrap();
/// let after = resources.resume(resource).unwrap();
/// assert_eq!(before.resource(), after.resource());
/// assert_ne!(before, after);
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResourceEpoch {
    resource: ResourceId,
    epoch: IoEpoch,
}

impl ResourceEpoch {
    /// Pair an existing slot identity with its independent takeover epoch without owning the resource.
    pub(crate) const fn new(resource: ResourceId, epoch: IoEpoch) -> Self {
        Self {
            resource,
            epoch,
        }
    }

    /// Generational slot identity; comparing it alone does not detect a later I/O takeover.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    ///
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// let resource = resources
    ///     .try_register(UnregisteredResource::fd(socket.into()))
    ///     .unwrap();
    /// let source = resources
    ///     .source(resource)
    ///     .unwrap();
    /// assert_eq!(source.resource(), resource);
    /// ```
    pub const fn resource(self) -> ResourceId {
        self.resource
    }

    /// I/O takeover incarnation within this resource identity, not its slot generation.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::lifecycle::QuiesceIntent;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    ///
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// let initial = resources.source(resource).unwrap();
    /// assert_eq!(initial.epoch().get(), 1);
    /// resources.begin_quiesce(resource, QuiesceIntent::Suspend).unwrap();
    /// resources.finish_quiesce(resource).unwrap();
    /// let resumed = resources.resume(resource).unwrap();
    /// assert_eq!(resumed.epoch().get(), 2);
    /// ```
    pub const fn epoch(self) -> IoEpoch {
        self.epoch
    }
}

/// Zero-based acknowledgement order within one resource epoch's write direction.
/// The terminal fence carries the next unpublished sequence, not the last published one.
///
/// # Examples
///
/// Sequence values are exposed when a fact arrives out of order:
///
/// ```
/// use soma_runtime::flow::core_flow_state::FlowProtocolError;
/// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
/// use soma_runtime::flow::data_entry_receiver::TryDataEntry;
/// use soma_runtime::flow::data_entry_receiver::data_entry;
/// # use soma_runtime::io_resources::io_resources::IoResources;
/// # use soma_runtime::io_resources::io_resources::UnregisteredResource;
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # runtime.block_on(async {
/// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
/// # let source = resources.source(resource).unwrap();
/// # let (sender, mut receiver) = data_entry();
/// let mut producer = ResourceFlowProducer::new(source, sender);
/// producer.report_write(3).await.unwrap();
/// producer.report_write(2).await.unwrap();
/// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Ready(_)));
/// let TryDataEntry::Ready(second) = receiver.try_recv_entry() else { panic!("missing fact") };
/// let Err((_, FlowProtocolError::UnexpectedWriteSequence { expected, actual })) =
///     resources.observe_data(second)
/// else { panic!("expected an out-of-order sequence") };
/// assert_ne!(expected, actual);
/// # });
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WriteSequence(u64);

impl WriteSequence {
    pub(super) const ZERO: Self = Self(0);

    /// Wraps an acknowledgement sequence within its resource epoch.
    #[cfg(test)]
    pub(crate) const fn new(sequence: u64) -> Self {
        Self(sequence)
    }

    /// Next acknowledgement number, or `None` at exhaustion; never wraps within an epoch.
    pub(super) fn checked_next(self) -> Option<Self> {
        self.0
            .checked_add(1)
            .map(Self)
    }
}

/// One published write acknowledgement with a strictly advancing cumulative physical byte offset.
/// Sequence order is local to its resource epoch; the fact carries no output buffer.
///
/// # Examples
///
/// ```
/// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
/// use soma_runtime::flow::data_entry_receiver::TryDataEntry;
/// use soma_runtime::flow::data_entry_receiver::data_entry;
/// # use soma_runtime::io_resources::io_resources::IoResources;
/// # use soma_runtime::io_resources::io_resources::UnregisteredResource;
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # runtime.block_on(async {
/// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
/// # let source = resources.source(resource).unwrap();
/// let (sender, mut receiver) = data_entry();
/// let mut producer = ResourceFlowProducer::new(source, sender);
/// producer.report_write(4).await.unwrap();
/// let TryDataEntry::Ready(fact) = receiver.try_recv_entry() else { panic!("missing fact") };
/// assert_eq!(fact.physical_offset().get(), 4);
/// assert_eq!(resources.observe_data(fact), Ok(Some(false)));
/// # });
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DataFact {
    source: ResourceEpoch,
    sequence: WriteSequence,
    physical_offset: PhysicalOffset,
}

impl DataFact {
    /// Records the published sequence and cumulative offset for one resource epoch.
    pub(crate) const fn new(
        source: ResourceEpoch,
        sequence: WriteSequence,
        physical_offset: PhysicalOffset,
    ) -> Self {
        Self {
            source,
            sequence,
            physical_offset,
        }
    }

    /// Resource and takeover epoch whose write cursor this acknowledgement advances.
    pub(crate) const fn source(self) -> ResourceEpoch {
        self.source
    }

    /// Acknowledgement order within the publishing resource epoch.
    pub(crate) const fn sequence(&self) -> WriteSequence {
        self.sequence
    }

    /// Cumulative physical byte offset acknowledged by this fact.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
    /// use soma_runtime::flow::data_entry_receiver::TryDataEntry;
    /// use soma_runtime::flow::data_entry_receiver::data_entry;
    /// # use soma_runtime::io_resources::io_resources::IoResources;
    /// # use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(async {
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// # let source = resources.source(resource).unwrap();
    /// # let (sender, mut receiver) = data_entry();
    /// let mut producer = ResourceFlowProducer::new(source, sender);
    /// producer.report_write(3).await.unwrap();
    /// producer.report_write(5).await.unwrap();
    /// for cumulative in [3, 8] {
    ///     let TryDataEntry::Ready(fact) = receiver.try_recv_entry() else { panic!("missing fact") };
    ///     assert_eq!(fact.physical_offset().get(), cumulative);
    /// }
    /// # });
    /// ```
    pub const fn physical_offset(&self) -> PhysicalOffset {
        self.physical_offset
    }
}

/// Why a resource task's write direction ended, independent of join failure or child reaping.
/// A cause alone does not establish that all preceding progress has reached the core.
///
/// # Examples
///
/// ```
/// use std::io;
///
/// use soma_runtime::flow::write_protocol::{IoFailure, TerminalCause};
///
/// let cause = TerminalCause::Failed(IoFailure::from_parts(io::ErrorKind::BrokenPipe, None));
/// let TerminalCause::Failed(failure) = cause else {
///     panic!("expected I/O failure")
/// };
/// assert_eq!(failure, IoFailure::from_error(&io::Error::from(io::ErrorKind::BrokenPipe)));
/// assert_ne!(TerminalCause::Drained, TerminalCause::Eof);
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalCause {
    /// The transport observed end-of-input and stopped producing write progress.
    Eof,
    /// Output processing finished normally rather than stopping on cancellation or an I/O failure.
    Drained,
    /// The task stopped on owner cancellation or loss of its control route, possibly leaving output unwritten.
    Cancelled,
    /// I/O or progress delivery failed; carries the preserved error kind and optional OS errno.
    Failed(IoFailure),
}

/// Task's final published write cursor, used to fence completion behind queued acknowledgements.
/// Completion requires consuming exactly `next_sequence` facts and matching the final physical offset.
///
/// # Examples
///
/// ```
/// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
/// use soma_runtime::flow::write_protocol::TerminalCause;
/// use soma_runtime::flow::data_entry_receiver::data_entry;
/// # use soma_runtime::io_resources::io_resources::IoResources;
/// # use soma_runtime::io_resources::io_resources::UnregisteredResource;
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # runtime.block_on(async {
/// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
/// # let source = resources.source(resource).unwrap();
/// # let (sender, _receiver) = data_entry();
/// let mut producer = ResourceFlowProducer::new(source, sender);
/// let empty = producer.write_fence(TerminalCause::Drained);
/// producer.report_write(4).await.unwrap();
/// let final_fence = producer.write_fence(TerminalCause::Drained);
/// assert_ne!(final_fence, empty);
/// assert_ne!(final_fence, producer.write_fence(TerminalCause::Cancelled));
/// # });
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WriteTerminalFence {
    source: ResourceEpoch,
    next_sequence: WriteSequence,
    physical_offset: PhysicalOffset,
    cause: TerminalCause,
}

impl WriteTerminalFence {
    /// Records the task's final publication cursor and terminal cause.
    pub(crate) const fn new(
        source: ResourceEpoch,
        next_sequence: WriteSequence,
        physical_offset: PhysicalOffset,
        cause: TerminalCause,
    ) -> Self {
        Self {
            source,
            next_sequence,
            physical_offset,
            cause,
        }
    }

    /// Resource and takeover epoch whose write publications are fenced.
    pub(crate) const fn source(&self) -> ResourceEpoch {
        self.source
    }

    /// Next unpublished acknowledgement sequence at task termination.
    pub(crate) const fn next_sequence(&self) -> WriteSequence {
        self.next_sequence
    }

    /// Final cumulative physical byte offset published by the task.
    pub(crate) const fn physical_offset(&self) -> PhysicalOffset {
        self.physical_offset
    }
}

/// Copyable I/O failure classification carried in terminal facts after the original error is gone.
/// Preserves error kind and optional OS errno, not the error's owned message or source chain.
///
/// # Examples
///
/// ```
/// use std::io;
///
/// use soma_runtime::flow::write_protocol::IoFailure;
///
/// let failure = {
///     let error = io::Error::new(io::ErrorKind::TimedOut, "peer did not respond");
///     IoFailure::from_error(&error)
/// };
/// assert_eq!(failure, IoFailure::from_parts(io::ErrorKind::TimedOut, None));
/// assert_ne!(failure, IoFailure::from_parts(io::ErrorKind::Interrupted, None));
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IoFailure {
    kind: io::ErrorKind,
    raw_os_error: Option<i32>,
}

impl IoFailure {
    /// Capture kind and OS errno without taking ownership of the error or its diagnostic text.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::io;
    ///
    /// use soma_runtime::flow::write_protocol::IoFailure;
    ///
    /// let error = io::Error::from_raw_os_error(32);
    /// let failure = IoFailure::from_error(&error);
    /// assert_eq!(failure.raw_os_error(), Some(32));
    /// assert_eq!(failure, IoFailure::from_parts(error.kind(), error.raw_os_error()));
    /// ```
    pub fn from_error(error: &io::Error) -> Self {
        Self {
            kind: error.kind(),
            raw_os_error: error.raw_os_error(),
        }
    }

    /// Carry an already classified failure unchanged, without deriving kind from its optional errno.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::io;
    ///
    /// use soma_runtime::flow::write_protocol::IoFailure;
    ///
    /// let failure = IoFailure::from_parts(io::ErrorKind::Other, Some(32));
    /// assert_eq!(failure.raw_os_error(), Some(32));
    /// assert_ne!(failure, IoFailure::from_parts(io::ErrorKind::BrokenPipe, Some(32)));
    /// ```
    pub const fn from_parts(kind: io::ErrorKind, raw_os_error: Option<i32>) -> Self {
        Self {
            kind,
            raw_os_error,
        }
    }

    /// Original OS errno, or `None` when the failure had only an I/O error kind.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::io;
    ///
    /// use soma_runtime::flow::write_protocol::IoFailure;
    ///
    /// let os_failure = IoFailure::from_error(&io::Error::from_raw_os_error(32));
    /// let classified = IoFailure::from_error(&io::Error::from(io::ErrorKind::UnexpectedEof));
    /// assert_eq!(os_failure.raw_os_error(), Some(32));
    /// assert_eq!(classified.raw_os_error(), None);
    /// ```
    pub const fn raw_os_error(self) -> Option<i32> {
        self.raw_os_error
    }
}

#[cfg(test)]
mod tests {
    use super::{IoFailure, io};
    use crate::flow::write_protocol::TerminalCause;

    #[test]
    fn io_failure_fact_preserves_error_classification() {
        let error = io::Error::from_raw_os_error(32);
        let failure = IoFailure::from_error(&error);
        assert_eq!(failure.kind, error.kind());
        assert_eq!(failure.raw_os_error(), Some(32));
        assert_eq!(TerminalCause::Failed(failure), TerminalCause::Failed(failure));
    }
}
