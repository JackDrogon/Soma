//! Bounded write acknowledgements, terminal fences, and transport payload accounting.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use tokio::sync::mpsc;

use super::identity::{IoEpoch, PhysicalOffset, ResourceId};
use super::witness::Payload;

pub(crate) const DATA_ENTRY_MESSAGE_CAPACITY: usize = 64;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct WriteSequence(u64);

impl WriteSequence {
    const ZERO: Self = Self(0);

    fn checked_next(self) -> Option<Self> {
        self.0
            .checked_add(1)
            .map(Self)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) struct TtyChunkSequence(u64);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct TtyDiscard {
    pub(crate) cutoff: Option<TtyChunkSequence>,
    pub(crate) bytes: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct TtyChunkProgress {
    sequence: TtyChunkSequence,
    length: usize,
    physical: usize,
    discarded: usize,
}

#[derive(Debug, Default)]
struct TransportProgressState {
    submitted: u64,
    physical: u64,
    discarded: u64,
    next_sequence: u64,
    chunks: VecDeque<TtyChunkProgress>,
}

impl TransportProgressState {
    /// Chunks retire in submission order, so a settled chunk is only reachable
    /// once every chunk before it has settled too.
    fn forget_settled_chunks(&mut self) {
        while self
            .chunks
            .front()
            .is_some_and(|chunk| chunk.physical + chunk.discarded == chunk.length)
        {
            self.chunks
                .pop_front();
        }
    }
}

/// Authoritative TTY transport accounting shared by the resource entry and its
/// current task. The single-thread role driver never holds a borrow across an
/// await; the task records a successful syscall before publishing its ACK.
#[derive(Debug, Default)]
pub(crate) struct TransportProgress {
    state: RefCell<TransportProgressState>,
}

impl TransportProgress {
    pub(crate) fn submit(&self, length: usize) -> Option<TtyChunkSequence> {
        let mut state = self
            .state
            .borrow_mut();
        let submitted = state
            .submitted
            .checked_add(length as u64)?;
        let next_sequence = state
            .next_sequence
            .checked_add(1)?;
        let sequence = TtyChunkSequence(state.next_sequence);
        state.submitted = submitted;
        state.next_sequence = next_sequence;
        state
            .chunks
            .push_back(TtyChunkProgress {
                sequence,
                length,
                physical: 0,
                discarded: 0,
            });
        Some(sequence)
    }

    pub(crate) fn write_cursor(&self, sequence: TtyChunkSequence) -> Option<usize> {
        self.state
            .borrow()
            .chunks
            .iter()
            .find(|chunk| chunk.sequence == sequence)
            .map(|chunk| chunk.physical + chunk.discarded)
    }

    pub(crate) fn record_physical(&self, sequence: TtyChunkSequence, bytes: usize) -> bool {
        let mut state = self
            .state
            .borrow_mut();
        let Some(index) = state
            .chunks
            .iter()
            .position(|chunk| chunk.sequence == sequence)
        else {
            return false;
        };
        let chunk = &state.chunks[index];
        if chunk.physical + chunk.discarded + bytes > chunk.length {
            return false;
        }
        state.chunks[index].physical += bytes;
        state.physical += bytes as u64;
        state.forget_settled_chunks();
        true
    }

    /// Give up the tail of one chunk whose buffer is going away.
    ///
    /// A chunk belongs to the task that took it until the descriptor takes the
    /// bytes, and only this progress still reports it in the meantime. When
    /// that task ends first the unwritten tail no longer exists anywhere, so it
    /// has to stop being outstanding. Bytes already at the descriptor stay
    /// counted, and a chunk the owner has already dropped wholesale is gone
    /// from here, so retiring it again retires nothing.
    pub(crate) fn retire(&self, sequence: TtyChunkSequence) {
        let mut state = self
            .state
            .borrow_mut();
        let Some(index) = state
            .chunks
            .iter()
            .position(|chunk| chunk.sequence == sequence)
        else {
            return;
        };
        let chunk = &mut state.chunks[index];
        let unwritten = chunk.length - chunk.physical - chunk.discarded;
        chunk.discarded += unwritten;
        state.discarded += unwritten as u64;
        state.forget_settled_chunks();
    }

    pub(crate) fn discard_submitted(&self) -> TtyDiscard {
        let mut state = self
            .state
            .borrow_mut();
        let cutoff = state
            .chunks
            .back()
            .map(|chunk| chunk.sequence);
        let mut newly_discarded = 0usize;
        for chunk in &mut state.chunks {
            if cutoff.is_some_and(|cutoff| chunk.sequence <= cutoff) {
                let bytes = chunk.length - chunk.physical - chunk.discarded;
                chunk.discarded += bytes;
                newly_discarded += bytes;
            }
        }
        state.discarded += newly_discarded as u64;
        state.forget_settled_chunks();
        TtyDiscard {
            cutoff,
            bytes: newly_discarded,
        }
    }

    pub(crate) fn outstanding(&self) -> usize {
        let state = self
            .state
            .borrow();
        (state.submitted - state.physical - state.discarded) as usize
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ResourceEpoch {
    resource: ResourceId,
    epoch: IoEpoch,
}

impl ResourceEpoch {
    pub(crate) const fn new(resource: ResourceId, epoch: IoEpoch) -> Self {
        Self {
            resource,
            epoch,
        }
    }

    pub(crate) const fn resource(self) -> ResourceId {
        self.resource
    }

    pub(crate) const fn epoch(self) -> IoEpoch {
        self.epoch
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct DataFact {
    source: ResourceEpoch,
    sequence: WriteSequence,
    pub(crate) physical_offset: PhysicalOffset,
}

impl DataFact {
    pub(crate) const fn source(self) -> ResourceEpoch {
        self.source
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DataAdmissionError {
    DataEntryClosed,
    SequenceExhausted,
    PhysicalOffsetOverflow,
    NoWriteProgress,
}

#[derive(Clone)]
pub(crate) struct DataEntrySender {
    sender: mpsc::Sender<DataFact>,
}

pub(crate) struct DataEntryReceiver {
    receiver: mpsc::Receiver<DataFact>,
}

pub(crate) enum TryDataEntry {
    Ready(DataFact),
    Empty,
    Closed,
}

pub(crate) fn data_entry() -> (DataEntrySender, DataEntryReceiver) {
    let (sender, receiver) = mpsc::channel(DATA_ENTRY_MESSAGE_CAPACITY);
    (
        DataEntrySender {
            sender,
        },
        DataEntryReceiver {
            receiver,
        },
    )
}

impl DataEntryReceiver {
    pub(crate) fn poll_recv(&mut self, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<DataFact>> {
        self.receiver
            .poll_recv(cx)
    }

    pub(crate) fn try_recv_entry(&mut self) -> TryDataEntry {
        match self
            .receiver
            .try_recv()
        {
            Ok(fact) => TryDataEntry::Ready(fact),
            Err(mpsc::error::TryRecvError::Empty) => TryDataEntry::Empty,
            Err(mpsc::error::TryRecvError::Disconnected) => TryDataEntry::Closed,
        }
    }
}

impl DataEntrySender {
    /// Report the shared write acknowledgement entry's message slots.
    ///
    /// `queued` comes from the receiver because the sender cannot tell a
    /// message already in the queue from a permit a producer still holds; the
    /// difference is what makes an unreleased reservation visible.
    #[cfg(soma_internal_resource_probe)]
    pub(crate) fn census(&self, census: &mut super::census::ResourceCensus, queued: usize) {
        census.add_message_slots(
            self.sender
                .max_capacity(),
            self.sender
                .capacity(),
            queued,
        );
    }
}

impl DataEntryReceiver {
    #[cfg(soma_internal_resource_probe)]
    pub(crate) fn queued(&self) -> usize {
        self.receiver
            .len()
    }
}

pub(crate) struct ResourceFlowProducer {
    source: ResourceEpoch,
    data_entry: DataEntrySender,
    next_write: WriteSequence,
    physical_offset: PhysicalOffset,
}

impl ResourceFlowProducer {
    pub(crate) fn new(source: ResourceEpoch, data_entry: DataEntrySender) -> Self {
        Self {
            source,
            data_entry,
            next_write: WriteSequence::ZERO,
            physical_offset: PhysicalOffset::ZERO,
        }
    }

    pub(crate) async fn report_write(&mut self, written: usize) -> Result<(), DataAdmissionError> {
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
            .sender
            .clone()
            .reserve_owned()
            .await
            .map_err(|_| DataAdmissionError::DataEntryClosed)?;
        message.send(DataFact {
            source: self.source,
            sequence: self.next_write,
            physical_offset,
        });
        self.next_write = following_sequence;
        self.physical_offset = physical_offset;
        Ok(())
    }

    pub(crate) const fn write_fence(&self, cause: TerminalCause) -> WriteTerminalFence {
        WriteTerminalFence {
            source: self.source,
            next_sequence: self.next_write,
            physical_offset: self.physical_offset,
            cause,
        }
    }
}

/// Bytes on their way from a task to the owner that will keep them.
///
/// Read payload crosses the driver's event channels as a plain owned buffer
/// that no credit and no channel capacity describes, so the only honest way to
/// count it is to attach a witness to the buffer itself. Payload discarded
/// with a closed channel then stops counting on its own, instead of relying on
/// a consumer to remember to say so.
pub(crate) struct TransitBytes {
    bytes: Vec<u8>,
    #[expect(dead_code, reason = "the witness is the point; it is never read")]
    witness: Payload,
}

impl TransitBytes {
    pub(crate) fn hold(bytes: Vec<u8>) -> Self {
        Self {
            witness: Payload::hold(bytes.len(), bytes.capacity()),
            bytes,
        }
    }
}

impl std::ops::Deref for TransitBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl std::fmt::Debug for TransitBytes {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.bytes
            .fmt(formatter)
    }
}

/// Bytes a transport task is writing out, with the cursor marking what the
/// descriptor has already taken.
///
/// Nothing the role can walk to points at these bytes: they left their owner's
/// queue to reach the task, and the task is not a table. So the witness here is
/// their whole count. A partial write moves the cursor, which shortens the
/// payload without returning any of the allocation -- and keeping the cursor
/// inside the carrier is what makes the two impossible to disagree.
pub(crate) struct PendingWrite {
    bytes: Vec<u8>,
    cursor: usize,
    witness: Payload,
}

impl PendingWrite {
    pub(crate) fn hold(bytes: Vec<u8>) -> Self {
        Self {
            witness: Payload::hold(bytes.len(), bytes.capacity()),
            bytes,
            cursor: 0,
        }
    }

    pub(crate) fn remaining(&self) -> &[u8] {
        &self.bytes[self.cursor..]
    }

    pub(crate) fn is_drained(&self) -> bool {
        self.cursor
            == self
                .bytes
                .len()
    }

    pub(crate) fn advance(&mut self, written: usize) {
        self.cursor += written;
        self.restate();
    }

    /// Coalesce a newly queued chunk into this one, dropping the prefix the
    /// descriptor has already taken so that it is never written twice.
    pub(crate) fn absorb(&mut self, bytes: &mut Vec<u8>) {
        self.bytes
            .drain(..self.cursor);
        self.cursor = 0;
        self.bytes
            .append(bytes);
        self.restate();
    }

    fn restate(&mut self) {
        self.witness
            .reshape(
                self.remaining()
                    .len(),
                self.bytes
                    .capacity(),
            );
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct IoFailure {
    kind: io::ErrorKind,
    raw_os_error: Option<i32>,
}

impl IoFailure {
    pub(crate) fn from_error(error: &io::Error) -> Self {
        Self {
            kind: error.kind(),
            raw_os_error: error.raw_os_error(),
        }
    }

    pub(crate) const fn from_parts(kind: io::ErrorKind, raw_os_error: Option<i32>) -> Self {
        Self {
            kind,
            raw_os_error,
        }
    }

    pub(crate) const fn raw_os_error(self) -> Option<i32> {
        self.raw_os_error
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TerminalCause {
    Eof,
    Drained,
    Cancelled,
    Failed(IoFailure),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct WriteTerminalFence {
    source: ResourceEpoch,
    next_sequence: WriteSequence,
    physical_offset: PhysicalOffset,
    cause: TerminalCause,
}

pub(crate) struct IoTaskExit {
    source: ResourceEpoch,
    write_fence: WriteTerminalFence,
}

impl IoTaskExit {
    pub(crate) fn new(source: ResourceEpoch, write_fence: WriteTerminalFence) -> Self {
        Self {
            source,
            write_fence,
        }
    }

    pub(crate) const fn source(&self) -> ResourceEpoch {
        self.source
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FlowProtocolError {
    StaleFact,
    UnexpectedWriteSequence {
        expected: WriteSequence,
        actual: WriteSequence,
    },
    WriteSequenceExhausted,
    PhysicalOffsetRegressed,
    DuplicateExit,
    MismatchedExitFence,
}

pub(crate) enum ExitObservation {
    Stale,
    Current,
}

pub(crate) struct CoreFlowState {
    source: ResourceEpoch,
    next_write: WriteSequence,
    physical_offset: PhysicalOffset,
    terminal: Option<TerminalState>,
}

struct TerminalState {
    write_fence: WriteTerminalFence,
}

impl CoreFlowState {
    pub(crate) const fn new(source: ResourceEpoch) -> Self {
        Self {
            source,
            next_write: WriteSequence::ZERO,
            physical_offset: PhysicalOffset::ZERO,
            terminal: None,
        }
    }

    pub(crate) fn consume(&mut self, fact: DataFact) -> Result<bool, FlowProtocolError> {
        if fact.source != self.source {
            return Err(FlowProtocolError::StaleFact);
        }
        if fact.sequence != self.next_write {
            return Err(FlowProtocolError::UnexpectedWriteSequence {
                expected: self.next_write,
                actual: fact.sequence,
            });
        }
        if fact.physical_offset <= self.physical_offset {
            return Err(FlowProtocolError::PhysicalOffsetRegressed);
        }
        self.next_write = self
            .next_write
            .checked_next()
            .ok_or(FlowProtocolError::WriteSequenceExhausted)?;
        self.physical_offset = fact.physical_offset;
        Ok(self.terminal_ready())
    }

    pub(crate) fn observe_exit(&mut self, exit: IoTaskExit) -> Result<ExitObservation, FlowProtocolError> {
        if exit.source != self.source {
            return Ok(ExitObservation::Stale);
        }
        if exit
            .write_fence
            .source
            != self.source
        {
            return Err(FlowProtocolError::MismatchedExitFence);
        }
        if self
            .terminal
            .is_some()
        {
            return Err(FlowProtocolError::DuplicateExit);
        }
        if exit
            .write_fence
            .physical_offset
            < self.physical_offset
        {
            return Err(FlowProtocolError::PhysicalOffsetRegressed);
        }

        self.terminal = Some(TerminalState {
            write_fence: exit.write_fence,
        });
        Ok(ExitObservation::Current)
    }

    pub(crate) fn terminal_ready(&self) -> bool {
        let Some(terminal) = &self.terminal else {
            return false;
        };
        self.next_write
            == terminal
                .write_fence
                .next_sequence
            && self.physical_offset
                == terminal
                    .write_fence
                    .physical_offset
    }

    pub(crate) fn terminal_pending(&self) -> bool {
        self.terminal
            .is_some()
            && !self.terminal_ready()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(soma_internal_resource_probe)]
    use crate::runtime::witness::{LiveCounts, live_counts};

    fn transport_totals(progress: &TransportProgress) -> (u64, u64, u64) {
        let state = progress
            .state
            .borrow();
        (state.submitted, state.physical, state.discarded)
    }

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

    mod pending_write {
        use super::*;

        /// Given partially written non-UTF-8 bytes, when output is coalesced, then only the unwritten tail remains.
        #[test]
        fn coalescing_preserves_only_unwritten_bytes() {
            // Given
            let mut pending = PendingWrite::hold(b"sent\0\xff".to_vec());
            pending.advance(4);
            let mut queued = b"next".to_vec();

            // When
            pending.absorb(&mut queued);

            // Then
            assert_eq!(pending.remaining(), b"\0\xffnext");
            assert!(queued.is_empty());
            pending.advance(6);
            assert!(pending.is_drained());
        }
    }

    #[test]
    fn tty_transport_progress_accounts_partial_write_and_repeated_discard_once() {
        let progress = TransportProgress::default();
        let first = progress
            .submit(8)
            .expect("first chunk");
        let second = progress
            .submit(5)
            .expect("second chunk");

        assert!(progress.record_physical(first, 3));
        assert_eq!(progress.write_cursor(first), Some(3));
        assert_eq!(transport_totals(&progress), (13, 3, 0));

        let discarded = progress.discard_submitted();
        assert_eq!(discarded.cutoff, Some(second));
        assert_eq!(discarded.bytes, 10);
        assert_eq!(transport_totals(&progress), (13, 3, 10));
        assert_eq!(progress.outstanding(), 0);

        assert_eq!(
            progress
                .discard_submitted()
                .bytes,
            0
        );
        assert_eq!(transport_totals(&progress), (13, 3, 10));
    }

    #[test]
    fn tty_transport_discard_cutoff_does_not_touch_new_output() {
        let progress = TransportProgress::default();
        let old = progress
            .submit(4)
            .expect("old chunk");
        assert!(progress.record_physical(old, 2));
        assert_eq!(
            progress
                .discard_submitted()
                .bytes,
            2
        );

        let new = progress
            .submit(7)
            .expect("new chunk");
        assert!(new > old);
        assert_eq!(progress.write_cursor(new), Some(0));
        assert_eq!(progress.outstanding(), 7);
        assert_eq!(transport_totals(&progress), (11, 2, 2));
    }

    mod submission {
        use super::*;

        /// Given many submitted chunks, when written in order, then growth preserves every cursor and total.
        #[test]
        fn growing_chunk_queue_preserves_submission_order() {
            // Given
            let progress = TransportProgress::default();
            let chunks: Vec<_> = (1..=128)
                .map(|length| {
                    (
                        progress
                            .submit(length)
                            .unwrap(),
                        length,
                    )
                })
                .collect();

            // When
            for (sequence, length) in chunks {
                assert_eq!(progress.write_cursor(sequence), Some(0));
                assert!(progress.record_physical(sequence, length));
                assert_eq!(progress.write_cursor(sequence), None);
            }

            // Then
            assert_eq!(progress.outstanding(), 0);
            assert_eq!(transport_totals(&progress), (8256, 8256, 0));
        }
    }

    fn resource(slot: u32) -> ResourceId {
        ResourceId::new(slot, 1).expect("test resource identity is valid")
    }

    fn source(slot: u32, epoch: u64) -> ResourceEpoch {
        ResourceEpoch::new(resource(slot), IoEpoch::new(epoch).expect("test epoch is nonzero"))
    }

    #[tokio::test(flavor = "current_thread")]
    async fn sequence_and_physical_offset_overflow_never_enqueue() {
        let (entry, mut receiver) = data_entry();
        let mut producer = ResourceFlowProducer::new(source(1, 1), entry);
        producer.next_write = WriteSequence(u64::MAX);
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
                .next_sequence,
            WriteSequence::ZERO
        );
        assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Empty));
    }

    #[test]
    fn stale_join_does_not_set_the_current_terminal_fence() {
        let stale_source = source(1, 1);
        let current_source = source(1, 2);
        let (entry, _receiver) = data_entry();
        let producer = ResourceFlowProducer::new(stale_source, entry);

        let exit = IoTaskExit::new(stale_source, producer.write_fence(TerminalCause::Cancelled));
        let mut core = CoreFlowState::new(current_source);
        assert!(matches!(
            core.observe_exit(exit)
                .expect("stale exit caused protocol error"),
            ExitObservation::Stale
        ));
        assert!(!core.terminal_ready());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn out_of_order_and_regressing_facts_are_explicit_protocol_errors() {
        let endpoint = source(1, 1);
        let (entry, mut receiver) = data_entry();
        let mut producer = ResourceFlowProducer::new(endpoint, entry);
        producer.next_write = WriteSequence(1);
        producer
            .report_write(4)
            .await
            .expect("publish out-of-order write");
        let mut core = CoreFlowState::new(endpoint);
        let TryDataEntry::Ready(fact) = receiver.try_recv_entry() else {
            panic!("out-of-order write disappeared");
        };
        assert_eq!(
            core.consume(fact),
            Err(FlowProtocolError::UnexpectedWriteSequence {
                expected: WriteSequence::ZERO,
                actual: WriteSequence(1),
            })
        );
        let regressing = DataFact {
            source: endpoint,
            sequence: WriteSequence::ZERO,
            physical_offset: PhysicalOffset::ZERO,
        };
        assert_eq!(core.consume(regressing), Err(FlowProtocolError::PhysicalOffsetRegressed));
    }

    /// A buffer with a capacity the test knows exactly, so the storage side of the
    /// census can be compared against a real `Vec` rather than against itself.
    #[cfg(soma_internal_resource_probe)]
    fn sized_chunk(length: usize) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(length);
        bytes.resize(length, b'w');
        assert_eq!(bytes.capacity(), length);
        bytes
    }

    /// What the witnesses on this thread hold beyond `baseline`.
    #[cfg(soma_internal_resource_probe)]
    fn payload_delta(baseline: LiveCounts) -> (usize, usize) {
        let now = live_counts();
        (now.payload_bytes - baseline.payload_bytes, now.payload_storage - baseline.payload_storage)
    }

    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn a_partial_write_shortens_the_pending_payload_without_returning_its_storage() {
        let baseline = live_counts();
        let mut pending = PendingWrite::hold(sized_chunk(64));
        assert_eq!(payload_delta(baseline), (64, 64));

        pending.advance(24);
        assert_eq!(
            pending
                .remaining()
                .len(),
            40
        );
        assert_eq!(
            payload_delta(baseline),
            (40, 64),
            "a partial write must move the cursor, not the allocation"
        );

        pending.advance(40);
        assert!(pending.is_drained());
        assert_eq!(payload_delta(baseline), (0, 64));

        drop(pending);
        assert_eq!(payload_delta(baseline), (0, 0));
        assert_eq!(live_counts().imbalances, baseline.imbalances);
    }

    /// Coalescing drops the prefix the descriptor already took, so the count has to
    /// follow the buffer that is really left rather than the one it started with.
    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn coalescing_a_queued_chunk_recounts_the_buffer_it_leaves_behind() {
        let baseline = live_counts();
        let mut pending = PendingWrite::hold(sized_chunk(16));
        pending.advance(10);
        assert_eq!(payload_delta(baseline), (6, 16));

        let mut queued = sized_chunk(4);
        pending.absorb(&mut queued);
        assert_eq!(
            pending
                .bytes
                .len(),
            10
        );
        assert_eq!(pending.cursor, 0);

        // Draining the written prefix and appending four bytes into the room it
        // freed reuses the original allocation, so only the payload moved.
        assert_eq!(payload_delta(baseline), (10, 16));

        drop(pending);
        assert_eq!(payload_delta(baseline), (0, 0));
    }

    #[test]
    fn io_failure_fact_preserves_error_classification() {
        let error = io::Error::from_raw_os_error(32);
        let failure = IoFailure::from_error(&error);
        assert_eq!(failure.kind, error.kind());
        assert_eq!(failure.raw_os_error, Some(32));
        assert_eq!(TerminalCause::Failed(failure), TerminalCause::Failed(failure));
    }
}
