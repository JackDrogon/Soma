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
                self.0
                    .checked_add(1)
                    .map(Self)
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
        state
            .chunks
            .try_reserve(1)
            .ok()?;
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

    pub(crate) fn totals(&self) -> (u64, u64, u64) {
        let state = self
            .state
            .borrow();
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
        self.payload
            .as_slice()
    }

    pub(crate) fn len(&self) -> usize {
        self.payload
            .len()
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
    InvalidReadLength {
        requested: usize,
    },
    SequenceExhausted,
    PhysicalOffsetOverflow,
    NoWriteProgress,
}

impl DataAdmissionError {
    pub(crate) const fn action(self) -> AdmissionAction {
        match self {
            Self::MessageSlotsFull | Self::ByteCreditsExhausted => AdmissionAction::RetryAfterCapacity,
            Self::StorageUnavailable => AdmissionAction::PropagateAllocationFailure,
            Self::InvalidReadLength {
                ..
            }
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
    InvalidByteCount {
        returned: usize,
        capacity: usize,
    },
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
            DataEntryReceiver {
                receiver,
            },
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
        let permits = u32::try_from(length).map_err(|_| DataAdmissionError::InvalidReadLength {
            requested: length,
        })?;
        Arc::clone(&self.byte_credits)
            .try_acquire_many_owned(permits)
            .map_err(|error| match error {
                TryAcquireError::NoPermits => DataAdmissionError::ByteCreditsExhausted,
                TryAcquireError::Closed => DataAdmissionError::ByteCreditsClosed,
            })
    }

    fn try_allocate(&self, length: usize) -> Result<PreparedStorage, DataAdmissionError> {
        #[cfg(test)]
        if self
            .storage_test_state
            .take_failure()
        {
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
        census.add_message_slots(
            self.sender
                .max_capacity(),
            self.sender
                .capacity(),
            queued,
        );
        census.add_byte_credits(
            self.byte_capacity,
            self.byte_credits
                .available_permits(),
        );
    }

    #[cfg(test)]
    fn fail_next_storage_allocation(&self) {
        self.storage_test_state
            .fail_next();
    }

    #[cfg(test)]
    fn available_byte_credits(&self) -> usize {
        self.byte_credits
            .available_permits()
    }

    #[cfg(test)]
    fn active_storage_bytes(&self) -> usize {
        self.storage_test_state
            .active_bytes()
    }
}

impl DataEntryReceiver {
    pub(crate) fn poll_recv(&mut self, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<DataFact>> {
        self.receiver
            .poll_recv(cx)
    }

    #[cfg(any(test, soma_internal_resource_probe))]
    pub(crate) fn queued(&self) -> usize {
        self.receiver
            .len()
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

    #[cfg(test)]
    fn try_recv(&mut self) -> Result<DataFact, mpsc::error::TryRecvError> {
        self.receiver
            .try_recv()
    }

    #[cfg(test)]
    fn close(&mut self) {
        self.receiver
            .close();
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
        self.bytes
            .truncate(length);
        let mut witness = self.witness;
        witness.reshape(
            self.bytes
                .len(),
            self.bytes
                .capacity(),
        );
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
        self.bytes
            .len()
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
            || requested
                > self
                    .data_entry
                    .byte_capacity
        {
            return Err(DataAdmissionError::InvalidReadLength {
                requested,
            });
        }
        let following_sequence = self
            .next_read
            .checked_next()
            .ok_or(DataAdmissionError::SequenceExhausted)?;

        let message = self
            .data_entry
            .try_reserve_message()?;
        let credits = self
            .data_entry
            .try_reserve_bytes(requested)?;
        let mut storage = self
            .data_entry
            .try_allocate(requested)?;

        match read(storage.writable()) {
            DestructiveReadResult::Read(0) | DestructiveReadResult::NoData => Ok(ReadAttemptOutcome::NoData),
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
        let message = self
            .data_entry
            .try_reserve_message()?;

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
        OutputReceiver {
            receiver,
        },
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
        let Some(following_sequence) = self
            .next_sequence
            .checked_next()
        else {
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
        match self
            .sender
            .try_send(chunk)
        {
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
                    bytes: error
                        .into_inner()
                        .into_bytes(),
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
        self.receiver
            .try_recv()
    }

    #[cfg(test)]
    fn close(&mut self) {
        self.receiver
            .close();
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
        if self
            .facts
            .len()
            == LIFECYCLE_FACT_CAPACITY
            || matches!(kind, LifecycleKind::Terminal(fence) if fence.source() != self.source)
        {
            return Err(LifecyclePublishError {
                kind,
            });
        }
        let Some(following_sequence) = self
            .next_sequence
            .checked_next()
        else {
            return Err(LifecyclePublishError {
                kind,
            });
        };
        self.facts
            .push_back(LifecycleFact {
                source: self.source,
                sequence: self.next_sequence,
                kind,
            });
        self.next_sequence = following_sequence;
        self.notification
            .notify_one();
        Ok(())
    }

    pub(crate) async fn notified(&self) {
        self.notification
            .notified()
            .await;
    }

    pub(crate) fn pop(&mut self) -> Option<LifecycleFact> {
        self.facts
            .pop_front()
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
        self.read
            .is_none()
            && self
                .output
                .is_none()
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

    pub(crate) fn observe_exit(&mut self, mut exit: IoTaskExit) -> Result<ExitObservation, FlowProtocolError> {
        if exit.source != self.source {
            return Ok(ExitObservation::Stale);
        }
        if exit
            .read_fence
            .source
            != self.source
            || exit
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
        self.next_read
            == terminal
                .read_fence
                .next_sequence
            && self.next_write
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
        if self
            .states
            .len()
            == self.capacity
        {
            return Err(TrackFlowError::AtCapacity(state));
        }
        if self
            .states
            .try_reserve(1)
            .is_err()
        {
            return Err(TrackFlowError::StorageUnavailable(state));
        }
        self.states
            .push(state);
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
        self.active_bytes
            .load(std::sync::atomic::Ordering::SeqCst)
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
        Self {
            state,
            bytes,
        }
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
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::runtime::witness::{LiveCounts, live_counts};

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
        assert_eq!(progress.totals(), (13, 3, 0));

        let discarded = progress.discard_submitted();
        assert_eq!(discarded.cutoff, Some(second));
        assert_eq!(discarded.bytes, 10);
        assert_eq!(progress.totals(), (13, 3, 10));
        assert_eq!(progress.outstanding(), 0);

        assert_eq!(
            progress
                .discard_submitted()
                .bytes,
            0
        );
        assert_eq!(progress.totals(), (13, 3, 10));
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
        assert_eq!(progress.totals(), (11, 2, 2));
    }

    fn resource(slot: u32) -> ResourceId {
        ResourceId::new(slot, 1).expect("test resource identity is valid")
    }

    fn source(slot: u32, epoch: u64) -> ResourceEpoch {
        ResourceEpoch::new(resource(slot), IoEpoch::new(epoch).expect("test epoch is nonzero"))
    }

    fn write_bytes(buffer: &mut [u8], bytes: &[u8]) -> DestructiveReadResult {
        buffer[..bytes.len()].copy_from_slice(bytes);
        DestructiveReadResult::Read(bytes.len())
    }

    fn enqueue_read(producer: &mut ResourceFlowProducer, bytes: &[u8]) {
        assert!(matches!(
            producer.try_read_ready(bytes.len(), |buffer| write_bytes(buffer, bytes)),
            Ok(ReadAttemptOutcome::Enqueued)
        ));
    }

    #[test]
    fn protocol_bounds_are_concrete_internal_values() {
        assert_eq!(IO_QUANTUM_BYTES, 16 * 1024);
        assert_eq!(DATA_ENTRY_MESSAGE_CAPACITY, 64);
        assert_eq!(DATA_ENTRY_BYTE_CAPACITY, 1024 * 1024);
        assert_eq!(OUTPUT_MESSAGE_CAPACITY, 32);
        assert_eq!(OUTPUT_CHUNK_BYTE_LIMIT, IO_QUANTUM_BYTES);
        assert_eq!(LIFECYCLE_FACT_CAPACITY, 8);
        assert_eq!(MAX_IN_FLIGHT_RESOURCE_STATES, 256);
    }

    #[test]
    fn destructive_read_runs_only_after_all_reservations_and_commits_without_growth() {
        let (entry, mut receiver) = data_entry();
        let mut producer = ResourceFlowProducer::new(source(1, 1), entry.clone());
        let source_calls = Cell::new(0);

        let outcome = producer
            .try_read_ready(4, |buffer| {
                source_calls.set(source_calls.get() + 1);
                assert_eq!(buffer.len(), 4);
                write_bytes(buffer, b"a\0\xffz")
            })
            .expect("admission failed");
        assert!(matches!(outcome, ReadAttemptOutcome::Enqueued));
        assert_eq!(source_calls.get(), 1);
        assert_eq!(entry.available_byte_credits(), DATA_ENTRY_BYTE_CAPACITY - 4);
        assert_eq!(entry.active_storage_bytes(), 4);

        let DataFact::Read(chunk) = receiver
            .try_recv()
            .expect("read chunk was not enqueued")
        else {
            panic!("write progress replaced read chunk");
        };
        assert_eq!(chunk.source(), source(1, 1));
        assert_eq!(chunk.sequence(), ReadSequence::ZERO);
        assert_eq!(chunk.len(), 4);
        assert_eq!(chunk.bytes(), b"a\0\xffz");
        drop(chunk);

        assert_eq!(entry.available_byte_credits(), DATA_ENTRY_BYTE_CAPACITY);
        assert_eq!(entry.active_storage_bytes(), 0);
    }

    #[test]
    fn message_slot_failure_does_not_read_or_take_byte_credit() {
        let (entry, _receiver) = DataEntrySender::with_limits(1, 8);
        let mut producer = ResourceFlowProducer::new(source(1, 1), entry.clone());
        producer
            .try_report_write(1)
            .expect("failed to occupy the only message slot");
        let source_calls = Cell::new(0);

        let error = producer
            .try_read_ready(4, |_| {
                source_calls.set(source_calls.get() + 1);
                DestructiveReadResult::NoData
            })
            .err()
            .expect("full message queue admitted a read");
        assert_eq!(error, DataAdmissionError::MessageSlotsFull);
        assert_eq!(error.action(), AdmissionAction::RetryAfterCapacity);
        assert_eq!(source_calls.get(), 0);
        assert_eq!(entry.available_byte_credits(), 8);
        assert_eq!(entry.active_storage_bytes(), 0);
    }

    #[test]
    fn byte_credit_failure_returns_the_reserved_message_slot_without_reading() {
        let (entry, mut receiver) = DataEntrySender::with_limits(2, 1);
        let mut producer = ResourceFlowProducer::new(source(1, 1), entry.clone());
        enqueue_read(&mut producer, b"a");
        assert_eq!(
            entry
                .sender
                .capacity(),
            1
        );
        let source_calls = Cell::new(0);

        let error = producer
            .try_read_ready(1, |_| {
                source_calls.set(source_calls.get() + 1);
                DestructiveReadResult::NoData
            })
            .err()
            .expect("exhausted byte credit admitted a read");
        assert_eq!(error, DataAdmissionError::ByteCreditsExhausted);
        assert_eq!(source_calls.get(), 0);
        assert_eq!(
            entry
                .sender
                .capacity(),
            1,
            "message permit was retained"
        );

        drop(
            receiver
                .try_recv()
                .expect("credited chunk disappeared"),
        );
        assert_eq!(entry.available_byte_credits(), 1);
    }

    #[test]
    fn fallible_storage_failure_returns_message_and_byte_reservations() {
        let (entry, _receiver) = DataEntrySender::with_limits(1, 8);
        let mut producer = ResourceFlowProducer::new(source(1, 1), entry.clone());
        entry.fail_next_storage_allocation();
        let source_calls = Cell::new(0);

        let error = producer
            .try_read_ready(4, |_| {
                source_calls.set(source_calls.get() + 1);
                DestructiveReadResult::NoData
            })
            .err()
            .expect("injected allocation failure admitted a read");
        assert_eq!(error, DataAdmissionError::StorageUnavailable);
        assert_eq!(error.action(), AdmissionAction::PropagateAllocationFailure);
        assert_eq!(source_calls.get(), 0);
        assert_eq!(
            entry
                .sender
                .capacity(),
            1
        );
        assert_eq!(entry.available_byte_credits(), 8);
        assert_eq!(entry.active_storage_bytes(), 0);
    }

    #[test]
    fn nonproductive_read_results_release_every_reservation() {
        let cases = [
            DestructiveReadResult::WouldBlock,
            DestructiveReadResult::NoData,
            DestructiveReadResult::Read(0),
            DestructiveReadResult::Cancelled,
            DestructiveReadResult::Failed(io::Error::new(io::ErrorKind::BrokenPipe, "fixture")),
            DestructiveReadResult::Read(5),
        ];

        for result in cases {
            let (entry, mut receiver) = DataEntrySender::with_limits(1, 8);
            let mut producer = ResourceFlowProducer::new(source(1, 1), entry.clone());
            let outcome = producer
                .try_read_ready(4, |_| result)
                .expect("nonproductive read was rejected during admission");
            assert!(matches!(
                outcome,
                ReadAttemptOutcome::WouldBlock
                    | ReadAttemptOutcome::NoData
                    | ReadAttemptOutcome::Cancelled
                    | ReadAttemptOutcome::Failed(_)
                    | ReadAttemptOutcome::InvalidByteCount { .. }
            ));
            assert_eq!(
                entry
                    .sender
                    .capacity(),
                1
            );
            assert_eq!(entry.available_byte_credits(), 8);
            assert_eq!(entry.active_storage_bytes(), 0);
            assert!(matches!(receiver.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
        }
    }

    #[test]
    fn closed_data_entry_and_bounds_fail_before_destructive_read() {
        let (entry, mut receiver) = DataEntrySender::with_limits(1, IO_QUANTUM_BYTES);
        receiver.close();
        let mut producer = ResourceFlowProducer::new(source(1, 1), entry.clone());
        let source_calls = Cell::new(0);

        let closed = producer
            .try_read_ready(1, |_| {
                source_calls.set(source_calls.get() + 1);
                DestructiveReadResult::NoData
            })
            .err()
            .expect("closed entry admitted a read");
        assert_eq!(closed, DataAdmissionError::DataEntryClosed);
        assert_eq!(closed.action(), AdmissionAction::FailClosedResource);

        for requested in [0, IO_QUANTUM_BYTES + 1] {
            let error = producer
                .try_read_ready(requested, |_| {
                    source_calls.set(source_calls.get() + 1);
                    DestructiveReadResult::NoData
                })
                .err()
                .expect("invalid read length was accepted");
            assert_eq!(
                error,
                DataAdmissionError::InvalidReadLength {
                    requested
                }
            );
            assert_eq!(error.action(), AdmissionAction::RejectRequest);
        }
        assert_eq!(source_calls.get(), 0);
    }

    #[test]
    fn sequence_and_physical_offset_overflow_never_consume_or_enqueue() {
        let (entry, mut receiver) = data_entry();
        let mut producer = ResourceFlowProducer::new(source(1, 1), entry);
        producer.set_sequences_for_test(ReadSequence::new(u64::MAX), WriteSequence::new(u64::MAX));
        let source_calls = Cell::new(0);

        assert!(matches!(
            producer.try_read_ready(1, |_| {
                source_calls.set(source_calls.get() + 1);
                DestructiveReadResult::NoData
            }),
            Err(DataAdmissionError::SequenceExhausted)
        ));
        assert_eq!(producer.try_report_write(1), Err(DataAdmissionError::SequenceExhausted));
        producer.set_sequences_for_test(ReadSequence::ZERO, WriteSequence::ZERO);
        producer.set_physical_offset_for_test(PhysicalOffset::new(u64::MAX));
        assert_eq!(producer.try_report_write(1), Err(DataAdmissionError::PhysicalOffsetOverflow));
        assert_eq!(source_calls.get(), 0);
        assert!(matches!(receiver.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
    }

    #[test]
    fn output_enqueue_failures_return_owned_bytes_without_consuming_sequence() {
        let destination = source(1, 1);
        let (mut sender, mut receiver) = output_channel(destination);
        for marker in 0..OUTPUT_MESSAGE_CAPACITY {
            sender
                .try_enqueue(vec![marker as u8])
                .expect("bounded output channel filled too early");
        }
        assert_eq!(
            sender
                .accepted_fence()
                .get(),
            OUTPUT_MESSAGE_CAPACITY as u64
        );

        let full = sender
            .try_enqueue(vec![0xaa, 0xbb])
            .err()
            .expect("full output channel accepted bytes");
        assert_eq!(full.kind(), OutputEnqueueErrorKind::Full);
        assert_eq!(full.into_bytes(), [0xaa, 0xbb]);
        assert_eq!(
            sender
                .accepted_fence()
                .get(),
            OUTPUT_MESSAGE_CAPACITY as u64
        );

        let first = receiver
            .try_recv()
            .expect("first output chunk disappeared");
        assert_eq!(first.destination(), destination);
        assert_eq!(first.sequence(), OutputSequence::ZERO);
        sender
            .try_enqueue(vec![0xcc])
            .expect("released output slot was not reusable");
        let last_sequence = sender.accepted_fence();
        assert_eq!(last_sequence.get(), OUTPUT_MESSAGE_CAPACITY as u64 + 1);

        let oversized_bytes = vec![0xdd; OUTPUT_CHUNK_BYTE_LIMIT + 1];
        let oversized = sender
            .try_enqueue(oversized_bytes)
            .err()
            .expect("oversized output was accepted");
        assert_eq!(oversized.kind(), OutputEnqueueErrorKind::ChunkTooLarge);
        assert_eq!(
            oversized
                .into_bytes()
                .len(),
            OUTPUT_CHUNK_BYTE_LIMIT + 1
        );
        assert_eq!(sender.accepted_fence(), last_sequence);

        receiver.close();
        while receiver
            .try_recv()
            .is_ok()
        {}
        let closed = sender
            .try_enqueue(vec![0xee])
            .err()
            .expect("closed output channel accepted bytes");
        assert_eq!(closed.kind(), OutputEnqueueErrorKind::Closed);
        assert_eq!(closed.into_bytes(), [0xee]);
        assert_eq!(sender.accepted_fence(), last_sequence);
    }

    #[test]
    fn output_sequence_exhaustion_returns_owned_bytes() {
        let (mut sender, _receiver) = output_channel(source(1, 1));
        sender.set_sequence_for_test(OutputSequence::new(u64::MAX));
        let error = sender
            .try_enqueue(vec![1, 2, 3])
            .err()
            .expect("exhausted output sequence was accepted");
        assert_eq!(error.kind(), OutputEnqueueErrorKind::SequenceExhausted);
        assert_eq!(error.into_bytes(), [1, 2, 3]);
    }

    #[test]
    fn read_and_output_capacity_progress_independently_in_both_directions() {
        let endpoint = source(1, 1);
        let (entry, mut data_receiver) = DataEntrySender::with_limits(1, 4);
        let mut producer = ResourceFlowProducer::new(endpoint, entry.clone());
        let (mut output, mut output_receiver) = output_channel(endpoint);

        for _ in 0..OUTPUT_MESSAGE_CAPACITY {
            output
                .try_enqueue(vec![b'o'])
                .expect("output filled too early");
        }
        enqueue_read(&mut producer, b"r");
        assert!(matches!(data_receiver.try_recv(), Ok(DataFact::Read(_))));

        enqueue_read(&mut producer, b"d");
        assert_eq!(
            entry
                .sender
                .capacity(),
            0
        );
        drop(
            output_receiver
                .try_recv()
                .expect("output queue lost data"),
        );
        output
            .try_enqueue(vec![b'w'])
            .expect("full data entry blocked independent output capacity");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn lifecycle_route_persists_each_fact_while_notifications_coalesce() {
        let endpoint = source(1, 1);
        let mut route = LifecycleRoute::try_new(endpoint).expect("lifecycle admission failed");
        route
            .publish(LifecycleKind::CancelRequested)
            .expect("first lifecycle fact failed");
        route
            .publish(LifecycleKind::CancelRequested)
            .expect("second lifecycle fact failed");

        route
            .notified()
            .await;
        let first = route
            .pop()
            .expect("first persistent fact was lost");
        let second = route
            .pop()
            .expect("second persistent fact was merged away");
        assert_eq!(first.source(), endpoint);
        assert_eq!(first.sequence(), LifecycleSequence::ZERO);
        assert_eq!(second.sequence(), LifecycleSequence::new(1));
        assert_eq!(first.kind(), LifecycleKind::CancelRequested);
        assert_eq!(second.kind(), LifecycleKind::CancelRequested);
        assert!(
            route
                .pop()
                .is_none()
        );
    }

    #[test]
    fn lifecycle_route_is_independent_and_returns_unrecorded_facts_at_its_bounds() {
        let endpoint = source(1, 1);
        let (entry, _receiver) = DataEntrySender::with_limits(1, 1);
        let mut producer = ResourceFlowProducer::new(endpoint, entry);
        producer
            .try_report_write(1)
            .expect("failed to saturate data entry");

        let mut route = LifecycleRoute::try_new(endpoint).expect("lifecycle admission failed");
        route
            .publish(LifecycleKind::CloseRequested)
            .expect("saturated data entry blocked lifecycle route");
        for _ in 1..LIFECYCLE_FACT_CAPACITY {
            route
                .publish(LifecycleKind::CancelRequested)
                .expect("lifecycle route filled too early");
        }
        let returned = route
            .publish(LifecycleKind::CloseRequested)
            .err()
            .expect("full lifecycle route accepted a fact");
        assert_eq!(returned.into_kind(), LifecycleKind::CloseRequested);

        while route
            .pop()
            .is_some()
        {}
        route.set_sequence_for_test(LifecycleSequence::new(u64::MAX));
        let exhausted = route
            .publish(LifecycleKind::CancelRequested)
            .err()
            .expect("exhausted lifecycle sequence was accepted");
        assert_eq!(exhausted.into_kind(), LifecycleKind::CancelRequested);
    }

    #[test]
    fn mismatched_terminal_fact_is_returned_instead_of_overwriting_lifecycle_state() {
        let endpoint = source(1, 1);
        let other = source(2, 1);
        let mut route = LifecycleRoute::try_new(endpoint).expect("lifecycle admission failed");
        let fence = TerminalFence::Read(ReadTerminalFence {
            source: other,
            next_sequence: ReadSequence::ZERO,
            cause: TerminalCause::Eof,
        });
        let error = route
            .publish(LifecycleKind::Terminal(fence))
            .err()
            .expect("mismatched terminal fact was accepted");
        assert_eq!(error.into_kind(), LifecycleKind::Terminal(fence));
        assert!(
            route
                .pop()
                .is_none()
        );
    }

    #[test]
    fn join_first_does_not_cross_read_or_write_terminal_fences() {
        let endpoint = source(1, 1);
        let (entry, mut receiver) = data_entry();
        let mut producer = ResourceFlowProducer::new(endpoint, entry.clone());
        enqueue_read(&mut producer, b"first");
        enqueue_read(&mut producer, b"second");
        producer
            .try_report_write(7)
            .expect("write progress admission failed");

        let exit = IoTaskExit::new(
            endpoint,
            producer.read_fence(TerminalCause::Eof),
            producer.write_fence(TerminalCause::Drained),
            TaskResiduals::default(),
        );
        let mut core = CoreFlowState::new(endpoint);
        let ExitObservation::Current {
            residuals,
            terminal_ready,
        } = core
            .observe_exit(exit)
            .expect("current exit was rejected")
        else {
            panic!("current exit was treated as stale");
        };
        assert!(
            residuals
                .read
                .is_none()
        );
        assert!(
            residuals
                .output
                .is_none()
        );
        assert!(!terminal_ready, "join crossed queued data facts");

        assert!(
            !core
                .consume(
                    receiver
                        .try_recv()
                        .expect("first read chunk disappeared")
                )
                .expect("first read chunk was rejected")
        );
        assert!(
            !core
                .consume(
                    receiver
                        .try_recv()
                        .expect("second read chunk disappeared")
                )
                .expect("second read chunk was rejected")
        );
        assert!(
            core.consume(
                receiver
                    .try_recv()
                    .expect("write progress disappeared")
            )
            .expect("write progress was rejected")
        );
        assert!(core.terminal_ready());
        assert_eq!(entry.available_byte_credits(), DATA_ENTRY_BYTE_CAPACITY);
    }

    #[test]
    fn stale_join_drops_owned_read_payload_and_returns_its_credits() {
        let stale_source = source(1, 1);
        let current_source = source(1, 2);
        let (entry, mut receiver) = DataEntrySender::with_limits(1, 4);
        let mut producer = ResourceFlowProducer::new(stale_source, entry.clone());
        enqueue_read(&mut producer, b"old");
        let DataFact::Read(chunk) = receiver
            .try_recv()
            .expect("stale chunk disappeared")
        else {
            panic!("unexpected write progress");
        };
        assert_eq!(entry.available_byte_credits(), 1);
        assert_eq!(entry.active_storage_bytes(), 3);

        let exit = IoTaskExit::new(
            stale_source,
            producer.read_fence(TerminalCause::Cancelled),
            producer.write_fence(TerminalCause::Cancelled),
            TaskResiduals {
                read: Some(chunk),
                output: None,
            },
        );
        let mut core = CoreFlowState::new(current_source);
        assert!(matches!(
            core.observe_exit(exit)
                .expect("stale exit caused protocol error"),
            ExitObservation::Stale
        ));
        assert_eq!(entry.available_byte_credits(), 4);
        assert_eq!(entry.active_storage_bytes(), 0);
        assert!(!core.terminal_ready());
    }

    #[test]
    fn current_join_returns_owned_residual_output_to_the_driver() {
        let endpoint = source(1, 1);
        let (mut output, mut receiver) = output_channel(endpoint);
        output
            .try_enqueue(b"pending".to_vec())
            .expect("output admission failed");
        let pending = receiver
            .try_recv()
            .expect("pending output disappeared");
        let producer_entry = data_entry().0;
        let producer = ResourceFlowProducer::new(endpoint, producer_entry);
        let exit = IoTaskExit::new(
            endpoint,
            producer.read_fence(TerminalCause::Cancelled),
            producer.write_fence(TerminalCause::Cancelled),
            TaskResiduals {
                read: None,
                output: Some(pending),
            },
        );

        let mut core = CoreFlowState::new(endpoint);
        let ExitObservation::Current {
            residuals,
            ..
        } = core
            .observe_exit(exit)
            .expect("current exit was rejected")
        else {
            panic!("current exit was stale");
        };
        assert_eq!(
            residuals
                .output
                .expect("owned output was not returned")
                .into_bytes(),
            b"pending"
        );
    }

    #[test]
    fn out_of_order_and_regressing_facts_are_explicit_protocol_errors() {
        let endpoint = source(1, 1);
        let (entry, mut receiver) = data_entry();
        let mut producer = ResourceFlowProducer::new(endpoint, entry.clone());
        producer.set_sequences_for_test(ReadSequence::new(1), WriteSequence::ZERO);
        enqueue_read(&mut producer, b"late");
        let mut core = CoreFlowState::new(endpoint);
        assert_eq!(
            core.consume(
                receiver
                    .try_recv()
                    .expect("out-of-order chunk disappeared")
            ),
            Err(FlowProtocolError::UnexpectedReadSequence {
                expected: ReadSequence::ZERO,
                actual: ReadSequence::new(1),
            })
        );
        assert_eq!(entry.available_byte_credits(), DATA_ENTRY_BYTE_CAPACITY);

        let regressing = DataFact::Write(WriteProgress {
            source: endpoint,
            sequence: WriteSequence::ZERO,
            physical_offset: PhysicalOffset::ZERO,
        });
        assert_eq!(core.consume(regressing), Err(FlowProtocolError::PhysicalOffsetRegressed));
    }

    #[test]
    fn in_flight_state_bound_returns_the_unadmitted_owned_state() {
        let mut table = CoreFlowTable::with_capacity_for_test(1);
        table
            .try_track(CoreFlowState::new(source(1, 1)))
            .unwrap_or_else(|_| panic!("first flow state was rejected"));

        let returned = match table.try_track(CoreFlowState::new(source(2, 1))) {
            Err(TrackFlowError::AtCapacity(state)) => state,
            _ => panic!("in-flight state bound was not enforced"),
        };
        assert_eq!(returned.source, source(2, 1));
    }

    /// A buffer with a capacity the test knows exactly, so the storage side of the
    /// census can be compared against a real `Vec` rather than against itself.
    fn sized_chunk(length: usize) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(length);
        bytes.resize(length, b'w');
        assert_eq!(bytes.capacity(), length);
        bytes
    }

    /// What the witnesses on this thread hold beyond `baseline`.
    fn payload_delta(baseline: LiveCounts) -> (usize, usize) {
        let now = live_counts();
        (now.payload_bytes - baseline.payload_bytes, now.payload_storage - baseline.payload_storage)
    }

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
                .parts()
                .0
                .len(),
            10
        );
        assert_eq!(
            pending
                .parts()
                .1,
            0
        );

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
