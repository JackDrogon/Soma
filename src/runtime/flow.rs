//! Typed, bounded protocol fixtures for the native core/resource boundary.
//!
//! This module deliberately has no OS handles. Peer and listener tasks use
//! these sequencing, admission, and terminal-fence rules at the core boundary;
//! later resource families adopt the same protocol as their work packages land.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::sync::Arc;

use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, TryAcquireError, mpsc};

use super::identity::{IoEpoch, PhysicalOffset, ResourceId};
use super::witness::Payload;

pub(crate) const IO_QUANTUM_BYTES: usize = 16 * 1024;
pub(crate) const DATA_ENTRY_MESSAGE_CAPACITY: usize = 64;
pub(crate) const DATA_ENTRY_BYTE_CAPACITY: usize = DATA_ENTRY_MESSAGE_CAPACITY * IO_QUANTUM_BYTES;
pub(crate) const OUTPUT_MESSAGE_CAPACITY: usize = 32;
pub(crate) const OUTPUT_CHUNK_BYTE_LIMIT: usize = IO_QUANTUM_BYTES;
pub(crate) const LIFECYCLE_FACT_CAPACITY: usize = 8;
pub(crate) const MAX_IN_FLIGHT_RESOURCE_STATES: usize = 256;

macro_rules! sequence_type {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub(crate) struct $name(u64);

        impl $name {
            pub(crate) const ZERO: Self = Self(0);

            pub(crate) const fn new(value: u64) -> Self {
                Self(value)
            }

            pub(crate) const fn get(self) -> u64 {
                self.0
            }

            fn checked_next(self) -> Option<Self> {
                self.0.checked_add(1).map(Self)
            }
        }
    };
}

sequence_type!(ReadSequence);
sequence_type!(WriteSequence);
sequence_type!(OutputSequence);
sequence_type!(LifecycleSequence);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) struct TtyChunkSequence(u64);

impl TtyChunkSequence {
    pub(crate) const fn get(self) -> u64 {
        self.0
    }
}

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
            self.chunks.pop_front();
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
        let mut state = self.state.borrow_mut();
        let submitted = state.submitted.checked_add(length as u64)?;
        let next_sequence = state.next_sequence.checked_add(1)?;
        state.chunks.try_reserve(1).ok()?;
        let sequence = TtyChunkSequence(state.next_sequence);
        state.submitted = submitted;
        state.next_sequence = next_sequence;
        state.chunks.push_back(TtyChunkProgress {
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
        let mut state = self.state.borrow_mut();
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
        let mut state = self.state.borrow_mut();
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
        let mut state = self.state.borrow_mut();
        let cutoff = state.chunks.back().map(|chunk| chunk.sequence);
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
        let state = self.state.borrow();
        (state.submitted - state.physical - state.discarded) as usize
    }

    pub(crate) fn totals(&self) -> (u64, u64, u64) {
        let state = self.state.borrow();
        (state.submitted, state.physical, state.discarded)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ResourceEpoch {
    resource: ResourceId,
    epoch: IoEpoch,
}

impl ResourceEpoch {
    pub(crate) const fn new(resource: ResourceId, epoch: IoEpoch) -> Self {
        Self { resource, epoch }
    }

    pub(crate) const fn resource(self) -> ResourceId {
        self.resource
    }

    pub(crate) const fn epoch(self) -> IoEpoch {
        self.epoch
    }
}

pub(crate) struct ReadChunk {
    source: ResourceEpoch,
    sequence: ReadSequence,
    payload: CreditedBytes,
}

impl ReadChunk {
    pub(crate) const fn source(&self) -> ResourceEpoch {
        self.source
    }

    pub(crate) const fn sequence(&self) -> ReadSequence {
        self.sequence
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        self.payload.as_slice()
    }

    pub(crate) fn len(&self) -> usize {
        self.payload.len()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct WriteProgress {
    source: ResourceEpoch,
    sequence: WriteSequence,
    physical_offset: PhysicalOffset,
}

impl WriteProgress {
    pub(crate) const fn source(self) -> ResourceEpoch {
        self.source
    }

    pub(crate) const fn sequence(self) -> WriteSequence {
        self.sequence
    }

    pub(crate) const fn physical_offset(self) -> PhysicalOffset {
        self.physical_offset
    }
}

pub(crate) enum DataFact {
    Read(ReadChunk),
    Write(WriteProgress),
}

impl DataFact {
    pub(crate) const fn source(&self) -> ResourceEpoch {
        match self {
            Self::Read(chunk) => chunk.source(),
            Self::Write(progress) => progress.source(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AdmissionAction {
    RetryAfterCapacity,
    PropagateAllocationFailure,
    RejectRequest,
    FailClosedResource,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DataAdmissionError {
    MessageSlotsFull,
    DataEntryClosed,
    ByteCreditsExhausted,
    ByteCreditsClosed,
    StorageUnavailable,
    InvalidReadLength { requested: usize },
    SequenceExhausted,
    PhysicalOffsetOverflow,
    NoWriteProgress,
}

impl DataAdmissionError {
    pub(crate) const fn action(self) -> AdmissionAction {
        match self {
            Self::MessageSlotsFull | Self::ByteCreditsExhausted => {
                AdmissionAction::RetryAfterCapacity
            }
            Self::StorageUnavailable => AdmissionAction::PropagateAllocationFailure,
            Self::InvalidReadLength { .. }
            | Self::SequenceExhausted
            | Self::PhysicalOffsetOverflow
            | Self::NoWriteProgress => AdmissionAction::RejectRequest,
            Self::DataEntryClosed | Self::ByteCreditsClosed => AdmissionAction::FailClosedResource,
        }
    }
}

pub(crate) enum DestructiveReadResult {
    Read(usize),
    WouldBlock,
    NoData,
    Cancelled,
    Failed(io::Error),
}

pub(crate) enum ReadAttemptOutcome {
    Enqueued,
    WouldBlock,
    NoData,
    Cancelled,
    Failed(io::Error),
    InvalidByteCount { returned: usize, capacity: usize },
}

#[derive(Clone)]
pub(crate) struct DataEntrySender {
    sender: mpsc::Sender<DataFact>,
    byte_credits: Arc<Semaphore>,
    byte_capacity: usize,
    #[cfg(test)]
    storage_test_state: Arc<StorageTestState>,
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
    DataEntrySender::with_limits(DATA_ENTRY_MESSAGE_CAPACITY, DATA_ENTRY_BYTE_CAPACITY)
}

impl DataEntrySender {
    fn with_limits(message_capacity: usize, byte_capacity: usize) -> (Self, DataEntryReceiver) {
        assert!(message_capacity > 0, "data entry must have a message slot");
        assert!(byte_capacity > 0, "data entry must have byte credit");
        let (sender, receiver) = mpsc::channel(message_capacity);
        (
            Self {
                sender,
                byte_credits: Arc::new(Semaphore::new(byte_capacity)),
                byte_capacity,
                #[cfg(test)]
                storage_test_state: Arc::new(StorageTestState::default()),
            },
            DataEntryReceiver { receiver },
        )
    }

    fn try_reserve_message(&self) -> Result<mpsc::OwnedPermit<DataFact>, DataAdmissionError> {
        self.sender
            .clone()
            .try_reserve_owned()
            .map_err(|error| match error {
                TrySendError::Full(_) => DataAdmissionError::MessageSlotsFull,
                TrySendError::Closed(_) => DataAdmissionError::DataEntryClosed,
            })
    }

    fn try_reserve_bytes(&self, length: usize) -> Result<OwnedSemaphorePermit, DataAdmissionError> {
        let permits = u32::try_from(length)
            .map_err(|_| DataAdmissionError::InvalidReadLength { requested: length })?;
        Arc::clone(&self.byte_credits)
            .try_acquire_many_owned(permits)
            .map_err(|error| match error {
                TryAcquireError::NoPermits => DataAdmissionError::ByteCreditsExhausted,
                TryAcquireError::Closed => DataAdmissionError::ByteCreditsClosed,
            })
    }

    fn try_allocate(&self, length: usize) -> Result<PreparedStorage, DataAdmissionError> {
        #[cfg(test)]
        if self.storage_test_state.take_failure() {
            return Err(DataAdmissionError::StorageUnavailable);
        }

        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(length)
            .map_err(|_| DataAdmissionError::StorageUnavailable)?;
        bytes.resize(length, 0);
        Ok(PreparedStorage {
            witness: Payload::hold(bytes.len(), bytes.capacity()),
            bytes,
            #[cfg(test)]
            allocation: StorageAllocation::new(Arc::clone(&self.storage_test_state), length),
        })
    }

    /// Report the shared data entry's message slots and byte credits.
    ///
    /// `queued` comes from the receiver because the sender cannot tell a
    /// message already in the queue from a permit a producer still holds; the
    /// difference is what makes an unreleased reservation visible.
    #[cfg(any(test, soma_internal_resource_probe))]
    pub(crate) fn census(&self, census: &mut super::census::ResourceCensus, queued: usize) {
        census.add_message_slots(self.sender.max_capacity(), self.sender.capacity(), queued);
        census.add_byte_credits(self.byte_capacity, self.byte_credits.available_permits());
    }

    #[cfg(test)]
    fn fail_next_storage_allocation(&self) {
        self.storage_test_state.fail_next();
    }

    #[cfg(test)]
    fn available_byte_credits(&self) -> usize {
        self.byte_credits.available_permits()
    }

    #[cfg(test)]
    fn active_storage_bytes(&self) -> usize {
        self.storage_test_state.active_bytes()
    }
}

impl DataEntryReceiver {
    pub(crate) fn poll_recv(
        &mut self,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<DataFact>> {
        self.receiver.poll_recv(cx)
    }

    #[cfg(any(test, soma_internal_resource_probe))]
    pub(crate) fn queued(&self) -> usize {
        self.receiver.len()
    }

    pub(crate) fn try_recv_entry(&mut self) -> TryDataEntry {
        match self.receiver.try_recv() {
            Ok(fact) => TryDataEntry::Ready(fact),
            Err(mpsc::error::TryRecvError::Empty) => TryDataEntry::Empty,
            Err(mpsc::error::TryRecvError::Disconnected) => TryDataEntry::Closed,
        }
    }

    #[cfg(test)]
    fn try_recv(&mut self) -> Result<DataFact, mpsc::error::TryRecvError> {
        self.receiver.try_recv()
    }

    #[cfg(test)]
    fn close(&mut self) {
        self.receiver.close();
    }
}

/// Storage reserved for one read, before the read decides how much of it is
/// real payload.
///
/// The witness starts out covering the whole allocation, so a reservation
/// abandoned before it is committed still counts against the role.
struct PreparedStorage {
    bytes: Vec<u8>,
    witness: Payload,
    #[cfg(test)]
    allocation: StorageAllocation,
}

impl PreparedStorage {
    fn writable(&mut self) -> &mut [u8] {
        &mut self.bytes
    }

    /// Keep only the bytes the read actually produced. The allocation behind
    /// them does not shrink, so the witness reports a shorter payload over the
    /// same storage rather than pretending both fell together.
    fn commit(mut self, length: usize, credits: OwnedSemaphorePermit) -> CreditedBytes {
        self.bytes.truncate(length);
        let mut witness = self.witness;
        witness.reshape(self.bytes.len(), self.bytes.capacity());
        CreditedBytes {
            bytes: self.bytes,
            credits,
            witness,
            #[cfg(test)]
            allocation: self.allocation,
        }
    }
}

struct CreditedBytes {
    bytes: Vec<u8>,
    credits: OwnedSemaphorePermit,
    #[expect(dead_code, reason = "the witness is the point; it is never read")]
    witness: Payload,
    #[cfg(test)]
    allocation: StorageAllocation,
}

impl CreditedBytes {
    fn as_slice(&self) -> &[u8] {
        &self.bytes
    }

    fn len(&self) -> usize {
        self.bytes.len()
    }
}

pub(crate) struct ResourceFlowProducer {
    source: ResourceEpoch,
    data_entry: DataEntrySender,
    next_read: ReadSequence,
    next_write: WriteSequence,
    physical_offset: PhysicalOffset,
}

impl ResourceFlowProducer {
    pub(crate) fn new(source: ResourceEpoch, data_entry: DataEntrySender) -> Self {
        Self {
            source,
            data_entry,
            next_read: ReadSequence::ZERO,
            next_write: WriteSequence::ZERO,
            physical_offset: PhysicalOffset::ZERO,
        }
    }

    /// Reserves the message slot, byte credit, and fallible storage before the
    /// closure may consume its source. The closure is synchronous by design, so
    /// no reservation can be retained across a readiness wait.
    pub(crate) fn try_read_ready(
        &mut self,
        requested: usize,
        read: impl FnOnce(&mut [u8]) -> DestructiveReadResult,
    ) -> Result<ReadAttemptOutcome, DataAdmissionError> {
        if requested == 0
            || requested > IO_QUANTUM_BYTES
            || requested > self.data_entry.byte_capacity
        {
            return Err(DataAdmissionError::InvalidReadLength { requested });
        }
        let following_sequence = self
            .next_read
            .checked_next()
            .ok_or(DataAdmissionError::SequenceExhausted)?;

        let message = self.data_entry.try_reserve_message()?;
        let credits = self.data_entry.try_reserve_bytes(requested)?;
        let mut storage = self.data_entry.try_allocate(requested)?;

        match read(storage.writable()) {
            DestructiveReadResult::Read(0) | DestructiveReadResult::NoData => {
                Ok(ReadAttemptOutcome::NoData)
            }
            DestructiveReadResult::Read(length) if length <= requested => {
                let payload = storage.commit(length, credits);
                message.send(DataFact::Read(ReadChunk {
                    source: self.source,
                    sequence: self.next_read,
                    payload,
                }));
                self.next_read = following_sequence;
                Ok(ReadAttemptOutcome::Enqueued)
            }
            DestructiveReadResult::Read(returned) => Ok(ReadAttemptOutcome::InvalidByteCount {
                returned,
                capacity: requested,
            }),
            DestructiveReadResult::WouldBlock => Ok(ReadAttemptOutcome::WouldBlock),
            DestructiveReadResult::Cancelled => Ok(ReadAttemptOutcome::Cancelled),
            DestructiveReadResult::Failed(error) => Ok(ReadAttemptOutcome::Failed(error)),
        }
    }

    pub(crate) fn try_report_write(&mut self, written: usize) -> Result<(), DataAdmissionError> {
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
        let message = self.data_entry.try_reserve_message()?;

        message.send(DataFact::Write(WriteProgress {
            source: self.source,
            sequence: self.next_write,
            physical_offset,
        }));
        self.next_write = following_sequence;
        self.physical_offset = physical_offset;
        Ok(())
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
        message.send(DataFact::Write(WriteProgress {
            source: self.source,
            sequence: self.next_write,
            physical_offset,
        }));
        self.next_write = following_sequence;
        self.physical_offset = physical_offset;
        Ok(())
    }

    pub(crate) const fn read_fence(&self, cause: TerminalCause) -> ReadTerminalFence {
        ReadTerminalFence {
            source: self.source,
            next_sequence: self.next_read,
            cause,
        }
    }

    pub(crate) const fn write_fence(&self, cause: TerminalCause) -> WriteTerminalFence {
        WriteTerminalFence {
            source: self.source,
            next_sequence: self.next_write,
            physical_offset: self.physical_offset,
            cause,
        }
    }

    #[cfg(test)]
    fn set_sequences_for_test(&mut self, read: ReadSequence, write: WriteSequence) {
        self.next_read = read;
        self.next_write = write;
    }

    #[cfg(test)]
    fn set_physical_offset_for_test(&mut self, offset: PhysicalOffset) {
        self.physical_offset = offset;
    }
}

pub(crate) struct OutputChunk {
    destination: ResourceEpoch,
    sequence: OutputSequence,
    bytes: Vec<u8>,
    /// Held while the chunk owns the bytes. Returning them to the caller or
    /// handing them to the writing task releases it, so the chunk and its new
    /// owner never both report the same payload.
    witness: Payload,
}

impl OutputChunk {
    pub(crate) const fn destination(&self) -> ResourceEpoch {
        self.destination
    }

    pub(crate) const fn sequence(&self) -> OutputSequence {
        self.sequence
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OutputEnqueueErrorKind {
    Full,
    Closed,
    ChunkTooLarge,
    SequenceExhausted,
}

#[derive(Debug)]
pub(crate) struct OutputEnqueueError {
    kind: OutputEnqueueErrorKind,
    bytes: Vec<u8>,
}

impl OutputEnqueueError {
    pub(crate) const fn kind(&self) -> OutputEnqueueErrorKind {
        self.kind
    }

    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

pub(crate) struct OutputSender {
    destination: ResourceEpoch,
    sender: mpsc::Sender<OutputChunk>,
    next_sequence: OutputSequence,
}

pub(crate) struct OutputReceiver {
    receiver: mpsc::Receiver<OutputChunk>,
}

pub(crate) fn output_channel(destination: ResourceEpoch) -> (OutputSender, OutputReceiver) {
    let (sender, receiver) = mpsc::channel(OUTPUT_MESSAGE_CAPACITY);
    (
        OutputSender {
            destination,
            sender,
            next_sequence: OutputSequence::ZERO,
        },
        OutputReceiver { receiver },
    )
}

impl OutputSender {
    pub(crate) fn try_enqueue(&mut self, bytes: Vec<u8>) -> Result<(), OutputEnqueueError> {
        if bytes.len() > OUTPUT_CHUNK_BYTE_LIMIT {
            return Err(OutputEnqueueError {
                kind: OutputEnqueueErrorKind::ChunkTooLarge,
                bytes,
            });
        }
        let Some(following_sequence) = self.next_sequence.checked_next() else {
            return Err(OutputEnqueueError {
                kind: OutputEnqueueErrorKind::SequenceExhausted,
                bytes,
            });
        };
        let chunk = OutputChunk {
            witness: Payload::hold(bytes.len(), bytes.capacity()),
            destination: self.destination,
            sequence: self.next_sequence,
            bytes,
        };
        match self.sender.try_send(chunk) {
            Ok(()) => {
                self.next_sequence = following_sequence;
                Ok(())
            }
            Err(error) => {
                let kind = match &error {
                    TrySendError::Full(_) => OutputEnqueueErrorKind::Full,
                    TrySendError::Closed(_) => OutputEnqueueErrorKind::Closed,
                };
                Err(OutputEnqueueError {
                    kind,
                    bytes: error.into_inner().into_bytes(),
                })
            }
        }
    }

    pub(crate) const fn accepted_fence(&self) -> OutputSequence {
        self.next_sequence
    }

    #[cfg(test)]
    fn set_sequence_for_test(&mut self, sequence: OutputSequence) {
        self.next_sequence = sequence;
    }
}

impl OutputReceiver {
    pub(crate) fn try_recv(&mut self) -> Result<OutputChunk, mpsc::error::TryRecvError> {
        self.receiver.try_recv()
    }

    #[cfg(test)]
    fn close(&mut self) {
        self.receiver.close();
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

    /// Hand the buffer to an owner that reports the same bytes from its own
    /// storage from now on.
    pub(crate) fn take(self) -> Vec<u8> {
        self.bytes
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
        self.bytes.fmt(formatter)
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
        self.cursor == self.bytes.len()
    }

    pub(crate) fn advance(&mut self, written: usize) {
        self.cursor += written;
        self.restate();
    }

    /// Coalesce a newly queued chunk into this one, dropping the prefix the
    /// descriptor has already taken so that it is never written twice.
    pub(crate) fn absorb(&mut self, bytes: &mut Vec<u8>) {
        self.bytes.drain(..self.cursor);
        self.cursor = 0;
        self.bytes.append(bytes);
        self.restate();
    }

    fn restate(&mut self) {
        self.witness
            .reshape(self.remaining().len(), self.bytes.capacity());
    }

    /// The whole buffer and the cursor into it, so a test can tell a written
    /// prefix that was dropped from one that is merely skipped.
    #[cfg(test)]
    pub(crate) fn parts(&self) -> (&[u8], usize) {
        (&self.bytes, self.cursor)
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
        Self { kind, raw_os_error }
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
pub(crate) struct ReadTerminalFence {
    source: ResourceEpoch,
    next_sequence: ReadSequence,
    cause: TerminalCause,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct WriteTerminalFence {
    source: ResourceEpoch,
    next_sequence: WriteSequence,
    physical_offset: PhysicalOffset,
    cause: TerminalCause,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TerminalFence {
    Read(ReadTerminalFence),
    Write(WriteTerminalFence),
}

impl TerminalFence {
    const fn source(self) -> ResourceEpoch {
        match self {
            Self::Read(fence) => fence.source,
            Self::Write(fence) => fence.source,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LifecycleKind {
    Terminal(TerminalFence),
    CancelRequested,
    CloseRequested,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LifecycleFact {
    source: ResourceEpoch,
    sequence: LifecycleSequence,
    kind: LifecycleKind,
}

impl LifecycleFact {
    pub(crate) const fn source(self) -> ResourceEpoch {
        self.source
    }

    pub(crate) const fn sequence(self) -> LifecycleSequence {
        self.sequence
    }

    pub(crate) const fn kind(self) -> LifecycleKind {
        self.kind
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LifecycleAdmissionError {
    StorageUnavailable,
}

#[derive(Debug)]
pub(crate) struct LifecyclePublishError {
    kind: LifecycleKind,
}

impl LifecyclePublishError {
    pub(crate) const fn into_kind(self) -> LifecycleKind {
        self.kind
    }
}

pub(crate) struct LifecycleRoute {
    source: ResourceEpoch,
    next_sequence: LifecycleSequence,
    facts: VecDeque<LifecycleFact>,
    notification: Notify,
}

impl LifecycleRoute {
    pub(crate) fn try_new(source: ResourceEpoch) -> Result<Self, LifecycleAdmissionError> {
        let mut facts = VecDeque::new();
        facts
            .try_reserve_exact(LIFECYCLE_FACT_CAPACITY)
            .map_err(|_| LifecycleAdmissionError::StorageUnavailable)?;
        Ok(Self {
            source,
            next_sequence: LifecycleSequence::ZERO,
            facts,
            notification: Notify::new(),
        })
    }

    pub(crate) fn publish(&mut self, kind: LifecycleKind) -> Result<(), LifecyclePublishError> {
        if self.facts.len() == LIFECYCLE_FACT_CAPACITY
            || matches!(kind, LifecycleKind::Terminal(fence) if fence.source() != self.source)
        {
            return Err(LifecyclePublishError { kind });
        }
        let Some(following_sequence) = self.next_sequence.checked_next() else {
            return Err(LifecyclePublishError { kind });
        };
        self.facts.push_back(LifecycleFact {
            source: self.source,
            sequence: self.next_sequence,
            kind,
        });
        self.next_sequence = following_sequence;
        self.notification.notify_one();
        Ok(())
    }

    pub(crate) async fn notified(&self) {
        self.notification.notified().await;
    }

    pub(crate) fn pop(&mut self) -> Option<LifecycleFact> {
        self.facts.pop_front()
    }

    #[cfg(test)]
    fn set_sequence_for_test(&mut self, sequence: LifecycleSequence) {
        self.next_sequence = sequence;
    }
}

#[derive(Default)]
pub(crate) struct TaskResiduals {
    pub(crate) read: Option<ReadChunk>,
    pub(crate) output: Option<OutputChunk>,
}

impl TaskResiduals {
    pub(crate) fn is_empty(&self) -> bool {
        self.read.is_none() && self.output.is_none()
    }
}

pub(crate) struct IoTaskExit {
    source: ResourceEpoch,
    read_fence: ReadTerminalFence,
    write_fence: WriteTerminalFence,
    residuals: TaskResiduals,
}

impl IoTaskExit {
    pub(crate) fn new(
        source: ResourceEpoch,
        read_fence: ReadTerminalFence,
        write_fence: WriteTerminalFence,
        residuals: TaskResiduals,
    ) -> Self {
        Self {
            source,
            read_fence,
            write_fence,
            residuals,
        }
    }

    pub(crate) const fn source(&self) -> ResourceEpoch {
        self.source
    }

    pub(crate) fn into_residuals(self) -> TaskResiduals {
        self.residuals
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FlowProtocolError {
    StaleFact,
    UnexpectedReadSequence {
        expected: ReadSequence,
        actual: ReadSequence,
    },
    UnexpectedWriteSequence {
        expected: WriteSequence,
        actual: WriteSequence,
    },
    ReadSequenceExhausted,
    WriteSequenceExhausted,
    PhysicalOffsetRegressed,
    DuplicateExit,
    MismatchedExitFence,
}

pub(crate) enum ExitObservation {
    Stale,
    Current {
        residuals: TaskResiduals,
        terminal_ready: bool,
    },
}

pub(crate) struct CoreFlowState {
    source: ResourceEpoch,
    next_read: ReadSequence,
    next_write: WriteSequence,
    physical_offset: PhysicalOffset,
    terminal: Option<TerminalState>,
}

struct TerminalState {
    read_fence: ReadTerminalFence,
    write_fence: WriteTerminalFence,
}

impl CoreFlowState {
    pub(crate) const fn new(source: ResourceEpoch) -> Self {
        Self {
            source,
            next_read: ReadSequence::ZERO,
            next_write: WriteSequence::ZERO,
            physical_offset: PhysicalOffset::ZERO,
            terminal: None,
        }
    }

    pub(crate) fn consume(&mut self, fact: DataFact) -> Result<bool, FlowProtocolError> {
        match fact {
            DataFact::Read(chunk) => {
                if chunk.source != self.source {
                    return Err(FlowProtocolError::StaleFact);
                }
                if chunk.sequence != self.next_read {
                    return Err(FlowProtocolError::UnexpectedReadSequence {
                        expected: self.next_read,
                        actual: chunk.sequence,
                    });
                }
                self.next_read = self
                    .next_read
                    .checked_next()
                    .ok_or(FlowProtocolError::ReadSequenceExhausted)?;
            }
            DataFact::Write(progress) => {
                if progress.source != self.source {
                    return Err(FlowProtocolError::StaleFact);
                }
                if progress.sequence != self.next_write {
                    return Err(FlowProtocolError::UnexpectedWriteSequence {
                        expected: self.next_write,
                        actual: progress.sequence,
                    });
                }
                if progress.physical_offset <= self.physical_offset {
                    return Err(FlowProtocolError::PhysicalOffsetRegressed);
                }
                self.next_write = self
                    .next_write
                    .checked_next()
                    .ok_or(FlowProtocolError::WriteSequenceExhausted)?;
                self.physical_offset = progress.physical_offset;
            }
        }
        Ok(self.terminal_ready())
    }

    pub(crate) fn observe_exit(
        &mut self,
        mut exit: IoTaskExit,
    ) -> Result<ExitObservation, FlowProtocolError> {
        if exit.source != self.source {
            return Ok(ExitObservation::Stale);
        }
        if exit.read_fence.source != self.source || exit.write_fence.source != self.source {
            return Err(FlowProtocolError::MismatchedExitFence);
        }
        if self.terminal.is_some() {
            return Err(FlowProtocolError::DuplicateExit);
        }
        if exit.write_fence.physical_offset < self.physical_offset {
            return Err(FlowProtocolError::PhysicalOffsetRegressed);
        }

        let residuals = std::mem::take(&mut exit.residuals);
        self.terminal = Some(TerminalState {
            read_fence: exit.read_fence,
            write_fence: exit.write_fence,
        });
        Ok(ExitObservation::Current {
            residuals,
            terminal_ready: self.terminal_ready(),
        })
    }

    pub(crate) fn terminal_ready(&self) -> bool {
        let Some(terminal) = &self.terminal else {
            return false;
        };
        self.next_read == terminal.read_fence.next_sequence
            && self.next_write == terminal.write_fence.next_sequence
            && self.physical_offset == terminal.write_fence.physical_offset
    }

    pub(crate) fn terminal_pending(&self) -> bool {
        self.terminal.is_some() && !self.terminal_ready()
    }
}

pub(crate) struct CoreFlowTable {
    states: Vec<CoreFlowState>,
    capacity: usize,
}

pub(crate) enum TrackFlowError {
    AtCapacity(CoreFlowState),
    StorageUnavailable(CoreFlowState),
    AlreadyTracked(CoreFlowState),
}

impl CoreFlowTable {
    pub(crate) fn new() -> Self {
        Self {
            states: Vec::new(),
            capacity: MAX_IN_FLIGHT_RESOURCE_STATES,
        }
    }

    pub(crate) fn try_track(&mut self, state: CoreFlowState) -> Result<(), TrackFlowError> {
        if self
            .states
            .iter()
            .any(|tracked| tracked.source == state.source)
        {
            return Err(TrackFlowError::AlreadyTracked(state));
        }
        if self.states.len() == self.capacity {
            return Err(TrackFlowError::AtCapacity(state));
        }
        if self.states.try_reserve(1).is_err() {
            return Err(TrackFlowError::StorageUnavailable(state));
        }
        self.states.push(state);
        Ok(())
    }

    #[cfg(test)]
    fn with_capacity_for_test(capacity: usize) -> Self {
        Self {
            states: Vec::new(),
            capacity,
        }
    }
}

#[cfg(test)]
#[derive(Default)]
struct StorageTestState {
    fail_next: std::sync::atomic::AtomicBool,
    active_bytes: std::sync::atomic::AtomicUsize,
}

#[cfg(test)]
impl StorageTestState {
    fn fail_next(&self) {
        self.fail_next
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    fn take_failure(&self) -> bool {
        self.fail_next
            .swap(false, std::sync::atomic::Ordering::SeqCst)
    }

    fn active_bytes(&self) -> usize {
        self.active_bytes.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[cfg(test)]
struct StorageAllocation {
    state: Arc<StorageTestState>,
    bytes: usize,
}

#[cfg(test)]
impl StorageAllocation {
    fn new(state: Arc<StorageTestState>, bytes: usize) -> Self {
        state
            .active_bytes
            .fetch_add(bytes, std::sync::atomic::Ordering::SeqCst);
        Self { state, bytes }
    }
}

#[cfg(test)]
impl Drop for StorageAllocation {
    fn drop(&mut self) {
        self.state
            .active_bytes
            .fetch_sub(self.bytes, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(test)]
#[path = "flow_tests.rs"]
mod tests;
