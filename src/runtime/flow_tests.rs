use std::cell::Cell;

use super::*;
use crate::runtime::witness::{LiveCounts, live_counts};

#[test]
fn tty_transport_progress_accounts_partial_write_and_repeated_discard_once() {
    let progress = TransportProgress::default();
    let first = progress.submit(8).expect("first chunk");
    let second = progress.submit(5).expect("second chunk");

    assert!(progress.record_physical(first, 3));
    assert_eq!(progress.write_cursor(first), Some(3));
    assert_eq!(progress.totals(), (13, 3, 0));

    let discarded = progress.discard_submitted();
    assert_eq!(discarded.cutoff, Some(second));
    assert_eq!(discarded.bytes, 10);
    assert_eq!(progress.totals(), (13, 3, 10));
    assert_eq!(progress.outstanding(), 0);

    assert_eq!(progress.discard_submitted().bytes, 0);
    assert_eq!(progress.totals(), (13, 3, 10));
}

#[test]
fn tty_transport_discard_cutoff_does_not_touch_new_output() {
    let progress = TransportProgress::default();
    let old = progress.submit(4).expect("old chunk");
    assert!(progress.record_physical(old, 2));
    assert_eq!(progress.discard_submitted().bytes, 2);

    let new = progress.submit(7).expect("new chunk");
    assert!(new > old);
    assert_eq!(progress.write_cursor(new), Some(0));
    assert_eq!(progress.outstanding(), 7);
    assert_eq!(progress.totals(), (11, 2, 2));
}

fn resource(slot: u32) -> ResourceId {
    ResourceId::new(slot, 1).expect("test resource identity is valid")
}

fn source(slot: u32, epoch: u64) -> ResourceEpoch {
    ResourceEpoch::new(
        resource(slot),
        IoEpoch::new(epoch).expect("test epoch is nonzero"),
    )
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

    let DataFact::Read(chunk) = receiver.try_recv().expect("read chunk was not enqueued") else {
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
    assert_eq!(entry.sender.capacity(), 1);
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
    assert_eq!(entry.sender.capacity(), 1, "message permit was retained");

    drop(receiver.try_recv().expect("credited chunk disappeared"));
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
    assert_eq!(entry.sender.capacity(), 1);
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
        assert_eq!(entry.sender.capacity(), 1);
        assert_eq!(entry.available_byte_credits(), 8);
        assert_eq!(entry.active_storage_bytes(), 0);
        assert!(matches!(
            receiver.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));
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
        assert_eq!(error, DataAdmissionError::InvalidReadLength { requested });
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
    assert_eq!(
        producer.try_report_write(1),
        Err(DataAdmissionError::SequenceExhausted)
    );
    producer.set_sequences_for_test(ReadSequence::ZERO, WriteSequence::ZERO);
    producer.set_physical_offset_for_test(PhysicalOffset::new(u64::MAX));
    assert_eq!(
        producer.try_report_write(1),
        Err(DataAdmissionError::PhysicalOffsetOverflow)
    );
    assert_eq!(source_calls.get(), 0);
    assert!(matches!(
        receiver.try_recv(),
        Err(mpsc::error::TryRecvError::Empty)
    ));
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
        sender.accepted_fence().get(),
        OUTPUT_MESSAGE_CAPACITY as u64
    );

    let full = sender
        .try_enqueue(vec![0xaa, 0xbb])
        .err()
        .expect("full output channel accepted bytes");
    assert_eq!(full.kind(), OutputEnqueueErrorKind::Full);
    assert_eq!(full.into_bytes(), [0xaa, 0xbb]);
    assert_eq!(
        sender.accepted_fence().get(),
        OUTPUT_MESSAGE_CAPACITY as u64
    );

    let first = receiver.try_recv().expect("first output chunk disappeared");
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
    assert_eq!(oversized.into_bytes().len(), OUTPUT_CHUNK_BYTE_LIMIT + 1);
    assert_eq!(sender.accepted_fence(), last_sequence);

    receiver.close();
    while receiver.try_recv().is_ok() {}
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
    assert_eq!(entry.sender.capacity(), 0);
    drop(output_receiver.try_recv().expect("output queue lost data"));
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

    route.notified().await;
    let first = route.pop().expect("first persistent fact was lost");
    let second = route.pop().expect("second persistent fact was merged away");
    assert_eq!(first.source(), endpoint);
    assert_eq!(first.sequence(), LifecycleSequence::ZERO);
    assert_eq!(second.sequence(), LifecycleSequence::new(1));
    assert_eq!(first.kind(), LifecycleKind::CancelRequested);
    assert_eq!(second.kind(), LifecycleKind::CancelRequested);
    assert!(route.pop().is_none());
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

    while route.pop().is_some() {}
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
    assert!(route.pop().is_none());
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
    } = core.observe_exit(exit).expect("current exit was rejected")
    else {
        panic!("current exit was treated as stale");
    };
    assert!(residuals.read.is_none());
    assert!(residuals.output.is_none());
    assert!(!terminal_ready, "join crossed queued data facts");

    assert!(
        !core
            .consume(receiver.try_recv().expect("first read chunk disappeared"))
            .expect("first read chunk was rejected")
    );
    assert!(
        !core
            .consume(receiver.try_recv().expect("second read chunk disappeared"))
            .expect("second read chunk was rejected")
    );
    assert!(
        core.consume(receiver.try_recv().expect("write progress disappeared"))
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
    let DataFact::Read(chunk) = receiver.try_recv().expect("stale chunk disappeared") else {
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
    let pending = receiver.try_recv().expect("pending output disappeared");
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
    let ExitObservation::Current { residuals, .. } =
        core.observe_exit(exit).expect("current exit was rejected")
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
        core.consume(receiver.try_recv().expect("out-of-order chunk disappeared")),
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
    assert_eq!(
        core.consume(regressing),
        Err(FlowProtocolError::PhysicalOffsetRegressed)
    );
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
    (
        now.payload_bytes - baseline.payload_bytes,
        now.payload_storage - baseline.payload_storage,
    )
}

#[test]
fn a_partial_write_shortens_the_pending_payload_without_returning_its_storage() {
    let baseline = live_counts();
    let mut pending = PendingWrite::hold(sized_chunk(64));
    assert_eq!(payload_delta(baseline), (64, 64));

    pending.advance(24);
    assert_eq!(pending.remaining().len(), 40);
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
    assert_eq!(pending.parts().0.len(), 10);
    assert_eq!(pending.parts().1, 0);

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
    assert_eq!(
        TerminalCause::Failed(failure),
        TerminalCause::Failed(failure)
    );
}
