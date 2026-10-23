use std::future::{Future, poll_fn};
use std::io;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use rustix::pty::{OpenptFlags, grantpt, ioctl_tiocgptpeer, openpt, unlockpt};
use soma_slots::KeyData;
use tokio::task::{JoinSet, LocalSet};

use crate::flow::{DataEntryReceiver, DataEntrySender, DataFact, IoTaskExit, ResourceEpoch};
use crate::identity::{IoEpoch, ResourceId};
use crate::{
    DeadlineRevision, EndpointReadyQueue, IoContext, IoResources, NativeEndpoint, TaskMetadata, TrackTaskError,
};

/// One sender's queued bytes and storage, read from its ledger for other crates' tests.
#[cfg(soma_internal_resource_probe)]
pub use crate::channel::fixture::queued_payload;
/// This role thread's witnessed lifetime and payload counts, for other crates' release tests.
#[cfg(soma_internal_resource_probe)]
pub use crate::witness::ledger::{LiveCounts, live_counts};

/// Fabricates a nonzero resource slot in its first generation without registering it.
pub fn resource(slot: u32) -> ResourceId {
    ResourceId::from(KeyData::from_parts(slot, 1).expect("test resource identity is valid"))
}

/// Pairs a fabricated resource slot with a nonzero I/O epoch.
pub fn source(slot: u32, epoch: u64) -> ResourceEpoch {
    ResourceEpoch::new(resource(slot), IoEpoch::new(epoch).expect("test epoch is nonzero"))
}

/// Fabricates a nonzero I/O epoch without assigning it to a resource.
pub fn epoch(value: u64) -> IoEpoch {
    IoEpoch::new(value).expect("test epoch is nonzero")
}

/// The first I/O incarnation of a registered resource.
pub const INITIAL_EPOCH: IoEpoch = IoEpoch::INITIAL;

/// Advances a fixture epoch, rejecting an exhausted incarnation sequence.
pub fn next_epoch(epoch: IoEpoch) -> IoEpoch {
    epoch
        .checked_next()
        .expect("test epoch has a successor")
}

/// Pairs a fixture resource identity with its chosen I/O incarnation.
pub fn resource_epoch(resource: ResourceId, epoch: IoEpoch) -> ResourceEpoch {
    ResourceEpoch::new(resource, epoch)
}

/// Reads a deadline's table-local registration sequence for assertions.
pub fn revision(revision: DeadlineRevision) -> u64 {
    revision.get()
}

/// Reads the resource incarnation carried by a write acknowledgement.
pub fn fact_source(fact: &DataFact) -> ResourceEpoch {
    fact.source()
}

/// The shared data-entry queue's fixed message capacity for boundary tests.
pub const fn data_entry_message_capacity() -> usize {
    crate::flow::DATA_ENTRY_MESSAGE_CAPACITY
}

/// Reserves task metadata before a test spawns and tracks the admitted task.
pub fn reserve_task(
    resources: &mut IoResources,
    metadata: TaskMetadata,
) -> std::result::Result<(), TrackTaskError> {
    resources.try_reserve_task(metadata)
}

/// Tracks a test task immediately after its successful metadata reservation and spawn.
pub fn track_reserved_task(resources: &mut IoResources, task: tokio::task::Id, metadata: TaskMetadata) {
    resources.track_reserved_task(task, metadata);
}

/// Test table mirroring the role's family names and order, so a census here covers what the role's does.
#[cfg(soma_internal_resource_probe)]
pub const OWNER_FAMILIES: [super::census::OwnerFamily; 12] = [
    super::census::OwnerFamily::new("resources"),
    super::census::OwnerFamily::new("public-flow"),
    super::census::OwnerFamily::new("endpoint"),
    super::census::OwnerFamily::new("control"),
    super::census::OwnerFamily::new("job"),
    super::census::OwnerFamily::new("file"),
    super::census::OwnerFamily::new("peer"),
    super::census::OwnerFamily::new("tty"),
    super::census::OwnerFamily::new("transit"),
    super::census::OwnerFamily::new("transport-locals"),
    super::census::OwnerFamily::new("owner-channels"),
    super::census::OwnerFamily::new("scm-rights"),
];

/// A role-owned endpoint with the same nonblocking descriptor setup as production creation.
pub fn pending_endpoint(fd: OwnedFd, read_enabled: bool, write_enabled: bool) -> Box<NativeEndpoint> {
    Box::new(NativeEndpoint::create(fd, read_enabled, write_enabled))
}

/// Finds the workspace lockfile above this package so fixtures resolve from the repository root.
pub fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|dir| {
            dir.join("Cargo.lock")
                .is_file()
        })
        .expect("no Cargo.lock above the package manifest")
}

/// Runs the named test of the current test binary alone, in a fresh sandbox, and fails unless it passed.
///
/// For tests that change process-wide state (signal masks, the umask, the process group) or need the kernel's
/// view of a lone process: in-process they would leak that state into the tests running beside them. The child
/// sees `environment` set to `1` (the test runs its body only then), an empty private `/tmp`, and a read-only
/// root. A selector that runs no test is a failure, not a pass.
pub fn run_isolated_child(environment: &str, test: &str) {
    let executable = std::env::current_exe().expect("missing unit-test executable");
    let output = Command::new("/usr/bin/timeout")
        .args([
            "--signal=TERM",
            "--kill-after=2s",
            "10s",
            "/usr/bin/bwrap",
            "--unshare-all",
            "--die-with-parent",
            "--new-session",
            "--ro-bind",
            "/",
            "/",
            "--tmpfs",
            "/tmp",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--clearenv",
            "--setenv",
            "PATH",
            "/bin:/usr/bin",
            "--setenv",
            environment,
            "1",
            "--chdir",
        ])
        .arg(repo_root())
        .arg(executable)
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .output()
        .expect("failed to launch isolated test child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output
            .status
            .success(),
        "isolated test child {test} failed: {}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status
    );
    assert!(
        stdout.contains("running 1 test"),
        "isolated test child {test} did not run exactly one test\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

/// Opens a PTY master and slave without close-on-exec or controlling-terminal acquisition.
pub fn open_pty() -> io::Result<(OwnedFd, OwnedFd)> {
    let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY;
    let master = openpt(flags)?;
    grantpt(&master)?;
    unlockpt(&master)?;
    let slave = ioctl_tiocgptpeer(&master, flags)?;
    Ok((master, slave))
}

/// Runs a fixture future on a current-thread runtime and local task set.
pub fn run_local<R: Future>(main: impl FnOnce() -> R) -> io::Result<R::Output> {
    let runtime = crate::build_current_thread()?;
    let local = LocalSet::new();
    Ok(runtime.block_on(local.run_until(main())))
}

/// The role driver's endpoint path and nothing else: resource table, ready queue, one dispatch turn, waiting for readiness.
pub struct EndpointHarness {
    resources: IoResources,
    tasks: JoinSet<IoTaskExit>,
    data_sender: DataEntrySender,
    // Retain the receiving half so the fixture's data route stays open.
    _data_receiver: DataEntryReceiver,
    endpoint_ready: Arc<EndpointReadyQueue>,
    turn_requested: bool,
}

impl EndpointHarness {
    /// Creates an empty resource table, data route and endpoint readiness queue.
    pub fn start() -> io::Result<Self> {
        let (data_sender, data_receiver) = crate::flow::data_entry();
        Ok(Self {
            resources: IoResources::default(),
            tasks: JoinSet::new(),
            data_sender,
            _data_receiver: data_receiver,
            endpoint_ready: Arc::default(),
            turn_requested: false,
        })
    }

    /// Borrows the fixture's runtime facilities without any application state.
    pub fn io_context(&mut self) -> HarnessIo<'_> {
        HarnessIo(IoContext::new(
            &mut self.resources,
            &mut self.tasks,
            &self.data_sender,
            &self.endpoint_ready,
            &mut self.turn_requested,
        ))
    }

    /// Dispatches at most the entry queue length so requeued readiness waits for the next turn.
    pub fn dispatch_endpoint_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut IoResources, ResourceEpoch),
    ) -> usize {
        let cutoff = self
            .endpoint_ready
            .len();
        let mut dispatched = 0;
        while dispatched < cutoff {
            let Some(source) = self
                .endpoint_ready
                .pop()
            else {
                break;
            };
            dispatch(&mut self.resources, source);
            dispatched += 1;
        }
        dispatched
    }

    /// Consumes an explicitly requested turn or waits until an endpoint queues readiness.
    pub async fn wait_for_progress(&mut self) -> io::Result<()> {
        if self.turn_requested {
            self.turn_requested = false;
            return Ok(());
        }
        poll_fn(|context| {
            self.endpoint_ready
                .poll_ready(context)
        })
        .await;
        Ok(())
    }

    /// Aborts all fixture tasks and waits until every task has been joined.
    pub async fn shutdown(&mut self) -> io::Result<()> {
        self.tasks
            .abort_all();
        while self
            .tasks
            .join_next()
            .await
            .is_some()
        {}
        Ok(())
    }
}

/// A temporary runtime I/O view matching the endpoint tests' existing borrowing shape.
pub struct HarnessIo<'a>(IoContext<'a>);

impl<'a> HarnessIo<'a> {
    /// Borrows the wrapped runtime context for one synchronous endpoint operation.
    pub fn io(&mut self) -> &mut IoContext<'a> {
        &mut self.0
    }
}
