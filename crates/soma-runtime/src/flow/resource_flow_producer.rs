use super::data_entry_sender::DataEntrySender;
use super::write_protocol::{DataFact, ResourceEpoch, TerminalCause, WriteSequence, WriteTerminalFence};
use crate::identity::PhysicalOffset;

/// Task-local write publication cursor for one resource epoch.
/// Sequence and physical offset advance only after the shared queue takes a fact, so an exit
/// fence names exactly the acknowledgements the driver still owes consumption.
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
/// producer.report_write(3).await.unwrap();
/// producer.report_write(5).await.unwrap();
/// for cumulative in [3, 8] {
///     let TryDataEntry::Ready(fact) = receiver.try_recv_entry() else { panic!("missing fact") };
///     assert_eq!(fact.physical_offset().get(), cumulative);
///     assert_eq!(resources.observe_data(fact), Ok(Some(false)));
/// }
/// # });
/// ```
pub struct ResourceFlowProducer {
    source: ResourceEpoch,
    data_entry: DataEntrySender,
    next_write: WriteSequence,
    physical_offset: PhysicalOffset,
}

/// Reasons a write report was not admitted; none commits a sequence or physical offset.
/// These describe acknowledgement publication, not rollback of an already completed syscall.
///
/// # Examples
///
/// Handle rejections through the report result without naming the error type:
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
/// let (sender, receiver) = data_entry();
/// let mut producer = ResourceFlowProducer::new(source, sender);
/// let before = producer.write_fence(TerminalCause::Cancelled);
/// let error = producer.report_write(0).await.unwrap_err();
/// assert_eq!(format!("{error:?}"), "NoWriteProgress");
/// drop(receiver);
/// let error = producer.report_write(4).await.unwrap_err();
/// assert_eq!(format!("{error:?}"), "DataEntryClosed");
/// assert_eq!(producer.write_fence(TerminalCause::Cancelled), before);
/// # });
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataAdmissionError {
    /// The shared acknowledgement queue's receiver is gone.
    DataEntryClosed,
    /// The epoch's write sequence cannot advance further.
    SequenceExhausted,
    /// The physical write offset would overflow.
    PhysicalOffsetOverflow,
    /// A zero-byte write was reported; only progress is published.
    NoWriteProgress,
}

impl ResourceFlowProducer {
    /// Start a fresh epoch's publication cursor at sequence and physical offset zero.
    /// The supplied queue handle is retained; this producer owns neither the fd nor its join handle.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
    /// use soma_runtime::flow::write_protocol::TerminalCause;
    /// use soma_runtime::flow::data_entry_receiver::TryDataEntry;
    /// use soma_runtime::flow::data_entry_receiver::data_entry;
    /// # use soma_runtime::io_resources::io_resources::IoResources;
    /// # use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// # let source = resources.source(resource).unwrap();
    /// let (sender, mut receiver) = data_entry();
    /// let producer = ResourceFlowProducer::new(source, sender.clone());
    /// let another = ResourceFlowProducer::new(source, sender);
    /// assert_eq!(
    ///     producer.write_fence(TerminalCause::Drained),
    ///     another.write_fence(TerminalCause::Drained),
    /// );
    /// drop(another);
    /// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Empty));
    /// drop(producer);
    /// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Closed));
    /// ```
    pub fn new(source: ResourceEpoch, data_entry: DataEntrySender) -> Self {
        Self {
            source,
            data_entry,
            next_write: WriteSequence::ZERO,
            physical_offset: PhysicalOffset::ZERO,
        }
    }

    /// Publish nonzero successful write progress, waiting for a queue slot before committing cursors.
    /// Zero progress, sequence/offset overflow, or queue closure returns an admission error.
    /// Cancelling the wait leaves publication state unchanged, but cannot undo the caller's syscall.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
    /// use soma_runtime::flow::write_protocol::TerminalCause;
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
    /// let before = producer.write_fence(TerminalCause::Drained);
    /// assert!(producer.report_write(0).await.is_err());
    /// assert_eq!(producer.write_fence(TerminalCause::Drained), before);
    /// let TryDataEntry::Ready(fact) = receiver.try_recv_entry() else { panic!("missing fact") };
    /// assert_eq!(fact.physical_offset().get(), 4);
    /// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Empty));
    /// # });
    /// ```
    pub async fn report_write(&mut self, written: usize) -> Result<(), DataAdmissionError> {
        if written == 0 {
            return Err(DataAdmissionError::NoWriteProgress);
        }
        let following_sequence = self
            .next_write
            .checked_next()
            .ok_or(DataAdmissionError::SequenceExhausted)?;
        let physical_offset = self
            .physical_offset
            .checked_advance(written)
            .ok_or(DataAdmissionError::PhysicalOffsetOverflow)?;
        let message = self
            .data_entry
            .sender()
            .clone()
            .reserve_owned()
            .await
            .map_err(|_| DataAdmissionError::DataEntryClosed)?;
        message.send(DataFact::new(self.source, self.next_write, physical_offset));
        self.next_write = following_sequence;
        self.physical_offset = physical_offset;
        Ok(())
    }

    /// Snapshot the next unpublished sequence and last published physical offset for task termination.
    /// The supplied cause records why writing ended; this neither publishes nor joins anything.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
    /// use soma_runtime::flow::write_protocol::TerminalCause;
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
    /// let empty = producer.write_fence(TerminalCause::Drained);
    /// producer.report_write(3).await.unwrap();
    /// let fence = producer.write_fence(TerminalCause::Drained);
    /// assert_ne!(fence, empty);
    /// assert_ne!(fence, producer.write_fence(TerminalCause::Cancelled));
    /// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Ready(_)));
    /// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Empty));
    /// assert_eq!(producer.write_fence(TerminalCause::Drained), fence);
    /// # });
    /// ```
    pub const fn write_fence(&self, cause: TerminalCause) -> WriteTerminalFence {
        WriteTerminalFence::new(self.source, self.next_write, self.physical_offset, cause)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::core_flow_state::{CoreFlowState, ExitObservation, IoTaskExit};
    use crate::flow::data_entry_receiver::{TryDataEntry, data_entry};
    use crate::test_fixtures::source;

    mod write_fences {
        use super::*;

        /// Given an empty entry, when a zero-byte write is reported, then neither a fact nor a fence advances.
        #[tokio::test(flavor = "current_thread")]
        async fn zero_progress_leaves_the_entry_and_fence_unchanged() {
            // Given
            let (entry, mut receiver) = data_entry();
            let mut producer = ResourceFlowProducer::new(source(1, 1), entry);
            let before = producer.write_fence(TerminalCause::Drained);

            // When / Then
            assert_eq!(
                producer
                    .report_write(0)
                    .await,
                Err(DataAdmissionError::NoWriteProgress)
            );
            assert_eq!(producer.write_fence(TerminalCause::Drained), before);
            assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Empty));
        }

        /// Given two published writes, when the task exits before consumption, then the fence waits for both.
        #[tokio::test(flavor = "current_thread")]
        async fn exit_waits_for_every_published_write() {
            // Given
            let endpoint = source(1, 1);
            let (entry, mut receiver) = data_entry();
            let mut producer = ResourceFlowProducer::new(endpoint, entry);
            producer
                .report_write(3)
                .await
                .expect("first write");
            producer
                .report_write(5)
                .await
                .expect("second write");
            let mut flow = CoreFlowState::new(endpoint);

            // When
            let exit = IoTaskExit::new(endpoint, producer.write_fence(TerminalCause::Drained));
            let observed = flow
                .observe_exit(exit)
                .expect("task exit");

            // Then
            assert!(matches!(observed, ExitObservation::Current));
            assert!(!flow.terminal_ready());
            for ready in [false, true] {
                let TryDataEntry::Ready(fact) = receiver.try_recv_entry() else {
                    panic!("published write disappeared");
                };
                assert_eq!(flow.consume(fact), Ok(ready));
            }
            assert!(flow.terminal_ready());
        }

        /// Given a closed receiver, when a write is reported, then no sequence or offset is committed.
        #[tokio::test(flavor = "current_thread")]
        async fn closed_entry_preserves_the_write_fence() {
            // Given
            let (entry, receiver) = data_entry();
            drop(receiver);
            let mut producer = ResourceFlowProducer::new(source(1, 1), entry);
            let before = producer.write_fence(TerminalCause::Cancelled);

            // When / Then
            assert_eq!(
                producer
                    .report_write(4)
                    .await,
                Err(DataAdmissionError::DataEntryClosed)
            );
            assert_eq!(producer.write_fence(TerminalCause::Cancelled), before);
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn sequence_and_physical_offset_overflow_never_enqueue() {
        let (entry, mut receiver) = data_entry();
        let mut producer = ResourceFlowProducer::new(source(1, 1), entry);
        producer.next_write = WriteSequence::new(u64::MAX);
        assert_eq!(
            producer
                .report_write(1)
                .await,
            Err(DataAdmissionError::SequenceExhausted)
        );
        producer.next_write = WriteSequence::ZERO;
        producer.physical_offset = PhysicalOffset::ZERO
            .checked_advance(usize::MAX)
            .expect("maximum offset");
        assert_eq!(
            producer
                .report_write(1)
                .await,
            Err(DataAdmissionError::PhysicalOffsetOverflow)
        );
        assert_eq!(
            producer
                .write_fence(TerminalCause::Cancelled)
                .next_sequence(),
            WriteSequence::ZERO
        );
        assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Empty));
    }
}
