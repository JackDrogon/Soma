//! Negative controls for the native census.
//!
//! Each test drives a real carrier -- a registered socket root, a leased
//! transport, a tracked task, the shared data entry, a native endpoint -- and
//! checks that the census stays nonzero while the resource is retained and
//! only returns to its baseline once the owner genuinely releases it. Nothing
//! here edits a report; the counters have to move on their own.
//!
//! The witnessed counts are per-thread and cumulative, so every assertion is
//! made against a baseline taken at the start of the test rather than against
//! an absolute zero.

use std::future::pending;
use std::io::{ErrorKind, Read};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::time::Duration;

use nix::fcntl::{FcntlArg, OFlag, fcntl};
use nix::unistd::pipe2;
use tokio::net::UnixStream;
use tokio::task::{JoinSet, LocalSet};

use super::*;
use crate::app::driver::IoState;
use crate::app::endpoint::NativeEndpoint;
use crate::runtime::build_current_thread;
use crate::runtime::flow::{
    DestructiveReadResult, IoTaskExit, ReadAttemptOutcome, ResourceFlowProducer, TransitBytes,
    data_entry,
};
use crate::runtime::io::{
    HandoffEndpoint, IoResources, IoTaskKind, ModelLink, QuiesceIntent, QuiesceOutcome,
    TaskFailure, TaskMetadata, UnregisteredResource,
};
use crate::runtime::witness::watch;

fn tokio_stream(stream: StdUnixStream) -> UnixStream {
    stream
        .set_nonblocking(true)
        .expect("failed to make the census test stream nonblocking");
    UnixStream::from_std(stream).expect("failed to create the census test stream")
}

/// What the witnesses already hold on this thread. Nothing in a test is an
/// absolute count; everything is a movement away from here and back.
fn baseline() -> NativeResourceSnapshot {
    ResourceCensus::new().finish()
}

fn census_of(resources: &IoResources) -> NativeResourceSnapshot {
    let mut census = ResourceCensus::new();
    resources.census(&mut census);
    census.finish()
}

#[test]
fn a_retained_task_lease_and_root_only_clear_when_they_are_released() {
    let runtime = build_current_thread().expect("failed to build the census test runtime");
    let local = LocalSet::new();
    runtime.block_on(local.run_until(async {
        let start = baseline();
        emit_native_resource_proof(
            "a_retained_task_lease_and_root_only_clear_when_they_are_released",
            "baseline",
            start,
        );
        let (stream, _peer) = StdUnixStream::pair().expect("failed to create a socket pair");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(
                UnregisteredResource::stream(tokio_stream(stream)),
                ModelLink::Role,
            )
            .expect("failed to register the census test stream");
        let source = resources.source(resource).expect("resource disappeared");
        let lease = resources
            .try_lease_transport(resource)
            .expect("failed to lease the census test stream");

        let metadata = TaskMetadata::new(source, IoTaskKind::Transport);
        resources
            .try_reserve_task(metadata)
            .unwrap_or_else(|_| panic!("failed to reserve the census test task"));
        let mut tasks = JoinSet::new();
        let handle = tasks.spawn_local(watch(pending::<IoTaskExit>()));
        resources.track_reserved_task(handle.id(), metadata);

        let live = census_of(&resources);
        emit_native_resource_proof(
            "a_retained_task_lease_and_root_only_clear_when_they_are_released",
            "retained",
            live,
        );
        assert_eq!(live.roots, start.roots + 1);
        assert_eq!(live.owned_fds, start.owned_fds + 1);
        assert_eq!(
            live.registrations,
            start.registrations + 1,
            "a Tokio socket root stays registered"
        );
        assert_eq!(live.leases, start.leases + 1);
        assert_eq!(live.tasks_live, start.tasks_live + 1);
        assert_eq!(live.join_debt, start.join_debt + 1);
        assert_eq!(live.faults, 0);

        // Requesting an abort is not a reclaim: the future is still alive
        // until it is really dropped, and the join debt stays until its exit
        // is observed.
        handle.abort();
        let aborted = census_of(&resources);
        assert_eq!(aborted.tasks_live, start.tasks_live + 1);
        assert_eq!(aborted.join_debt, start.join_debt + 1);

        let error = match tasks
            .join_next_with_id()
            .await
            .expect("the census test task vanished")
        {
            Ok(_) => panic!("the aborted census test task succeeded"),
            Err(error) => error,
        };
        resources
            .observe_task_failure(error.id(), TaskFailure::Cancelled)
            .expect("the census test task failure was not observed");

        // The task is gone but the lease is still held, which is exactly the
        // leak the gate must refuse to call clean.
        let leaked = census_of(&resources);
        assert_eq!(leaked.tasks_live, start.tasks_live);
        assert_eq!(leaked.join_debt, start.join_debt);
        assert_eq!(leaked.leases, start.leases + 1);
        assert_eq!(leaked.faults, 1);
        assert_eq!(
            leaked.first_fault,
            Some("a root lease outlived every tracked task")
        );

        // The cancelled task faulted the resource, so release runs through the
        // failed-close path; it still refuses to close while the lease is held.
        assert!(resources.try_close_failed(resource).is_err());
        drop(lease);
        resources
            .try_close_failed(resource)
            .expect("failed to close the census test resource");

        // The closed root leaves its slot behind; the slot is not a root.
        let released = census_of(&resources);
        emit_native_resource_proof(
            "a_retained_task_lease_and_root_only_clear_when_they_are_released",
            "released",
            released,
        );
        assert_eq!(released.roots, start.roots);
        assert_eq!(released.owned_fds, start.owned_fds);
        assert_eq!(released.registrations, start.registrations);
        assert_eq!(released.leases, start.leases);
        assert_eq!(released.payload_bytes, start.payload_bytes);
        assert_eq!(released.faults, 0);
    }));
}

#[test]
fn a_finished_task_stops_being_live_while_its_join_debt_remains() {
    let runtime = build_current_thread().expect("failed to build the census test runtime");
    let local = LocalSet::new();
    runtime.block_on(local.run_until(async {
        let start = baseline();
        emit_native_resource_proof(
            "a_finished_task_stops_being_live_while_its_join_debt_remains",
            "baseline",
            start,
        );
        let (stream, _peer) = StdUnixStream::pair().expect("failed to create a socket pair");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(
                UnregisteredResource::stream(tokio_stream(stream)),
                ModelLink::Role,
            )
            .expect("failed to register the census test stream");
        let source = resources.source(resource).expect("resource disappeared");

        let metadata = TaskMetadata::new(source, IoTaskKind::Transport);
        resources
            .try_reserve_task(metadata)
            .unwrap_or_else(|_| panic!("failed to reserve the census test task"));
        let mut tasks = JoinSet::new();
        let handle = tasks.spawn_local(watch(async move {
            IoTaskExit::new(
                source,
                ResourceFlowProducer::new(source, data_entry().0)
                    .read_fence(crate::runtime::flow::TerminalCause::Drained),
                ResourceFlowProducer::new(source, data_entry().0)
                    .write_fence(crate::runtime::flow::TerminalCause::Drained),
                crate::runtime::flow::TaskResiduals::default(),
            )
        }));
        resources.track_reserved_task(handle.id(), metadata);

        // Let the task run to completion without reaping it. Tokio has
        // dropped the future and is only holding the output, so counting the
        // `JoinSet` length here would call a settled task live.
        tokio::task::yield_now().await;
        assert_eq!(tasks.len(), 1, "the finished task is still unreaped");

        let settled = census_of(&resources);
        emit_native_resource_proof(
            "a_finished_task_stops_being_live_while_its_join_debt_remains",
            "retained",
            settled,
        );
        assert_eq!(settled.tasks_live, start.tasks_live);
        assert_eq!(
            settled.join_debt,
            start.join_debt + 1,
            "an unobserved exit is still debt"
        );

        let (task, exit) = tasks
            .join_next_with_id()
            .await
            .expect("the census test task vanished")
            .unwrap_or_else(|_| panic!("the census test task failed"));
        resources
            .observe_task_exit(task, exit)
            .expect("the census test exit was not observed");
        let released = census_of(&resources);
        emit_native_resource_proof(
            "a_finished_task_stops_being_live_while_its_join_debt_remains",
            "released",
            released,
        );
        assert_eq!(released.join_debt, start.join_debt);
    }));
}

/// Dropping the table that tracks a task is not joining that task. The debt is
/// owed to a real exit observation, so nothing about losing the bookkeeping --
/// or even reaping the `JoinSet` behind its back -- is allowed to clear it.
#[test]
fn an_abandoned_task_keeps_owing_its_exit_after_its_table_is_gone() {
    let runtime = build_current_thread().expect("failed to build the census test runtime");
    let local = LocalSet::new();
    runtime.block_on(local.run_until(async {
        let start = baseline();
        emit_native_resource_proof(
            "an_abandoned_task_keeps_owing_its_exit_after_its_table_is_gone",
            "baseline",
            start,
        );
        let (stream, _peer) = StdUnixStream::pair().expect("failed to create a socket pair");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(
                UnregisteredResource::stream(tokio_stream(stream)),
                ModelLink::Role,
            )
            .expect("failed to register the census test stream");
        let source = resources.source(resource).expect("resource disappeared");

        let metadata = TaskMetadata::new(source, IoTaskKind::Transport);
        let mut tasks = JoinSet::new();
        let handle = tasks.spawn_local(watch(pending::<IoTaskExit>()));
        resources
            .try_track_task(handle.id(), metadata)
            .unwrap_or_else(|_| panic!("failed to track the census test task"));

        drop(resources);
        let abandoned = collect_after_owners();
        emit_native_resource_proof(
            "an_abandoned_task_keeps_owing_its_exit_after_its_table_is_gone",
            "abandoned",
            abandoned,
        );
        assert_eq!(abandoned.join_debt, start.join_debt + 1);
        assert_eq!(abandoned.tasks_live, start.tasks_live + 1);
        assert_ne!(
            abandoned.coverage(),
            "complete",
            "a census taken with no owners left can never pass the gate"
        );

        // Reaping destroys the future, so the live count falls -- but no owner
        // observed the exit, so the debt is exactly what stays behind.
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
        let reaped = collect_after_owners();
        assert_eq!(reaped.tasks_live, start.tasks_live);
        assert_eq!(
            reaped.join_debt,
            start.join_debt + 1,
            "only an observed exit settles the debt"
        );
    }));
}

#[test]
fn a_task_cancelled_before_its_first_poll_is_live_until_it_is_reaped() {
    let runtime = build_current_thread().expect("failed to build the census test runtime");
    let local = LocalSet::new();
    runtime.block_on(local.run_until(async {
        let start = baseline();
        let mut tasks = JoinSet::new();
        let handle = tasks.spawn_local(watch(async {
            panic!("a task cancelled before its first poll must never run");
        }));

        // Nothing has polled the future, so it exists in full and so does its
        // witness. Requesting the abort does not destroy it either.
        assert_eq!(baseline().tasks_live, start.tasks_live + 1);
        handle.abort();
        assert_eq!(baseline().tasks_live, start.tasks_live + 1);

        assert!(
            tasks
                .join_next()
                .await
                .expect("the cancelled task vanished")
                .is_err_and(|error| error.is_cancelled())
        );
        assert_eq!(baseline().tasks_live, start.tasks_live);
        assert_eq!(baseline().faults, 0);
    }));
}

#[test]
fn a_panicking_task_releases_its_witness_with_its_future() {
    let runtime = build_current_thread().expect("failed to build the census test runtime");
    let local = LocalSet::new();
    runtime.block_on(local.run_until(async {
        let start = baseline();
        let mut tasks = JoinSet::new();
        tasks.spawn_local(watch(async {
            panic!("census panic control");
        }));

        assert!(
            tasks
                .join_next()
                .await
                .expect("the panicking task vanished")
                .is_err_and(|error| error.is_panic())
        );
        // Unwinding runs the destructor like any other exit, so a panicking
        // task must not leave a live count behind.
        assert_eq!(baseline().tasks_live, start.tasks_live);
    }));
}

#[test]
fn a_rejected_admission_hands_its_descriptor_back_still_counted() {
    let runtime = build_current_thread().expect("failed to build the census test runtime");
    let local = LocalSet::new();
    runtime.block_on(local.run_until(async {
        let start = baseline();
        let (stream, mut peer) = StdUnixStream::pair().expect("failed to create a socket pair");
        let mut resources = IoResources::default();
        resources.fail_next_admission_for_test(crate::runtime::io::AdmissionStage::Registration);
        let rejected = resources
            .try_register(
                UnregisteredResource::stream(tokio_stream(stream)),
                ModelLink::Role,
            )
            .expect_err("the injected admission failure did not reject the stream")
            .into_resource()
            .expect("the rejected admission dropped its descriptor");

        // Rollback returns ownership to the caller. The descriptor never
        // closed, so the census must not pretend a registration failure freed
        // anything.
        assert_eq!(census_of(&resources).roots, start.roots);
        assert_eq!(baseline().owned_fds, start.owned_fds + 1);
        assert_peer_open(&mut peer);

        drop(rejected);
        assert_eq!(baseline().owned_fds, start.owned_fds);
        assert_peer_closed(&mut peer);
    }));
}

#[test]
fn a_leased_descriptor_survives_the_owner_that_registered_it() {
    let runtime = build_current_thread().expect("failed to build the census test runtime");
    let local = LocalSet::new();
    runtime.block_on(local.run_until(async {
        let start = baseline();
        emit_native_resource_proof(
            "a_leased_descriptor_survives_the_owner_that_registered_it",
            "baseline",
            start,
        );
        let (stream, mut peer) = StdUnixStream::pair().expect("failed to create a socket pair");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(
                UnregisteredResource::stream(tokio_stream(stream)),
                ModelLink::Role,
            )
            .expect("failed to register the census test stream");
        let lease = resources
            .try_lease_transport(resource)
            .expect("failed to lease the census test stream");

        // Dropping the whole resource table destroys the only table a walking
        // observer could consult, but the lease keeps the socket alive.
        drop(resources);
        let abandoned = collect_after_owners();
        emit_native_resource_proof(
            "a_leased_descriptor_survives_the_owner_that_registered_it",
            "abandoned",
            abandoned,
        );
        assert_eq!(abandoned.owned_fds, start.owned_fds + 1);
        assert_eq!(abandoned.registrations, start.registrations + 1);
        assert_eq!(
            abandoned.roots,
            start.roots + 1,
            "a root a borrower still holds open was never released"
        );
        assert_eq!(abandoned.leases, start.leases + 1);
        assert_eq!(
            abandoned.first_fault,
            Some("a root lease outlived every tracked task"),
            "no task is left to justify the lease"
        );
        assert_peer_open(&mut peer);

        drop(lease);
        let released = collect_after_owners();
        emit_native_resource_proof(
            "a_leased_descriptor_survives_the_owner_that_registered_it",
            "released",
            released,
        );
        assert_eq!(released.owned_fds, start.owned_fds);
        assert_eq!(released.registrations, start.registrations);
        assert_eq!(released.roots, start.roots);
        assert_eq!(released.leases, start.leases);
        assert_eq!(released.faults, 0);
        assert_peer_closed(&mut peer);
    }));
}

#[test]
fn a_handed_off_descriptor_stays_owned_until_its_new_owner_drops_it() {
    let runtime = build_current_thread().expect("failed to build the census test runtime");
    let local = LocalSet::new();
    runtime.block_on(local.run_until(async {
        let start = baseline();
        emit_native_resource_proof(
            "a_handed_off_descriptor_stays_owned_until_its_new_owner_drops_it",
            "baseline",
            start,
        );
        let (stream, mut peer) = StdUnixStream::pair().expect("failed to create a socket pair");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(
                UnregisteredResource::stream(tokio_stream(stream)),
                ModelLink::Role,
            )
            .expect("failed to register the census test stream");
        resources
            .begin_quiesce(resource, QuiesceIntent::Handoff)
            .expect("failed to begin the census test handoff");
        let QuiesceOutcome::HandedOff(HandoffEndpoint::Stream(handed_off)) = resources
            .finish_quiesce(resource)
            .expect("failed to finish the census test handoff")
        else {
            panic!("the census test stream was not handed off");
        };

        // The root is gone, so a table walk now reports nothing -- but the
        // descriptor moved, it did not close.
        let after_handoff = census_of(&resources);
        emit_native_resource_proof(
            "a_handed_off_descriptor_stays_owned_until_its_new_owner_drops_it",
            "retained",
            after_handoff,
        );
        assert_eq!(after_handoff.roots, start.roots);
        assert_eq!(after_handoff.owned_fds, start.owned_fds + 1);
        assert_eq!(after_handoff.faults, 0);
        assert_peer_open(&mut peer);

        drop(handed_off);
        let released = census_of(&resources);
        emit_native_resource_proof(
            "a_handed_off_descriptor_stays_owned_until_its_new_owner_drops_it",
            "released",
            released,
        );
        assert_eq!(released.owned_fds, start.owned_fds);
        assert_peer_closed(&mut peer);
    }));
}

/// The bounded check must not treat a still-open copy as EOF. A timeout or
/// WouldBlock here is the leak being rejected, not a close.
#[test]
fn a_retained_descriptor_is_rejected_by_the_bounded_eof_check() {
    let (_held, mut peer) = StdUnixStream::pair().expect("failed to create a socket pair");
    let error = bounded_peer_read(&mut peer).expect_err("a retained descriptor produced EOF");
    assert!(
        error.kind() == ErrorKind::TimedOut || error.kind() == ErrorKind::WouldBlock,
        "bounded EOF check accepted a retained descriptor: {error:?}"
    );
}

#[test]
fn a_suspended_root_still_owns_its_descriptor() {
    let runtime = build_current_thread().expect("failed to build the census test runtime");
    let local = LocalSet::new();
    runtime.block_on(local.run_until(async {
        let start = baseline();
        let (stream, _peer) = StdUnixStream::pair().expect("failed to create a socket pair");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(
                UnregisteredResource::stream(tokio_stream(stream)),
                ModelLink::Role,
            )
            .expect("failed to register the census test stream");
        resources
            .begin_quiesce(resource, QuiesceIntent::Suspend)
            .expect("failed to suspend the census test resource");
        resources
            .finish_quiesce(resource)
            .expect("failed to finish suspending the census test resource");

        let suspended = census_of(&resources);
        assert_eq!(suspended.roots, start.roots + 1);
        assert_eq!(suspended.owned_fds, start.owned_fds + 1);
        assert_eq!(suspended.faults, 0);
    }));
}

#[test]
fn a_held_message_slot_and_byte_credit_stay_visible_until_the_chunk_is_dropped() {
    let runtime = build_current_thread().expect("failed to build the census test runtime");
    let local = LocalSet::new();
    runtime.block_on(local.run_until(async {
        let start = baseline();
        emit_native_resource_proof(
            "a_held_message_slot_and_byte_credit_stay_visible_until_the_chunk_is_dropped",
            "baseline",
            start,
        );
        let (stream, _peer) = StdUnixStream::pair().expect("failed to create a socket pair");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(
                UnregisteredResource::stream(tokio_stream(stream)),
                ModelLink::Role,
            )
            .expect("failed to register the census test stream");
        let source = resources.source(resource).expect("resource disappeared");

        let (sender, mut receiver) = data_entry();
        let pool = |receiver: &crate::runtime::flow::DataEntryReceiver| {
            let mut census = ResourceCensus::new();
            sender.census(&mut census, receiver.queued());
            census.finish()
        };

        let idle = pool(&receiver);
        assert_eq!(idle.msg_available, idle.msg_capacity);
        assert_eq!(idle.msg_queued, 0);
        assert_eq!(idle.msg_reserved, 0);
        assert_eq!(idle.byte_available, idle.byte_capacity);
        assert_eq!(idle.byte_held, 0);

        let mut producer = ResourceFlowProducer::new(source, sender.clone());
        let outcome = producer
            .try_read_ready(8, |storage| {
                storage[..8].copy_from_slice(b"abcdefgh");
                DestructiveReadResult::Read(8)
            })
            .expect("failed to publish the census test payload");
        assert!(matches!(outcome, ReadAttemptOutcome::Enqueued));

        let queued = pool(&receiver);
        emit_native_resource_proof(
            "a_held_message_slot_and_byte_credit_stay_visible_until_the_chunk_is_dropped",
            "retained",
            queued,
        );
        assert_eq!(queued.msg_queued, 1);
        assert_eq!(queued.msg_available, queued.msg_capacity - 1);
        assert_eq!(queued.msg_reserved, 0);
        assert_eq!(queued.byte_held, 8);
        assert_eq!(queued.payload_bytes, start.payload_bytes + 8);

        // Taking the chunk out of the queue does not return its credit: the
        // consumer now holds the payload, so the credit is still committed and
        // the bytes are still counted.
        let crate::runtime::flow::TryDataEntry::Ready(fact) = receiver.try_recv_entry() else {
            panic!("the census test payload disappeared");
        };
        let dequeued = pool(&receiver);
        assert_eq!(dequeued.msg_queued, 0);
        assert_eq!(dequeued.msg_available, dequeued.msg_capacity);
        assert_eq!(dequeued.byte_held, 8);
        assert_eq!(dequeued.payload_bytes, start.payload_bytes + 8);

        // A dequeued chunk outlives the resource table that produced it, and
        // the payload has to stay visible for as long as it really exists.
        drop(resources);
        assert_eq!(baseline().payload_bytes, start.payload_bytes + 8);

        drop(fact);
        let released = pool(&receiver);
        emit_native_resource_proof(
            "a_held_message_slot_and_byte_credit_stay_visible_until_the_chunk_is_dropped",
            "released",
            released,
        );
        assert_eq!(released.byte_held, 0);
        assert_eq!(released.byte_available, released.byte_capacity);
        assert_eq!(released.payload_bytes, start.payload_bytes);
        assert_eq!(released.faults, 0);
    }));
}

#[test]
fn a_stale_payload_stays_counted_until_someone_drops_it() {
    let runtime = build_current_thread().expect("failed to build the census test runtime");
    let local = LocalSet::new();
    runtime.block_on(local.run_until(async {
        let start = baseline();
        let (stream, _peer) = StdUnixStream::pair().expect("failed to create a socket pair");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(
                UnregisteredResource::stream(tokio_stream(stream)),
                ModelLink::Role,
            )
            .expect("failed to register the census test stream");
        let source = resources.source(resource).expect("resource disappeared");

        let (sender, mut receiver) = data_entry();
        let mut producer = ResourceFlowProducer::new(source, sender);
        producer
            .try_read_ready(12, |storage| {
                storage[..12].copy_from_slice(b"stale-chunk!");
                DestructiveReadResult::Read(12)
            })
            .expect("failed to publish the census test payload");

        // Advancing the epoch makes the queued chunk stale: no owner will ever
        // accept it. The bytes are still allocated, so they are still owned.
        resources
            .advance_epoch_for_test(resource)
            .expect("failed to advance the census test epoch");
        assert_eq!(baseline().payload_bytes, start.payload_bytes + 12);

        let crate::runtime::flow::TryDataEntry::Ready(stale) = receiver.try_recv_entry() else {
            panic!("the stale census test payload disappeared");
        };
        assert!(
            resources
                .observe_data(stale)
                .expect("the stale fact was rejected as a protocol violation")
                .is_none(),
            "the epoch-advanced fact was not treated as stale"
        );

        // `observe_data` consumed the stale fact, and with it the payload.
        assert_eq!(baseline().payload_bytes, start.payload_bytes);
        assert_eq!(baseline().faults, 0);
    }));
}

#[test]
fn dropping_an_observer_carrier_does_not_hide_retained_payload_or_storage() {
    let start = baseline();
    let mut retained_bytes = Vec::with_capacity(64);
    retained_bytes.extend_from_slice(b"retained-leak");
    let retained_len = retained_bytes.len();
    let retained_storage = retained_bytes.capacity();
    let retained = TransitBytes::hold(retained_bytes);

    let mut observer_bytes = Vec::with_capacity(128);
    observer_bytes.extend_from_slice(b"observer-request");
    let observer_len = observer_bytes.len();
    let observer_storage = observer_bytes.capacity();
    let observer = TransitBytes::hold(observer_bytes);

    let both = baseline();
    assert_eq!(
        both.payload_bytes,
        start.payload_bytes + retained_len + observer_len
    );
    assert_eq!(
        both.payload_storage,
        start.payload_storage + retained_storage + observer_storage
    );

    drop(observer);
    let leak_stays_visible = baseline();
    assert_eq!(
        leak_stays_visible.payload_bytes,
        start.payload_bytes + retained_len
    );
    assert_eq!(
        leak_stays_visible.payload_storage,
        start.payload_storage + retained_storage
    );

    drop(retained);
    let released = baseline();
    assert_eq!(released.payload_bytes, start.payload_bytes);
    assert_eq!(released.payload_storage, start.payload_storage);
}

#[test]
fn an_endpoint_owns_its_descriptor_and_backlog_before_it_opens() {
    let start = baseline();
    let (owned, _peer) = StdUnixStream::pair().expect("failed to create a socket pair");
    let descriptor = OwnedFd::from(owned);

    // SAFETY: the endpoint is created and freed here without ever being opened,
    // so no task or resource root observes it.
    let endpoint = unsafe { NativeEndpoint::create(descriptor, ModelLink::Role, true, true) };
    let census_endpoint = |endpoint: *mut NativeEndpoint| {
        let mut census = ResourceCensus::new();
        unsafe { (*endpoint).census(&mut census) };
        census.finish()
    };

    let pending_state = census_endpoint(endpoint);
    assert_eq!(
        pending_state.owned_fds,
        start.owned_fds + 1,
        "a pending endpoint holds its FD"
    );
    assert_eq!(
        pending_state.roots, start.roots,
        "no resource root exists yet"
    );
    assert_eq!(
        pending_state.registrations, start.registrations,
        "a pending descriptor has not registered with the reactor"
    );
    assert_eq!(pending_state.payload_bytes, start.payload_bytes);

    unsafe { (*endpoint).write(b"queued-before-open") };
    let backlogged = census_endpoint(endpoint);
    assert_eq!(backlogged.owned_fds, start.owned_fds + 1);
    assert_eq!(
        backlogged.payload_bytes,
        start.payload_bytes + "queued-before-open".len(),
        "backlog bytes are counted once, not again as unwritten"
    );
    assert_eq!(backlogged.faults, 0);

    drop(unsafe { Box::from_raw(endpoint) });
    assert_eq!(baseline().owned_fds, start.owned_fds);
}

/// One chunk written to an open endpoint has to be reported once, wherever it
/// happens to be at the time.
///
/// `unwritten` is the upstream buffer length, and it spans every stage of the
/// write path at once: the owner's backlog, the output channel, and the task's
/// own pending write. Reporting it beside the stage that really holds the bytes
/// counted the same buffer twice the moment the task picked it up, which is
/// what the second assertion here would catch.
///
/// The pipe is deliberately full, so the task can never make progress and the
/// chunk has to stay somewhere the census can name.
#[test]
fn an_endpoint_chunk_is_reported_once_wherever_it_currently_sits() {
    let runtime = build_current_thread().expect("failed to build the census test runtime");
    let local = LocalSet::new();
    runtime.block_on(local.run_until(async {
        let (_reader, writer) = pipe2(OFlag::O_NONBLOCK).expect("failed to create a pipe");
        fcntl(&writer, FcntlArg::F_SETPIPE_SZ(4096)).expect("failed to size the census test pipe");
        while nix::unistd::write(&writer, b"x").is_ok() {}

        let start = write_path_report(None, std::ptr::null_mut());
        let mut state = IoState::default();
        // No reads: the endpoint under test is the writing end of a pipe.
        let endpoint =
            unsafe { NativeEndpoint::create(OwnedFd::from(writer), ModelLink::Role, false, true) };
        unsafe { (*endpoint).open(&mut state.context()) };

        let chunk = vec![b'e'; 1024];
        unsafe { (*endpoint).write(&chunk) };
        assert_eq!(
            unsafe { (*endpoint).pending_write_bytes() },
            chunk.len(),
            "the upstream buffer length must still span the whole chunk"
        );
        let queued = write_path_report(Some(&mut state), endpoint);
        assert_eq!(
            queued.payload_bytes - start.payload_bytes,
            chunk.len(),
            "a chunk waiting in the output channel is reported once"
        );

        // Let the task take the chunk off the channel. It cannot write any of
        // it, so all of it must now be reported by the task's own witness.
        let mut held = 0;
        for _ in 0..256 {
            tokio::task::yield_now().await;
            held = baseline().payload_bytes - start.payload_bytes;
            if held == chunk.len() {
                break;
            }
        }
        assert_eq!(held, chunk.len(), "the task never took the chunk");
        let writing = write_path_report(Some(&mut state), endpoint);
        assert_eq!(
            writing.payload_bytes - start.payload_bytes,
            chunk.len(),
            "the chunk the task holds was counted again from the owner's unwritten bytes"
        );
        assert_eq!(writing.faults, 0);

        drop(unsafe { Box::from_raw(endpoint) });
        drop(state);
        for _ in 0..256 {
            tokio::task::yield_now().await;
            if baseline().payload_bytes == start.payload_bytes {
                break;
            }
        }
        assert_eq!(baseline().payload_bytes, start.payload_bytes);
        assert_eq!(baseline().faults, 0);
    }));
}

/// Every contributor that can answer for a chunk on its way out of an endpoint:
/// the endpoint's own backlog, the owner channels, and -- through `finish` --
/// the witnesses the task carries. The resource table joins in so that the
/// lease the running task holds has its task to be checked against.
fn write_path_report(
    state: Option<&mut IoState>,
    endpoint: *mut NativeEndpoint,
) -> NativeResourceSnapshot {
    let mut census = ResourceCensus::new();
    if let Some(state) = state {
        // SAFETY: the endpoint outlives every report taken of it below.
        unsafe { (*endpoint).census(&mut census) };
        state.context().resources().census(&mut census);
    }
    crate::runtime::channel::census(&mut census);
    census.finish()
}

fn assert_peer_open(peer: &mut StdUnixStream) {
    peer.set_nonblocking(true)
        .expect("failed to make the census test peer nonblocking");
    let mut byte = [0_u8; 1];
    let error = peer
        .read(&mut byte)
        .expect_err("the retained descriptor was unexpectedly closed");
    assert_eq!(error.kind(), ErrorKind::WouldBlock);
}

/// Cross-check a descriptor the census claims to have released. The wait is
/// bounded because a child forked by a parallel test can briefly inherit a
/// copy; only a real close can eventually make this read return zero.
fn assert_peer_closed(peer: &mut StdUnixStream) {
    assert_eq!(
        bounded_peer_read(peer).expect("census test peer read failed"),
        0,
        "the descriptor was reported closed but the peer saw no EOF"
    );
}

fn bounded_peer_read(peer: &mut StdUnixStream) -> std::io::Result<usize> {
    peer.set_nonblocking(false)
        .expect("failed to make the census test peer blocking");
    peer.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("failed to bound the census descriptor close observation");
    peer.read(&mut [0_u8; 1])
}
