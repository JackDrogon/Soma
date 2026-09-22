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
            .try_register(
                UnregisteredResource::stream(tokio_stream(stream)),
                ModelLink::Role,
            )
            .expect("failed to register stream root");
        let source = resources.source(resource).expect("resource disappeared");
        let lease = resources
            .try_lease_transport(resource)
            .expect("failed to create transport lease");

        let mut tasks = JoinSet::new();
        let metadata = TaskMetadata::new(source, IoTaskKind::Transport);
        resources
            .try_reserve_task(metadata)
            .unwrap_or_else(|_| panic!("failed to reserve transport task"));
        let handle = tasks.spawn_local(async move {
            assert!(lease.stream().is_some());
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
        let ObservedTaskExit::Current { metadata, .. } = resources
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
            resources.lifecycle(resource).unwrap(),
            ResourceLifecycle::HandedOff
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
        .try_register(
            UnregisteredResource::stream(tokio_stream(stream)),
            ModelLink::Role,
        )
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
        resources.lifecycle(resource).unwrap(),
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
        .try_register(
            UnregisteredResource::fd(OwnedFd::from(descriptor)),
            ModelLink::Role,
        )
        .expect("failed to register pollable descriptor");
    assert_eq!(resources.kind(resource).unwrap(), ResourceKind::PollableFd);
    let first_source = resources.source(resource).unwrap();
    let registration = resources
        .try_lease_pollable(resource)
        .expect("failed to create unique AsyncFd registration");
    assert!(registration.as_fd().as_raw_fd() >= 0);
    assert!(matches!(
        resources.try_lease_pollable(resource),
        Err(ResourceOperationError::ResourceBusy)
    ));
    drop(registration);

    resources
        .begin_quiesce(resource, QuiesceIntent::Suspend)
        .expect("failed to begin suspension");
    assert!(matches!(
        resources.finish_quiesce(resource),
        Ok(QuiesceOutcome::Suspended)
    ));
    let resumed = resources
        .resume(resource)
        .expect("failed to resume resource");
    assert_eq!(resumed.resource(), first_source.resource());
    assert_ne!(resumed.epoch(), first_source.epoch());
    assert_eq!(resumed.epoch().get(), first_source.epoch().get() + 1);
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

    assert_eq!(resources.kind(resource).unwrap(), ResourceKind::ImmediateFd);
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
            .try_register(
                UnregisteredResource::fd(OwnedFd::from(descriptor)),
                ModelLink::Role,
            )
            .expect("failed to register pollable descriptor");
        let source = resources.source(resource).unwrap();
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
            resources.task_metadata(task).unwrap().kind(),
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
            resources.lifecycle(resource).unwrap(),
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
        set_nonblocking(pty.slave.as_fd(), true).expect("failed to make TTY panic PTY nonblocking");
        let saved_termios = tcgetattr(pty.slave.as_fd()).expect("failed to read TTY panic termios");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(UnregisteredResource::fd(pty.slave), ModelLink::Role)
            .expect("failed to register TTY descriptor");
        let source = resources.source(resource).unwrap();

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
            resources.lifecycle(resource).unwrap(),
            ResourceLifecycle::Quiescing(QuiesceIntent::Close),
        );
        let restore_lease = resources
            .try_lease_tty_restore(resource)
            .expect("panicked active TTY lost its retained root");
        assert!(restore_lease.as_fd().as_raw_fd() >= 0);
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
        assert!(matches!(
            resources.finish_quiesce(resource),
            Ok(QuiesceOutcome::Closed)
        ));
        drop(pty.master);
    }));
}
