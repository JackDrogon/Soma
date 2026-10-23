#![allow(unsafe_code)]

use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream as StdUnixStream;

use bstr::BString;
use nix::sys::signal::{Signal, kill};
use nix::unistd::{ForkResult, Pid};
use rustix::fs::{Mode, OFlags, fcntl_getfl, fcntl_setfl, open};
use rustix::io::{read, write};
use rustix::net::{AddressFamily, SocketFlags, SocketType};
use rustix::process::chdir;
use rustix::stdio::{dup2_stderr, dup2_stdin, dup2_stdout};
use rustix::termios::Winsize;
use tokio::io::Interest;
use tokio::net::UnixStream;
use tokio::sync::{mpsc, watch};

use super::exec_string::ExecString;
use super::job::{Job, JobFlags, JobInit, JobNotifications, JobOwner, JobReleased};
use super::job_registry::JobRegistry;
use super::job_transport::{JobControl, JobOutputSender};
use super::prepared_exec::PreparedPath;
use crate::kernel::environment::Environment;
use crate::kernel::error::{Error, ProcessError, Result};
use crate::kernel::identity::JobId;
use crate::platform::pty::open_pty;
use crate::platform::shell::{checkshell, shell_argv0};
use crate::process::{
    _exit, ChildArgv, ChildExec, ExecSignalState, PreparedArgv, PreparedEnvironment, PreparedEnvironmentVariant,
    PreparedExec,
};
use crate::process::{JobDriverEvent, JobEventSender};
use crate::runtime::channel;
use crate::runtime::flow::{
    DataEntrySender, IoFailure, IoTaskExit, PendingWrite, ResourceEpoch, ResourceFlowProducer, TerminalCause,
    TransitBytes,
};
use crate::runtime::identity::ResourceId;
use crate::runtime::{
    IoResources, IoTaskKind, PollableTaskResource, QuiesceIntent, TaskMetadata, TrackTaskError,
    TransportTaskResource, UnregisteredResource,
};
use crate::runtime::{READ_QUANTUM, StreamTerminalCause};

use crate::kernel::geometry::Size;
use crate::kernel::model_key::SessionKey;
use crate::platform::log::LogBytes;
use crate::text::c_string_bytes;
/// Keeps the registered stream or PTY resource alive until its transport takes ownership.
/// A stream uses the Tokio transport lease; a PTY uses a pollable descriptor lease.
enum JobEndpointLease {
    Stream(TransportTaskResource),
    Pollable(PollableTaskResource),
}

/// Borrowed raw shell command.
/// Parent-side launch prepares C-string prefixes without retaining the caller's borrow in the job.
pub enum JobCommand<'a> {
    Shell(&'a [u8]),
}

/// Borrowed launch request corresponding to tmux `job_run()` inputs other than callbacks.
/// Session defaults and environment overrides are snapshotted before fork;
/// cwd is optional, and size is used only for PTY jobs.
pub struct JobSpec<'a> {
    pub command: JobCommand<'a>,
    pub owner: JobOwner,
    pub environment: Option<&'a Environment>,
    pub session: Option<SessionKey>,
    pub cwd: Option<&'a [u8]>,
    pub flags: JobFlags,
    pub size: Size,
}

impl<'a> JobSpec<'a> {
    /// `command` with no extra environment, session or cwd, no flags and no PTY size.
    pub fn new(command: JobCommand<'a>) -> Self {
        Self {
            command,
            owner: JobOwner::Detached,
            environment: None,
            session: None,
            cwd: None,
            flags: JobFlags::empty(),
            size: Size::default(),
        }
    }
}

/// Owned launch facts transferred once from the application into process preparation.
pub struct JobLaunchFacts {
    environment: Environment,
    configured_shell: Option<BString>,
    home: Option<BString>,
}

impl JobLaunchFacts {
    /// Takes the existing snapshots without copying them or validating the configured shell.
    pub fn new(environment: Environment, configured_shell: Option<BString>, home: Option<BString>) -> Self {
        Self {
            environment,
            configured_shell,
            home,
        }
    }
}

/// Prepares one possible child cwd environment without changing its base snapshot.
/// PWD changes first; shell commands using the configured shell then replace or append SHELL,
/// matching the child-side order in `job_run()`. An unchanged variant borrows the base owner.
fn prepare_job_environment_variant<'a>(
    environment: &'a PreparedEnvironment,
    pwd: Option<&[u8]>,
    shell: &[u8],
    use_late_shell: bool,
) -> PreparedEnvironmentVariant<'a> {
    let base = match pwd {
        Some(pwd) => environment.with_pwd(pwd),
        None => PreparedEnvironmentVariant::Borrowed(environment),
    };
    if !use_late_shell {
        return base;
    }
    base.child_view()
        .with_variable(b"SHELL", shell)
}

/// Startup failure with its original OS error, when present, and explicit owner release.
#[derive(Debug)]
pub struct JobLaunchFailure {
    pub error: Option<Error>,
    pub released: JobReleased,
}

/// Single-use closing admission, with no job ID, resource registration or owner pin.
/// Facts must be collected and launch completed synchronously in the same role turn.
pub struct JobLaunchPermit {
    owner: JobOwner,
}

/// Rejects shutdown before the caller reads environment, configuration or home.
/// Dropping an unused permit has no side effects; it does not own a registered job.
pub fn admit_launch(
    jobs: &JobRegistry,
    owner: JobOwner,
) -> std::result::Result<JobLaunchPermit, JobLaunchFailure> {
    if jobs.closing() {
        return Err(JobLaunchFailure {
            error: None,
            released: JobReleased::new(owner),
        });
    }
    Ok(JobLaunchPermit {
        owner,
    })
}

/// Consumes closing admission and concrete launch data, without querying application state.
/// Startup rejection returns the admitted owner; child exec failures remain asynchronous.
pub(crate) fn launch(
    jobs: &mut JobRegistry,
    resources: &mut IoResources,
    permit: JobLaunchPermit,
    input: JobLaunch<'_>,
    notifications: JobNotifications,
    routes: (&DataEntrySender, &JobEventSender),
    spawn: impl FnOnce(&mut IoResources, TaskMetadata, JobTransport) -> std::result::Result<(), TrackTaskError>,
) -> std::result::Result<JobId, JobLaunchFailure> {
    let owner = permit.owner;
    let result = input.start(jobs, resources, owner, notifications, routes, spawn);
    match result {
        Ok(Some(job)) => Ok(job),
        Ok(None) => Err(JobLaunchFailure {
            error: None,
            released: JobReleased::new(owner),
        }),
        Err(error) => Err(JobLaunchFailure {
            error: Some(error),
            released: JobReleased::new(owner),
        }),
    }
}

/// Parent-side launch inputs owning the environment and configured shell/home snapshots.
/// Command and cwd still borrow the caller; preparation owners remain local across fork,
/// while the registered job retains only its command text and notification subscriptions.
pub struct JobLaunch<'a> {
    command: JobCommand<'a>,
    cwd: Option<&'a [u8]>,
    home: Option<BString>,
    environment: Environment,
    configured_shell: Option<BString>,
    flags: JobFlags,
    size: Size,
}

const JOB_OUTPUT_CAPACITY: usize = 32;
const JOB_OUTPUT_COALESCE_LIMIT: usize = READ_QUANTUM;

/// Transport-owned receiving end of the job's outbound byte queue.
type JobOutputReceiver = channel::Receiver<Vec<u8>>;

/// Creates a job's outbound route, bounded by message count rather than total payload bytes.
fn job_output_channel() -> (JobOutputSender, JobOutputReceiver) {
    channel::bounded(JOB_OUTPUT_CAPACITY)
}

/// The task's exclusive transport lease: a native socket stream or a registered pollable descriptor.
/// The driver resource table retains the root; this value owns the task-side hold and registration role.
enum JobEndpoint {
    Stream(TransportTaskResource),
    Pollable(PollableTaskResource),
}

/// Duplex I/O state owned by one supervised job task after the parent has forked and registered its fd.
///
/// Holds the transport lease, partial writes and at most one read chunk awaiting event capacity.
/// Replaces the I/O responsibilities of upstream `job_read_callback()`, `job_write_callback()` and
/// `job_error_callback()` without owning the child's PID or calling wait: the server reaper and job
/// registry coordinate child completion separately. `keep_write` preserves `JOB_KEEPWRITE` behavior;
/// transport cancellation or read termination need not drain queued writes.
pub(crate) struct JobTransport {
    source: ResourceEpoch,
    endpoint: JobEndpoint,
    output: JobOutputReceiver,
    events: JobEventSender,
    control: watch::Receiver<JobControl>,
    keep_write: bool,
    producer: ResourceFlowProducer,
    /// Output the task has taken off its channel and is writing out. A job
    /// owner only holds the input it has read back, so nothing else counts
    /// these bytes.
    current_write: Option<PendingWrite>,
    // A new backlog gets one direct nonblocking attempt before readiness is
    // trusted; Linux pipes may have writable space below the POLLOUT threshold.
    write_probe: bool,
    /// Read payload the event channel could not take yet. It keeps its transit
    /// witness while it is parked, so a task cancelled here does not drop the
    /// bytes out of the census.
    pending_output: Option<TransitBytes>,
    write_closed: bool,
}

/// One selected transport wakeup, carrying any owned byte chunk or reserved event slot into dispatch.
/// Readiness is only permission to attempt I/O, not evidence that bytes were transferred.
enum JobWake {
    Control(JobControl),
    OutputPermit(std::result::Result<channel::OwnedPermit<JobDriverEvent>, mpsc::error::SendError<()>>),
    Output(Option<Vec<u8>>),
    Read(io::Result<()>),
    Write(io::Result<()>),
}

impl JobTransport {
    /// Takes a registered socket lease and job routes without starting I/O or taking PID ownership.
    /// The lease, source and progress producer must refer to the same admitted resource epoch.
    fn stream(
        source: ResourceEpoch,
        resource: TransportTaskResource,
        output: JobOutputReceiver,
        events: JobEventSender,
        control: watch::Receiver<JobControl>,
        keep_write: bool,
        producer: ResourceFlowProducer,
    ) -> Self {
        Self::new(source, JobEndpoint::Stream(resource), output, events, control, keep_write, producer)
    }

    /// Takes a pollable descriptor lease, normally the PTY master retained by the fork parent.
    /// The descriptor must be nonblocking, and lease, source and producer must share one resource epoch.
    fn pollable(
        source: ResourceEpoch,
        resource: PollableTaskResource,
        output: JobOutputReceiver,
        events: JobEventSender,
        control: watch::Receiver<JobControl>,
        keep_write: bool,
        producer: ResourceFlowProducer,
    ) -> Self {
        Self::new(source, JobEndpoint::Pollable(resource), output, events, control, keep_write, producer)
    }

    /// Initializes task-local duplex state around an admitted lease; no bytes have been read or written.
    fn new(
        source: ResourceEpoch,
        endpoint: JobEndpoint,
        output: JobOutputReceiver,
        events: JobEventSender,
        control: watch::Receiver<JobControl>,
        keep_write: bool,
        producer: ResourceFlowProducer,
    ) -> Self {
        Self {
            source,
            endpoint,
            output,
            events,
            control,
            keep_write,
            producer,
            current_write: None,
            write_probe: false,
            pending_output: None,
            write_closed: false,
        }
    }

    /// Takes an outbound chunk into the partial-write buffer, discarding an already written prefix.
    /// A newly nonempty backlog enables a direct nonblocking write probe before waiting on readiness.
    fn append_output(&mut self, mut bytes: Vec<u8>) {
        match &mut self.current_write {
            Some(current) => {
                let had_pending = !current.is_drained();
                current.absorb(&mut bytes);
                self.write_probe |= !had_pending && !current.is_drained();
            }
            None => {
                self.write_probe = !bytes.is_empty();
                self.current_write = Some(PendingWrite::hold(bytes));
            }
        }
    }

    /// Coalesces a bounded number of available outbound chunks while below the buffer-size target.
    /// A whole accepted chunk may exceed that target; empty or closed routes end collection.
    fn collect_queued_output(&mut self) {
        let mut collected = 0;
        while collected < JOB_OUTPUT_CAPACITY && self.buffered_write_len() < JOB_OUTPUT_COALESCE_LIMIT {
            let Ok(bytes) = self
                .output
                .try_recv()
            else {
                break;
            };
            self.append_output(bytes);
            collected += 1;
        }
    }

    /// Counts only the unwritten tail held by this task, not bytes still queued by the job owner.
    fn buffered_write_len(&self) -> usize {
        self.current_write
            .as_ref()
            .map_or(0, |pending| {
                pending
                    .remaining()
                    .len()
            })
    }

    /// Drives I/O, attempts to publish its terminal event, then returns the join-time write fence.
    /// The same event route orders successfully delivered read chunks before terminal publication.
    /// A failed terminal send is ignored because the owner route is gone. A previously half-closed
    /// write direction reports `Drained`; otherwise the fence carries the transport termination cause.
    /// Returning drops task-owned buffers and the lease, but does not reap the child or retire its root.
    pub(crate) async fn run(mut self) -> IoTaskExit {
        #[cfg(feature = "usdt-probes")]
        let cause = {
            let source = self.source;
            crate::runtime::trace::poll_transport(source, self.drive()).await
        };
        #[cfg(not(feature = "usdt-probes"))]
        let cause = self
            .drive()
            .await;
        let _ = self
            .events
            .send(JobDriverEvent::Terminal {
                source: self.source,
                cause,
            })
            .await;
        let terminal = match cause {
            StreamTerminalCause::Eof => TerminalCause::Eof,
            StreamTerminalCause::Cancelled => TerminalCause::Cancelled,
            StreamTerminalCause::Failed(failure) => TerminalCause::Failed(failure),
        };
        IoTaskExit::new(
            self.source,
            self.producer
                .write_fence(if self.write_closed {
                    TerminalCause::Drained
                } else {
                    terminal
                }),
        )
    }

    /// Selects cancellation, event capacity, outbound chunks and duplex readiness until transport termination.
    /// Retains a read chunk when its event route is full and stops further reads until handoff, while
    /// still selecting writes and control. Reports physical write progress before owner write events.
    /// Closed outbound input half-closes only after its current write drains unless `keep_write` is set.
    /// Close returns `Cancelled`; zero read or PTY `EIO` returns EOF; other failures retain their I/O cause.
    /// These terminal paths do not wait for pending writes or the child's reap status.
    async fn drive(&mut self) -> StreamTerminalCause {
        loop {
            // Step 1: observe cancellation before consuming more queued writes or probing the descriptor.
            let control = *self
                .control
                .borrow();
            match control {
                JobControl::Running => {}
                JobControl::Close => return StreamTerminalCause::Cancelled,
            }
            match self
                .prepare_write_turn()
                .await
            {
                Ok(true) => continue,
                Ok(false) => {}
                Err(cause) => return cause,
            }

            // Step 2: select capacity and duplex readiness in the original biased priority order.
            let wants_read = self
                .pending_output
                .is_none();
            let wants_write = self
                .current_write
                .is_some();
            let accepts_output = !self.write_closed
                && !self
                    .output
                    .is_closed()
                && self.buffered_write_len() < JOB_OUTPUT_COALESCE_LIMIT;
            let events = self
                .events
                .clone();
            let wake = tokio::select! {
                biased;
                changed = self.control.changed() => {
                    let _ = changed;
                    JobWake::Control(*self.control.borrow())
                }
                permit = events.reserve_owned(), if self.pending_output.is_some() => {
                    JobWake::OutputPermit(permit)
                }
                ready = endpoint_writable(&self.endpoint), if wants_write => JobWake::Write(ready),
                bytes = self.output.recv(), if accepts_output => {
                    JobWake::Output(bytes)
                }
                ready = endpoint_readable(&self.endpoint), if wants_read => JobWake::Read(ready),
            };
            // Step 3: publish progress before the next turn; terminal causes never wait for child reaping.
            if let Some(cause) = self
                .dispatch_wake(wake)
                .await
            {
                return cause;
            }
        }
    }

    /// Clears drained writes, coalesces the outbound queue and probes before trusting readiness.
    /// True requests another control check after successful direct progress.
    /// # Errors
    /// Reports half-close, write or progress-channel failure with its original terminal cause.
    async fn prepare_write_turn(&mut self) -> std::result::Result<bool, StreamTerminalCause> {
        if self
            .current_write
            .as_ref()
            .is_some_and(PendingWrite::is_drained)
        {
            self.current_write = None;
            self.write_probe = false;
        }
        if !self.write_closed {
            self.collect_queued_output();
            if self
                .current_write
                .is_none()
                && self
                    .output
                    .is_closed()
                && !self.keep_write
            {
                if let Err(error) = self.shutdown_write() {
                    return Err(StreamTerminalCause::from_error(&error));
                }
                self.write_closed = true;
            }
        }
        if self.write_probe {
            self.write_probe = false;
            match self.probe_write_once() {
                Ok(written) => {
                    self.write_probe = true;
                    if let Some(cause) = self
                        .report_write_progress(written)
                        .await
                    {
                        return Err(cause);
                    }
                    return Ok(true);
                }
                Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {
                }
                Err(error) => return Err(StreamTerminalCause::from_error(&error)),
            }
        }
        Ok(false)
    }

    /// Dispatches one wake without changing the selection order or dropping a backpressured read chunk.
    /// # Panics
    /// Panics if an output permit is selected without the pending bytes required by its guard.
    async fn dispatch_wake(&mut self, wake: JobWake) -> Option<StreamTerminalCause> {
        match wake {
            JobWake::Control(JobControl::Running) => {}
            JobWake::Control(JobControl::Close) => return Some(StreamTerminalCause::Cancelled),
            JobWake::OutputPermit(Ok(permit)) => {
                permit.send(JobDriverEvent::Output {
                    source: self.source,
                    bytes: self
                        .pending_output
                        .take()
                        .expect("job output permit without bytes"),
                });
            }
            JobWake::OutputPermit(Err(_)) => {
                return Some(StreamTerminalCause::Failed(IoFailure::from_parts(
                    io::ErrorKind::BrokenPipe,
                    None,
                )));
            }
            JobWake::Output(Some(bytes)) => self.append_output(bytes),
            JobWake::Output(None)
                if !self.keep_write
                    && self
                        .current_write
                        .is_none() =>
            {
                if let Err(error) = self.shutdown_write() {
                    return Some(StreamTerminalCause::from_error(&error));
                }
                self.write_closed = true;
            }
            JobWake::Output(None) => {}
            JobWake::Read(Ok(())) => return self.read_ready(),
            JobWake::Read(Err(error)) => return Some(StreamTerminalCause::from_error(&error)),
            JobWake::Write(Ok(())) => match self.write_once() {
                Ok(0) => {}
                Ok(written) => {
                    self.write_probe = true;
                    return self
                        .report_write_progress(written)
                        .await;
                }
                Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {
                }
                Err(error) => return Some(StreamTerminalCause::from_error(&error)),
            },
            JobWake::Write(Err(error)) => return Some(StreamTerminalCause::from_error(&error)),
        }
        None
    }

    /// Attempts a ready read and either publishes its counted payload or parks it until event capacity returns.
    /// Zero read and PTY EIO retain EOF semantics; transient readiness races leave the next turn eligible.
    fn read_ready(&mut self) -> Option<StreamTerminalCause> {
        let bytes = match self.read_once() {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Some(StreamTerminalCause::Eof),
            Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {
                return None;
            }
            Err(error) if error.raw_os_error() == Some(rustix::io::Errno::IO.raw_os_error()) => {
                return Some(StreamTerminalCause::Eof);
            }
            Err(error) => return Some(StreamTerminalCause::from_error(&error)),
        };
        // The bytes stay counted whether delivered now or parked until capacity returns.
        match self
            .events
            .try_send(JobDriverEvent::Output {
                source: self.source,
                bytes: TransitBytes::hold(bytes),
            }) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(event)) => {
                let JobDriverEvent::Output {
                    bytes,
                    ..
                } = event
                else {
                    unreachable!("job read generated a non-output event")
                };
                self.pending_output = Some(bytes);
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                return Some(StreamTerminalCause::Failed(IoFailure::from_parts(
                    io::ErrorKind::BrokenPipe,
                    None,
                )));
            }
        }
        None
    }

    /// Reports physical bytes to flow accounting before notifying the job owner, on both write paths.
    /// A lost progress route terminates the transport as BrokenPipe without attempting the later send.
    async fn report_write_progress(&mut self, written: usize) -> Option<StreamTerminalCause> {
        if self
            .producer
            .report_write(written)
            .await
            .is_err()
            || self
                .events
                .send(JobDriverEvent::WriteProgress {
                    source: self.source,
                })
                .await
                .is_err()
        {
            return Some(StreamTerminalCause::Failed(IoFailure::from_parts(io::ErrorKind::BrokenPipe, None)));
        }
        None
    }

    /// Attempts one nonblocking read of at most the job read quantum into owned byte storage.
    /// Zero read yields `None`; readiness, interruption and OS errors propagate for the drive loop to classify.
    fn read_once(&self) -> io::Result<Option<Vec<u8>>> {
        let mut bytes = vec![0; READ_QUANTUM];
        let read = match &self.endpoint {
            JobEndpoint::Stream(resource) => resource
                .stream()
                .expect("job stream task lost stream")
                .try_read(&mut bytes)?,
            JobEndpoint::Pollable(resource) => resource
                .registration()
                .try_io(Interest::READABLE, |lease| read(lease, &mut bytes).map_err(io::Error::from))?,
        };
        if read == 0 {
            return Ok(None);
        }
        bytes.truncate(read);
        Ok(Some(bytes))
    }

    /// Attempts one readiness-backed write and advances only the successfully written prefix.
    /// Requires a current outbound buffer. Zero write is `WriteZero`; other errors propagate without advancing.
    fn write_once(&mut self) -> io::Result<usize> {
        let pending = self
            .current_write
            .as_mut()
            .expect("job writable branch without output");
        let written = match &self.endpoint {
            JobEndpoint::Stream(resource) => resource
                .stream()
                .expect("job stream task lost stream")
                .try_write(pending.remaining())?,
            JobEndpoint::Pollable(resource) => resource
                .registration()
                .try_io(Interest::WRITABLE, |lease| {
                    write(lease, pending.remaining()).map_err(io::Error::from)
                })?,
        };
        if written == 0 {
            return Err(io::Error::new(io::ErrorKind::WriteZero, "job write made no progress"));
        }
        pending.advance(written);
        Ok(written)
    }

    /// Gives a current outbound buffer one direct nonblocking write attempt before trusting readiness.
    /// Pollable pipes use the full remaining slice, not shrinking probes for spare page space.
    /// Advances only on success; zero write is `WriteZero`, and other errors remain unchanged.
    fn probe_write_once(&mut self) -> io::Result<usize> {
        let pending = self
            .current_write
            .as_mut()
            .expect("job write probe without output");
        let written = match &self.endpoint {
            JobEndpoint::Stream(resource) => resource
                .stream()
                .expect("job stream task lost stream")
                .try_write(pending.remaining())?,
            // One attempt, like upstream's evbuffer write: a full pipe waits for
            // its reader to free a slot instead of being probed with shrinking
            // writes for room left in its last page.
            JobEndpoint::Pollable(resource) => {
                write(resource.as_fd(), pending.remaining()).map_err(io::Error::from)?
            }
        };
        if written == 0 {
            return Err(io::Error::new(io::ErrorKind::WriteZero, "job write made no progress"));
        }
        pending.advance(written);
        Ok(written)
    }

    /// Requests `SHUT_WR` without releasing the endpoint lease or closing its read direction.
    /// Implements the half-close from upstream `job_write_callback()`; unsupported descriptors and
    /// other OS failures propagate to the drive loop rather than being treated as successful closure.
    fn shutdown_write(&self) -> io::Result<()> {
        match &self.endpoint {
            JobEndpoint::Stream(resource) => rustix::net::shutdown(
                resource
                    .stream()
                    .expect("job stream task lost stream"),
                rustix::net::Shutdown::Write,
            ),
            JobEndpoint::Pollable(resource) => {
                rustix::net::shutdown(resource.as_fd(), rustix::net::Shutdown::Write)
            }
        }
        .map_err(io::Error::from)
    }
}

/// Waits for read readiness on the existing socket or pollable registration without consuming bytes.
/// Readiness failures propagate; a successful wake may still be followed by `WouldBlock`.
async fn endpoint_readable(endpoint: &JobEndpoint) -> io::Result<()> {
    match endpoint {
        JobEndpoint::Stream(resource) => {
            resource
                .stream()
                .expect("job stream task lost stream")
                .readable()
                .await
        }
        JobEndpoint::Pollable(resource) => resource
            .registration()
            .ready(Interest::READABLE)
            .await
            .map(|_| ()),
    }
}

/// Waits for write readiness on the existing registration without changing partial-write progress.
/// Readiness failures propagate; the subsequent nonblocking attempt decides actual progress.
async fn endpoint_writable(endpoint: &JobEndpoint) -> io::Result<()> {
    match endpoint {
        JobEndpoint::Stream(resource) => {
            resource
                .stream()
                .expect("job stream task lost stream")
                .writable()
                .await
        }
        JobEndpoint::Pollable(resource) => resource
            .registration()
            .ready(Interest::WRITABLE)
            .await
            .map(|_| ()),
    }
}

/// Job child bootstrap inputs borrowing parent-owned descriptors, cwd strings and exec storage.
/// Owners remain live through fork; the child must terminate with exec or `_exit`, never Drop.
struct JobSpawnData<'a> {
    signal_state: ExecSignalState,
    sockets: Option<[BorrowedFd<'a>; 2]>,
    show_stderr: bool,
    cwd: ChildPath<'a>,
    home: ChildPath<'a>,
    environments: JobEnvironmentCandidates<'a>,
}

impl<'a> JobSpawnData<'a> {
    /// Collects parent-prepared job bootstrap views without I/O or allocation.
    /// All borrowed descriptor and exec owners must outlive the forked child bootstrap.
    fn prepare(
        signal_state: ExecSignalState,
        sockets: Option<[BorrowedFd<'a>; 2]>,
        show_stderr: bool,
        cwd: ChildPath<'a>,
        home: ChildPath<'a>,
        environments: JobEnvironmentCandidates<'a>,
    ) -> Self {
        Self {
            signal_state,
            sockets,
            show_stderr,
            cwd,
            home,
            environments,
        }
    }
}

/// Optional prepared path borrowed from parent-owned storage through child cwd selection.
/// Copying this view does not create an owner that could run Drop after fork.
#[derive(Clone, Copy)]
struct ChildPath<'a> {
    value: Option<&'a ExecString>,
}

impl<'a> ChildPath<'a> {
    /// Borrows an optional parent-owned string without copying its bytes.
    fn borrowed(value: Option<&'a ExecString>) -> Self {
        Self {
            value,
        }
    }
}

/// Borrowed job exec attempt tied to the environment and PATH selected for one cwd outcome.
/// Its parent-side preparation owners stay live until child exec or `_exit`.
#[derive(Clone, Copy)]
struct JobEnvironment<'a> {
    exec: ChildExec<'a>,
}

impl<'a> JobEnvironment<'a> {
    /// Associates a prebuilt exec view with one possible job cwd selection.
    fn new(exec: ChildExec<'a>) -> Self {
        Self {
            exec,
        }
    }
}

/// Prebuilt exec attempts for unchanged cwd, requested cwd, HOME fallback and root fallback.
/// Child cwd selection uses only these borrowed views, never prepares a new environment.
#[derive(Clone, Copy)]
struct JobEnvironmentCandidates<'a> {
    preserve: JobEnvironment<'a>,
    requested: JobEnvironment<'a>,
    home: JobEnvironment<'a>,
    root: JobEnvironment<'a>,
}

/// Distinguishes fork failure from PTY setup failure at the OS boundary.
/// The parent restores its signal mask before reporting either outcome.
enum JobSpawnFailure {
    Fork(io::Error),
    Pty(io::Error),
}

/// Read-only parent admission facts from one completed `job_run()` fork.
/// Routes borrow the role's existing senders; descriptor and callback ownership stay explicit arguments.
struct JobAdmission<'a> {
    command: &'a [u8],
    owner: JobOwner,
    process_id: Pid,
    flags: JobFlags,
    routes: (&'a DataEntrySender, &'a JobEventSender),
}

impl<'launch> JobLaunch<'launch> {
    /// Combines already sampled facts with command data, retaining no configuration or session access.
    pub fn new(
        command: JobCommand<'launch>,
        cwd: Option<&'launch [u8]>,
        facts: JobLaunchFacts,
        flags: JobFlags,
        size: Size,
    ) -> Self {
        let JobLaunchFacts {
            environment,
            configured_shell,
            home,
        } = facts;
        Self {
            command,
            cwd,
            home,
            environment,
            configured_shell,
            flags,
            size,
        }
    }

    /// Prepares, forks and registers the parent side of tmux's `job_run()`.
    /// All argv, environment, PATH and exec owners stay live through child bootstrap;
    /// only the parent registers I/O. Socketpair/fork errors propagate after mask restoration.
    /// PTY or post-fork setup failure returns `Ok(None)`, terminating the child when needed.
    /// # Errors
    /// Propagates socketpair and fork failures; exec failure remains asynchronous in the child.
    /// # Panics
    /// Panics if a newly admitted resource cannot provide its epoch or matching lease, or a job ID overflows.
    fn start(
        self,
        jobs: &mut JobRegistry,
        resources: &mut IoResources,
        owner: JobOwner,
        mut notifications: JobNotifications,
        routes: (&DataEntrySender, &JobEventSender),
        spawn: impl FnOnce(&mut IoResources, TaskMetadata, JobTransport) -> std::result::Result<(), TrackTaskError>,
    ) -> Result<Option<JobId>> {
        let mut spawn = Some(spawn);
        // Step 1: freeze all strings and exec tables in the parent; child bootstrap must never allocate.
        let Self {
            command: JobCommand::Shell(command),
            cwd,
            home,
            environment,
            configured_shell,
            flags,
            size,
        } = self;
        let shell: &[u8] = match configured_shell.as_ref() {
            Some(shell) if checkshell(shell) => shell,
            _ => b"/bin/sh",
        };

        let argv0 = shell_argv0(shell, false);
        let cwd_image = cwd.map(ExecString::new);
        let cwd = cwd_image.as_ref();
        let prepared_argv = PreparedArgv::from_words(&[&argv0, b"-c", command]);
        let argv_view = prepared_argv.child_view();

        let home_image = home
            .as_ref()
            .map(|home| ExecString::new(home));
        let home = home_image.as_ref();
        let home_view = ChildPath::borrowed(home);

        let prepared_environment = PreparedEnvironment::prepare(&environment);
        let use_late_shell = flags.contains(JobFlags::DEFAULTSHELL);
        let (preserve_env, requested_env, home_env, root_env) =
            Self::environment_variants(&prepared_environment, cwd, home, shell, use_late_shell);
        let preserve_view = preserve_env.child_view();
        let shell_fallback = b"/bin/sh";
        let exec_program = shell;
        let (preserve_path, requested_path, home_path, root_path) =
            Self::path_variants(exec_program, &preserve_env, &requested_env, &home_env, &root_env);
        let preserve_exec = PreparedExec::prepare(argv_view, preserve_view, &preserve_path, shell_fallback);
        let requested_exec = Self::prepare_optional_exec(
            argv_view,
            requested_env.as_ref(),
            requested_path.as_ref(),
            shell_fallback,
        );
        let home_exec =
            Self::prepare_optional_exec(argv_view, home_env.as_ref(), home_path.as_ref(), shell_fallback);
        let root_exec =
            Self::prepare_optional_exec(argv_view, root_env.as_ref(), root_path.as_ref(), shell_fallback);
        // A missing cwd branch cannot be selected; reuse preserve rather than prepare unused tables.
        let environment_candidates = Self::environment_candidates(
            &preserve_exec,
            requested_exec.as_ref(),
            home_exec.as_ref(),
            root_exec.as_ref(),
        );
        // Step 2: fork with those owners still live; every parent exit restores the original signal mask.
        let Some((process_id, descriptor)) =
            Self::spawn_prepared(command, shell, cwd, home_view, environment_candidates, flags, size)?
        else {
            return Ok(None);
        };
        // Step 3: admit the resource and transport before publishing the job owner to its registry.
        Self::admit_job(
            jobs,
            resources,
            JobAdmission {
                command,
                owner,
                process_id,
                flags,
                routes,
            },
            descriptor,
            &mut notifications,
            &mut spawn,
        )
    }

    /// Prepares an exec table only for a reachable cwd branch whose environment and PATH both exist.
    /// The returned table borrows the frozen parent owners through child exec or `_exit`.
    fn prepare_optional_exec<'a>(
        argv: ChildArgv<'a>,
        environment: Option<&'a PreparedEnvironmentVariant<'_>>,
        path: Option<&'a PreparedPath>,
        shell: &[u8],
    ) -> Option<PreparedExec<'a>> {
        let (Some(environment), Some(path)) = (environment, path) else {
            return None;
        };
        Some(PreparedExec::prepare(argv, environment.child_view(), path, shell))
    }

    /// Borrows the cwd-specific exec owners for child selection; unreachable branches reuse the preserve view.
    /// All exec, PATH and environment owners must remain live until the child execs or exits.
    fn environment_candidates<'a>(
        preserve: &'a PreparedExec<'a>,
        requested: Option<&'a PreparedExec<'a>>,
        home: Option<&'a PreparedExec<'a>>,
        root: Option<&'a PreparedExec<'a>>,
    ) -> JobEnvironmentCandidates<'a> {
        JobEnvironmentCandidates {
            preserve: JobEnvironment::new(ChildExec::borrowed(preserve)),
            requested: JobEnvironment::new(ChildExec::borrowed(requested.unwrap_or(preserve))),
            home: JobEnvironment::new(ChildExec::borrowed(home.unwrap_or(preserve))),
            root: JobEnvironment::new(ChildExec::borrowed(root.unwrap_or(preserve))),
        }
    }

    /// Prepares only reachable cwd outcomes from `job_run()` without changing the base environment.
    /// PWD and late SHELL ordering stays in the shared variant builder; all owners remain parent-side.
    fn environment_variants<'a>(
        prepared_environment: &'a PreparedEnvironment,
        cwd: Option<&ExecString>,
        home: Option<&ExecString>,
        shell: &[u8],
        use_late_shell: bool,
    ) -> (
        PreparedEnvironmentVariant<'a>,
        Option<PreparedEnvironmentVariant<'a>>,
        Option<PreparedEnvironmentVariant<'a>>,
        Option<PreparedEnvironmentVariant<'a>>,
    ) {
        let cwd = cwd.map(ExecString::as_bytes);
        let home = home.map(ExecString::as_bytes);
        let preserve_env = prepare_job_environment_variant(prepared_environment, None, shell, use_late_shell);
        let requested_env = if cwd.is_some() {
            Some(prepare_job_environment_variant(prepared_environment, cwd, shell, use_late_shell))
        } else {
            None
        };
        let home_env = if cwd.is_some() && home.is_some() {
            Some(prepare_job_environment_variant(prepared_environment, home, shell, use_late_shell))
        } else {
            None
        };
        let root_env = if cwd.is_some() {
            Some(prepare_job_environment_variant(prepared_environment, Some(b"/"), shell, use_late_shell))
        } else {
            None
        };
        (preserve_env, requested_env, home_env, root_env)
    }

    /// Freezes PATH candidates per reachable environment before any exec table borrows them.
    fn path_variants(
        exec_program: &[u8],
        preserve_env: &PreparedEnvironmentVariant<'_>,
        requested_env: &Option<PreparedEnvironmentVariant<'_>>,
        home_env: &Option<PreparedEnvironmentVariant<'_>>,
        root_env: &Option<PreparedEnvironmentVariant<'_>>,
    ) -> (PreparedPath, Option<PreparedPath>, Option<PreparedPath>, Option<PreparedPath>) {
        let preserve_path = PreparedExec::prepare_path_for(exec_program, preserve_env.child_view());
        let requested_path = requested_env
            .as_ref()
            .map(|env| PreparedExec::prepare_path_for(exec_program, env.child_view()));
        let home_path = home_env
            .as_ref()
            .map(|env| PreparedExec::prepare_path_for(exec_program, env.child_view()));
        let root_path = root_env
            .as_ref()
            .map(|env| PreparedExec::prepare_path_for(exec_program, env.child_view()));
        (preserve_path, requested_path, home_path, root_path)
    }

    /// Runs the parent-side fork phase of `job_run()` with frozen preparation owners still live.
    /// # Errors
    /// Socketpair and fork errors propagate after mask restoration; PTY allocation failure yields `Ok(None)`.
    fn spawn_prepared(
        command: &[u8],
        shell: &[u8],
        cwd: Option<&ExecString>,
        home_view: ChildPath<'_>,
        environment_candidates: JobEnvironmentCandidates<'_>,
        flags: JobFlags,
        size: Size,
    ) -> Result<Option<(Pid, OwnedFd)>> {
        let signal_state = ExecSignalState::block_all();
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::spawn_start(|| crate::process::SPAWN_JOB);
        let sockets = Self::socket_pair(flags, signal_state)?;
        let spawned = Self::fork_transport(
            signal_state,
            ChildPath::borrowed(cwd),
            home_view,
            environment_candidates,
            flags,
            size,
            sockets,
        );
        #[cfg(feature = "usdt-probes")]
        if let Err(error) = &spawned {
            let (JobSpawnFailure::Fork(error) | JobSpawnFailure::Pty(error)) = error;
            crate::runtime::trace::spawn_parent(|| {
                (
                    crate::process::SPAWN_JOB,
                    -1,
                    error
                        .raw_os_error()
                        .expect("job fork OS error"),
                )
            });
        }
        let cwd_log = match cwd {
            None => LogBytes::new(b""),
            Some(cwd) => LogBytes::new(cwd.as_bytes()),
        };
        crate::log_debug!(
            "job_run: cmd={}, cwd={}, shell={}",
            LogBytes::new(c_string_bytes(command)),
            cwd_log,
            LogBytes::new(shell)
        );
        let (process_id, descriptor) = match spawned {
            Ok(spawned) => spawned,
            Err(error) => {
                signal_state.restore_mask();
                return match error {
                    JobSpawnFailure::Fork(source) => Err(ProcessError::JobFork {
                        source,
                    }
                    .into()),
                    JobSpawnFailure::Pty(_source) => Ok(None),
                };
            }
        };
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::spawn_parent(|| (crate::process::SPAWN_JOB, process_id.as_raw(), 0));
        signal_state.restore_mask();
        Ok(Some((process_id, descriptor)))
    }

    /// Creates the non-PTY channel only after signals are blocked, preserving the fork-failure trace boundary.
    /// # Errors
    /// Restores the signal mask before propagating socketpair failure.
    fn socket_pair(flags: JobFlags, signal_state: ExecSignalState) -> Result<Option<(OwnedFd, OwnedFd)>> {
        Ok(if flags.contains(JobFlags::PTY) {
            None
        } else {
            match rustix::net::socketpair(AddressFamily::UNIX, SocketType::STREAM, SocketFlags::empty(), None)
                .map_err(io::Error::from)
            {
                Ok(pair) => Some(pair),
                Err(error) => {
                    #[cfg(feature = "usdt-probes")]
                    crate::runtime::trace::spawn_parent(|| {
                        (
                            crate::process::SPAWN_JOB,
                            -1,
                            error
                                .raw_os_error()
                                .expect("socketpair OS error"),
                        )
                    });
                    signal_state.restore_mask();
                    return Err(ProcessError::JobSocketPair {
                        source: error,
                    }
                    .into());
                }
            }
        })
    }

    /// Forks one socket or PTY child using only frozen bootstrap inputs; only the parent returns.
    /// # Errors
    /// Separates PTY allocation from fork failure so the parent retains its original error mapping.
    fn fork_transport(
        signal_state: ExecSignalState,
        cwd_view: ChildPath<'_>,
        home_view: ChildPath<'_>,
        environment_candidates: JobEnvironmentCandidates<'_>,
        flags: JobFlags,
        size: Size,
        sockets: Option<(OwnedFd, OwnedFd)>,
    ) -> std::result::Result<(Pid, OwnedFd), JobSpawnFailure> {
        // SAFETY: argv, envp, cwd and signal actions are frozen before fork. The
        // child branches immediately enter job_child_exec, which only performs
        // async-signal-safe calls and execs or _exits without allocation, locks or
        // Drop. The parent alone keeps the PTY master (the child installs the slave
        // as glibc's forkpty does); the socket owners stay live through fork and
        // each unused end closes once.
        unsafe {
            if let Some((parent, child)) = sockets {
                let spawn_data = JobSpawnData::prepare(
                    signal_state,
                    Some([parent.as_fd(), child.as_fd()]),
                    flags.contains(JobFlags::SHOWSTDERR),
                    cwd_view,
                    home_view,
                    environment_candidates,
                );
                return match nix::unistd::fork() {
                    Err(error) => Err(JobSpawnFailure::Fork(error.into())),
                    Ok(ForkResult::Child) => job_child_exec(&spawn_data),
                    Ok(ForkResult::Parent {
                        child: pid,
                    }) => {
                        drop(child);
                        Ok((pid, parent))
                    }
                };
            }
            let ws = Winsize {
                ws_col: size.width as u16,
                ws_row: size.height as u16,
                ws_xpixel: 0,
                ws_ypixel: 0,
            };
            let spawn_data = JobSpawnData::prepare(
                signal_state,
                None,
                flags.contains(JobFlags::SHOWSTDERR),
                cwd_view,
                home_view,
                environment_candidates,
            );
            let pty = open_pty(None, Some(ws)).map_err(|error| JobSpawnFailure::Pty(error.into()))?;
            match nix::unistd::fork() {
                Err(error) => Err(JobSpawnFailure::Fork(error.into())),
                Ok(ForkResult::Child) => {
                    if pty
                        .login()
                        .is_err()
                    {
                        _exit(1);
                    }
                    job_child_exec(&spawn_data)
                }
                // The parent's slave closes here; the child holds its own.
                Ok(ForkResult::Parent {
                    child,
                }) => {
                    let (master, slave) = pty.into_parts();
                    drop(slave);
                    Ok((child, master))
                }
            }
        }
    }

    /// Admits the parent endpoint and task before inserting the job owner, preserving cleanup on rejection.
    /// # Errors
    /// This phase currently maps all admission failures to `Ok(None)` after terminating the child.
    fn admit_job(
        jobs: &mut JobRegistry,
        resources: &mut IoResources,
        admission: JobAdmission<'_>,
        descriptor: OwnedFd,
        notifications: &mut JobNotifications,
        spawn: &mut Option<
            impl FnOnce(&mut IoResources, TaskMetadata, JobTransport) -> std::result::Result<(), TrackTaskError>,
        >,
    ) -> Result<Option<JobId>> {
        let process_id = admission.process_id;
        let flags = admission.flags;
        let command_text = BString::from(c_string_bytes(admission.command));
        let Some(id) = jobs.next_id() else {
            let _ = kill(process_id, Signal::SIGTERM);
            return Ok(None);
        };
        let Some((resource, source, transport, task_kind)) =
            Self::register_endpoint(resources, process_id, descriptor, flags)
        else {
            return Ok(None);
        };
        let (output, output_receiver) = job_output_channel();
        let (control, control_receiver) = watch::channel(JobControl::Running);
        let (data, events) = admission.routes;
        let producer = ResourceFlowProducer::new(source, data.clone());
        let transport = match transport {
            JobEndpointLease::Stream(lease) => JobTransport::stream(
                source,
                lease,
                output_receiver,
                events.clone(),
                control_receiver,
                flags.contains(JobFlags::KEEPWRITE),
                producer,
            ),
            JobEndpointLease::Pollable(lease) => JobTransport::pollable(
                source,
                lease,
                output_receiver,
                events.clone(),
                control_receiver,
                flags.contains(JobFlags::KEEPWRITE),
                producer,
            ),
        };
        let spawn = spawn
            .take()
            .expect("job admission invokes its spawn callback once");
        if spawn(resources, TaskMetadata::new(source, task_kind), transport).is_err() {
            let _ = resources.begin_quiesce(resource, QuiesceIntent::Close);
            let _ = resources.finish_quiesce(resource);
            let _ = kill(process_id, Signal::SIGTERM);
            return Ok(None);
        }
        let native_job = Box::new(Job::new(JobInit {
            id,
            owner: admission.owner,
            flags,
            command: command_text,
            pid: Some(process_id),
            notifications: std::mem::take(notifications),
            resource,
            source,
            output,
            control,
        }));
        let job_pointer = &*native_job as *const Job;
        crate::log_debug!("run job {job_pointer:p}: {}, pid {process_id}", LogBytes::new(native_job.command()));
        jobs.insert(native_job);
        Ok(Some(id))
    }

    /// Installs a nonblocking parent endpoint and takes its task lease before transport construction.
    /// Rejection releases the descriptor before SIGTERM where registration consumed it, as before.
    /// # Panics
    /// Panics if a newly registered endpoint has no epoch or cannot provide its matching task lease.
    fn register_endpoint(
        resources: &mut IoResources,
        process_id: Pid,
        descriptor: OwnedFd,
        flags: JobFlags,
    ) -> Option<(ResourceId, ResourceEpoch, JobEndpointLease, IoTaskKind)> {
        Some(if flags.contains(JobFlags::PTY) {
            // Upstream job_run: the PTY master must be nonblocking before
            // it is polled, same as the socketpair path below.
            if let Ok(mode) = fcntl_getfl(&descriptor) {
                let _ = fcntl_setfl(&descriptor, mode | OFlags::NONBLOCK);
            }
            let resource = match resources.try_register(UnregisteredResource::fd(descriptor)) {
                Ok(resource) => resource,
                Err(error) => {
                    drop(error.into_resource());
                    let _ = kill(process_id, Signal::SIGTERM);
                    return None;
                }
            };
            let source = resources
                .source(resource)
                .expect("new job PTY has no epoch");
            let lease = resources
                .try_lease_pollable(resource)
                .expect("new job PTY could not be leased");
            (resource, source, JobEndpointLease::Pollable(lease), IoTaskKind::Pollable)
        } else {
            let stream = StdUnixStream::from(descriptor);
            if stream
                .set_nonblocking(true)
                .is_err()
            {
                let _ = kill(process_id, Signal::SIGTERM);
                return None;
            }
            let stream = match UnixStream::from_std(stream) {
                Ok(stream) => stream,
                Err(_) => {
                    let _ = kill(process_id, Signal::SIGTERM);
                    return None;
                }
            };
            let resource = match resources.try_register(UnregisteredResource::stream(stream)) {
                Ok(resource) => resource,
                Err(error) => {
                    drop(error.into_resource());
                    let _ = kill(process_id, Signal::SIGTERM);
                    return None;
                }
            };
            let source = resources
                .source(resource)
                .expect("new job stream has no epoch");
            let lease = resources
                .try_lease_transport(resource)
                .expect("new job stream could not be leased");
            (resource, source, JobEndpointLease::Stream(lease), IoTaskKind::Transport)
        })
    }
}
/// Runs job child bootstrap: restore signals, select cwd, wire descriptors, then exec.
/// Called only in the just-forked child with live preparation owners; no allocation,
/// locks or unwinding are permitted. Failed cwd fallbacks or descriptor setup exit 1;
/// exec failure also exits 1 without running parent-owned destructors.
#[inline(never)]
#[allow(unsafe_code)]
fn job_child_exec(spawn: &JobSpawnData<'_>) -> ! {
    // Step 1: restore child signal policy before choosing the cwd-specific frozen environment.
    spawn
        .signal_state
        .reset_dispositions();
    spawn
        .signal_state
        .restore_mask();

    let environment = job_child_environment(spawn);
    // Step 2: wire standard descriptors and close inherited extras before executing the prepared command.
    // SAFETY: these inherited descriptors are valid until closed after dup2; their
    // owners never run Drop in the child. close and close_from are async-signal-safe.
    unsafe {
        if let Some([parent, child]) = spawn.sockets {
            let mut close_child = true;
            if dup2_stdin(child).is_err() {
                _exit(1);
            }
            close_child = close_child && child.as_raw_fd() != 0;
            if dup2_stdout(child).is_err() {
                _exit(1);
            }
            close_child = close_child && child.as_raw_fd() != 1;
            if spawn.show_stderr {
                if dup2_stderr(child).is_err() {
                    _exit(1);
                }
                close_child = close_child && child.as_raw_fd() != 2;
            } else {
                let Ok(null_fd) = open("/dev/null", OFlags::RDWR, Mode::empty()) else {
                    _exit(1);
                };
                if dup2_stderr(&null_fd).is_err() {
                    _exit(1);
                }
                if null_fd.as_raw_fd() != 2 {
                    drop(null_fd);
                } else {
                    std::mem::forget(null_fd);
                }
            }
            if close_child {
                rustix::io::close(child.as_raw_fd());
            }
            rustix::io::close(parent.as_raw_fd());
        }
        crate::platform::close_from(3);
    }
    // Step 3: a failed exec exits immediately, never unwinding through parent preparation owners.
    environment
        .exec
        .exec_in_child();
    _exit(1);
}

/// Port of `job_run()`'s child cwd fallback; selects only parent-prepared environment tables.
/// Called after fork: no allocation, locks, owner destruction or unwinding is allowed; failed fallbacks exit 1.
fn job_child_environment<'a>(spawn: &JobSpawnData<'a>) -> JobEnvironment<'a> {
    let mut environment = spawn
        .environments
        .preserve;
    if let Some(cwd) = spawn
        .cwd
        .value
    {
        if cwd
            .chdir()
            .is_ok()
        {
            environment = spawn
                .environments
                .requested;
        } else if let Some(home) = spawn
            .home
            .value
        {
            if home
                .chdir()
                .is_ok()
            {
                environment = spawn
                    .environments
                    .home;
            } else if chdir("/").is_ok() {
                environment = spawn
                    .environments
                    .root;
            } else {
                _exit(1);
            }
        } else if chdir("/").is_ok() {
            environment = spawn
                .environments
                .root;
        } else {
            _exit(1);
        }
    }
    environment
}

#[cfg(test)]
mod tests {
    mod job_transport {
        use std::os::unix::net::UnixStream as StdUnixStream;
        use std::process::{Command, Stdio};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;

        use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
        use rustix::net::sockopt::{set_socket_send_buffer_size, socket_send_buffer_size};
        use rustix::pipe::{PipeFlags, fcntl_setpipe_size, pipe, pipe_with};
        use tokio::net::UnixStream;
        use tokio::task::LocalSet;
        use tokio::time::timeout;

        use super::super::{
            IoTaskExit, JOB_OUTPUT_CAPACITY, JOB_OUTPUT_COALESCE_LIMIT, JobControl, JobDriverEvent,
            JobOutputSender, JobTransport, PendingWrite, READ_QUANTUM, ResourceFlowProducer,
            StreamTerminalCause, io, job_output_channel, read, watch, write,
        };
        use crate::platform::pty::open_pty;
        use crate::process::{JobEventReceiver, job_event_channel};
        use crate::runtime::build_current_thread;
        use crate::runtime::flow::{DataEntryReceiver, IoFailure, data_entry};
        use crate::runtime::{IoResources, UnregisteredResource};

        const CHILD_ENV: &str = "SOMA_WP7_JOB_TRANSPORT_CHILD";
        const TEST_TIMEOUT: Duration = Duration::from_secs(1);

        mod io_outcomes {
            use super::{
                IoFailure, JobDriverEvent, StdUnixStream, StreamTerminalCause, TEST_TIMEOUT,
                build_current_thread, io, pipe, stream_harness, timeout, write,
            };

            /// Given a closed pipe reader, when a write fails, then the terminal cause keeps its kind and OS code.
            #[test]
            fn broken_pipe_keeps_the_original_error() {
                // Given
                let (reader, writer) = pipe().expect("pipe");
                drop(reader);
                // When
                let error = write(&writer, b"tail")
                    .map_err(io::Error::from)
                    .unwrap_err();
                // Then
                assert_eq!(
                    StreamTerminalCause::from_error(&error),
                    StreamTerminalCause::Failed(IoFailure::from_parts(io::ErrorKind::BrokenPipe, Some(32)))
                );
            }

            /// Given binary socket output followed by close, when driven, then the tail arrives before one EOF.
            #[test]
            fn socket_tail_precedes_eof() {
                use std::io::Write;

                let runtime = build_current_thread().expect("job runtime");
                runtime.block_on(async {
                    // Given
                    let (stream, mut peer) = StdUnixStream::pair().expect("socket pair");
                    peer.write_all(b"tail\0\xff")
                        .expect("socket tail");
                    drop(peer);
                    let mut harness = stream_harness(stream);
                    // When
                    timeout(
                        TEST_TIMEOUT,
                        harness
                            .transport
                            .run(),
                    )
                    .await
                    .expect("socket EOF");
                    // Then
                    let mut bytes = Vec::new();
                    let mut terminals = 0;
                    while let Some(event) = harness
                        .events
                        .recv()
                        .await
                    {
                        match event {
                            JobDriverEvent::Output {
                                bytes: output,
                                ..
                            } => {
                                assert_eq!(terminals, 0, "output followed EOF");
                                bytes.extend_from_slice(&output);
                            }
                            JobDriverEvent::Terminal {
                                cause,
                                ..
                            } => {
                                terminals += 1;
                                assert_eq!(cause, StreamTerminalCause::Eof);
                                assert_eq!(bytes, b"tail\0\xff");
                            }
                            JobDriverEvent::WriteProgress {
                                ..
                            } => panic!("read-only job wrote output"),
                        }
                    }
                    assert_eq!(terminals, 1);
                });
            }
        }

        struct TransportHarness {
            transport: JobTransport,
            output: JobOutputSender,
            events: JobEventReceiver,
            control: watch::Sender<JobControl>,
            data: DataEntryReceiver,
        }

        fn run_isolated_child(test: &str) {
            let root = crate::test_support::repo_root();
            let executable = std::env::current_exe().expect("missing unit-test executable");
            let status = Command::new("/usr/bin/timeout")
                .args([
                    "--signal=TERM",
                    "--kill-after=1s",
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
                    CHILD_ENV,
                    "1",
                    "--chdir",
                ])
                .arg(root)
                .arg(executable)
                .args(["--exact", test, "--nocapture", "--test-threads=1"])
                .status()
                .expect("failed to launch isolated JobTransport child");
            assert!(status.success(), "isolated JobTransport child failed: {status}");
        }

        fn stream_harness(stream: StdUnixStream) -> TransportHarness {
            stream
                .set_nonblocking(true)
                .expect("failed to make JobTransport stream nonblocking");
            let stream = UnixStream::from_std(stream).expect("failed to create Tokio stream");
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::stream(stream))
                .expect("failed to register JobTransport stream");
            let source = resources
                .source(resource)
                .expect("stream lost its epoch");
            let lease = resources
                .try_lease_transport(resource)
                .expect("failed to lease JobTransport stream");
            let (output, output_receiver) = job_output_channel();
            let (events_sender, events) = job_event_channel();
            let (control, control_receiver) = watch::channel(JobControl::Running);
            let (data_sender, data) = data_entry();
            let transport = JobTransport::stream(
                source,
                lease,
                output_receiver,
                events_sender,
                control_receiver,
                true,
                ResourceFlowProducer::new(source, data_sender),
            );
            TransportHarness {
                transport,
                output,
                events,
                control,
                data,
            }
        }

        fn pollable_harness(writer: std::os::fd::OwnedFd) -> TransportHarness {
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::fd(writer))
                .expect("failed to register JobTransport pipe");
            let source = resources
                .source(resource)
                .expect("pipe lost its epoch");
            let lease = resources
                .try_lease_pollable(resource)
                .expect("failed to lease JobTransport pipe");
            let (output, output_receiver) = job_output_channel();
            let (events_sender, events) = job_event_channel();
            let (control, control_receiver) = watch::channel(JobControl::Running);
            let (data_sender, data) = data_entry();
            let transport = JobTransport::pollable(
                source,
                lease,
                output_receiver,
                events_sender,
                control_receiver,
                true,
                ResourceFlowProducer::new(source, data_sender),
            );
            TransportHarness {
                transport,
                output,
                events,
                control,
                data,
            }
        }

        async fn next_write_progress(data: &mut DataEntryReceiver) -> usize {
            timeout(TEST_TIMEOUT, async {
                let fact = std::future::poll_fn(|context| data.poll_recv(context))
                    .await
                    .expect("JobTransport data route closed");
                usize::try_from(
                    fact.physical_offset()
                        .get(),
                )
                .expect("test write offset")
            })
            .await
            .expect("JobTransport made no write progress")
        }

        async fn join_transport_while_draining(
            mut transport: tokio::task::JoinHandle<IoTaskExit>,
            events: &mut JobEventReceiver,
            data: &mut DataEntryReceiver,
        ) {
            timeout(TEST_TIMEOUT, async {
                let mut events_open = true;
                let mut data_open = true;
                loop {
                    tokio::select! {
                        result = &mut transport => {
                            result.expect("JobTransport task panicked");
                            return;
                        }
                        event = events.recv(), if events_open => {
                            events_open = event.is_some();
                        }
                        fact = std::future::poll_fn(|context| data.poll_recv(context)), if data_open => {
                            data_open = fact.is_some();
                        }
                    }
                }
            })
            .await
            .expect("JobTransport did not close");
        }

        #[test]
        fn job_transport_regressions_run_in_bwrap() {
            for test in [
                "process::job_launch::tests::job_transport::coalescing_discards_written_prefix_child",
                "process::job_launch::tests::job_transport::continuous_output_cannot_starve_writes_child",
                "process::job_launch::tests::job_transport::socket_backpressure_preserves_duplex_bytes_child",
                "process::job_launch::tests::job_transport::large_write_waits_for_a_free_pipe_slot_child",
                "process::job_launch::tests::job_transport::pty_tail_precedes_eio_and_join_child",
            ] {
                run_isolated_child(test);
            }
        }

        #[test]
        fn coalescing_discards_written_prefix_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            let runtime = build_current_thread().expect("failed to build JobTransport test runtime");
            let _entered = runtime.enter();
            let (stream, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
            let mut harness = stream_harness(stream);
            let mut written = PendingWrite::hold(b"written-pending".to_vec());
            written.advance(7);
            harness
                .transport
                .current_write = Some(written);

            harness
                .transport
                .append_output(b"-next".to_vec());

            assert_eq!(
                harness
                    .transport
                    .current_write
                    .as_ref()
                    .map(PendingWrite::remaining),
                Some(&b"-pending-next"[..]),
                "coalescing retained a prefix that was already written"
            );
        }

        #[test]
        fn continuous_output_cannot_starve_writes_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            let runtime = build_current_thread().expect("failed to build JobTransport test runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let (stream, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
                let mut harness = stream_harness(stream);
                for _ in 0..JOB_OUTPUT_CAPACITY {
                    harness
                        .output
                        .try_send(vec![b'x'])
                        .expect("failed to prefill output channel");
                }
                let producer_finished = Arc::new(AtomicBool::new(false));
                let finished = Arc::clone(&producer_finished);
                let output = harness
                    .output
                    .clone();
                let producer = tokio::task::spawn_local(async move {
                    for _ in 0..20_000 {
                        if output
                            .send(vec![b'x'])
                            .await
                            .is_err()
                        {
                            return;
                        }
                    }
                    finished.store(true, Ordering::Release);
                });
                let transport = tokio::task::spawn_local(
                    harness
                        .transport
                        .run(),
                );

                let written = next_write_progress(&mut harness.data).await;
                assert!(written > 0);
                assert!(
                    !producer_finished.load(Ordering::Acquire),
                    "continuous output was drained before the ready descriptor received a write turn"
                );

                harness
                    .control
                    .send(JobControl::Close)
                    .expect("failed to close JobTransport");
                join_transport_while_draining(transport, &mut harness.events, &mut harness.data).await;
                drop(harness.output);
                producer
                    .await
                    .expect("output producer panicked");
            }));
        }

        /// Run the task until the payload it holds is both nonzero and no longer
        /// changing, so an assertion sees a writer parked on backpressure rather
        /// than one caught mid-syscall.
        #[cfg(soma_internal_resource_probe)]
        async fn settle_held_payload(baseline: usize) -> usize {
            use crate::runtime::test_support::live_counts;

            let mut previous = usize::MAX;
            for _ in 0..256 {
                let held = live_counts().payload_bytes - baseline;
                if held != 0 && held == previous {
                    return held;
                }
                previous = held;
                for _ in 0..8 {
                    tokio::task::yield_now().await;
                }
            }
            panic!("the job write task never parked holding a chunk");
        }

        /// Output a job queued has left the job: a job owner only reports the input
        /// it has read back. So while the task is stuck writing the chunk out,
        /// nothing but the chunk itself can answer for those bytes.
        #[cfg(soma_internal_resource_probe)]
        #[test]
        fn a_blocked_job_write_stays_counted_until_the_task_is_closed() {
            use crate::runtime::test_support::live_counts;

            let runtime = build_current_thread().expect("failed to build JobTransport test runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let (stream, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
                set_socket_send_buffer_size(&stream, 4096)
                    .expect("failed to reduce JobTransport socket send capacity");
                let mut harness = stream_harness(stream);

                // One chunk, so the task holds exactly one buffer of a known size
                // rather than a coalesced mixture.
                let chunk = vec![b'j'; 512 * 1024];
                let length = chunk.len();
                assert_eq!(chunk.capacity(), length);
                harness
                    .output
                    .send(chunk)
                    .await
                    .expect("failed to queue the chunk");

                let baseline = live_counts();
                let transport = tokio::task::spawn_local(
                    harness
                        .transport
                        .run(),
                );
                let unwritten = timeout(Duration::from_secs(5), settle_held_payload(baseline.payload_bytes))
                    .await
                    .expect("the job write task did not park");
                assert!(
                    (1..length).contains(&unwritten),
                    "the task must hold the tail the descriptor refused: {unwritten}"
                );
                assert_eq!(
                    live_counts().payload_storage - baseline.payload_storage,
                    length,
                    "a partial write returns none of the allocation"
                );

                harness
                    .control
                    .send(JobControl::Close)
                    .expect("failed to close JobTransport");
                join_transport_while_draining(transport, &mut harness.events, &mut harness.data).await;
                assert_eq!(live_counts().payload_bytes, baseline.payload_bytes);
                assert_eq!(live_counts().payload_storage, baseline.payload_storage);
                assert_eq!(live_counts().imbalances, baseline.imbalances);
            }));
        }

        #[test]
        fn socket_backpressure_preserves_duplex_bytes_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            let runtime = build_current_thread().expect("failed to build JobTransport test runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let (stream, peer) = StdUnixStream::pair().expect("failed to create socket pair");
                set_socket_send_buffer_size(&stream, 4096)
                    .expect("failed to reduce JobTransport socket send capacity");
                let send_capacity =
                    socket_send_buffer_size(&stream).expect("failed to read JobTransport socket send capacity");
                peer.set_nonblocking(true)
                    .expect("failed to make socket peer nonblocking");
                let peer = UnixStream::from_std(peer).expect("failed to create Tokio socket peer");
                let mut harness = stream_harness(stream);

                let payload: Vec<u8> = (0..16 * JOB_OUTPUT_COALESCE_LIMIT)
                    .map(|index| ((index * 31 + index / 251) & 0xff) as u8)
                    .collect();
                assert!(
                    send_capacity < payload.len(),
                    "socket send capacity does not force backpressure: {send_capacity}"
                );
                for chunk in payload.chunks(JOB_OUTPUT_COALESCE_LIMIT) {
                    harness
                        .output
                        .send(chunk.to_vec())
                        .await
                        .expect("failed to queue socket payload");
                }
                let transport = tokio::task::spawn_local(
                    harness
                        .transport
                        .run(),
                );

                let mut write_progress = next_write_progress(&mut harness.data).await;
                let marker = b"reverse-while-blocked";
                timeout(TEST_TIMEOUT, async {
                    let mut cursor = 0;
                    while cursor != marker.len() {
                        peer.writable()
                            .await
                            .expect("socket peer lost write readiness");
                        match peer.try_write(&marker[cursor..]) {
                            Ok(written) => cursor += written,
                            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                            Err(error) => panic!("failed to write reverse marker: {error}"),
                        }
                    }
                })
                .await
                .expect("reverse marker write timed out");

                let mut reverse = Vec::new();
                timeout(TEST_TIMEOUT, async {
                    while reverse.len() < marker.len() {
                        tokio::select! {
                            event = harness.events.recv() => match event
                                .expect("JobTransport owner-event route closed")
                            {
                                JobDriverEvent::Output { bytes, .. } => {
                                    reverse.extend_from_slice(&bytes);
                                }
                                JobDriverEvent::WriteProgress { .. } => {}
                                JobDriverEvent::Terminal { cause, .. } => {
                                    panic!("JobTransport terminated during duplex progress: {cause:?}");
                                }
                            },
                            fact = std::future::poll_fn(|context| harness.data.poll_recv(context)) => {
                                let fact = fact.expect("JobTransport data route closed");
                            write_progress = usize::try_from(fact.physical_offset().get()).expect("test write offset");
                            }
                        }
                    }
                })
                .await
                .expect("outbound backpressure starved the reverse marker");
                assert_eq!(reverse, marker);
                assert!(
                    (1..payload.len()).contains(&write_progress),
                    "payload was not observably backpressured before peer drain: {write_progress}"
                );
                eprintln!(
                    "socket backpressure trace: send_capacity={send_capacity} pre_drain={write_progress} payload={}",
                    payload.len()
                );

                let mut received = Vec::with_capacity(payload.len());
                timeout(TEST_TIMEOUT, async {
                    let mut bytes = [0; READ_QUANTUM];
                    while received.len() < payload.len() || write_progress < payload.len() {
                        tokio::select! {
                            ready = peer.readable(), if received.len() < payload.len() => {
                                ready.expect("socket peer lost read readiness");
                                match peer.try_read(&mut bytes) {
                                    Ok(0) => panic!("socket payload ended before the expected bytes"),
                                    Ok(count) => received.extend_from_slice(&bytes[..count]),
                                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                                    Err(error) => panic!("failed to drain socket payload: {error}"),
                                }
                            }
                            event = harness.events.recv(), if write_progress < payload.len() => {
                                match event.expect("JobTransport owner-event route closed") {
                                    JobDriverEvent::WriteProgress { .. } => {}
                                    JobDriverEvent::Output { bytes, .. } => {
                                        panic!("unexpected extra reverse bytes: {bytes:?}");
                                    }
                                    JobDriverEvent::Terminal { cause, .. } => {
                                        panic!("JobTransport terminated while draining: {cause:?}");
                                    }
                                }
                            }
                            fact = std::future::poll_fn(|context| harness.data.poll_recv(context)) => {
                                let fact = fact.expect("JobTransport data route closed");
                            write_progress = usize::try_from(fact.physical_offset().get()).expect("test write offset");
                            }
                        }
                    }
                })
                .await
                .expect("socket payload did not drain");
                assert_eq!(write_progress, payload.len());
                assert_eq!(received, payload);
                let mut extra = [0];
                assert!(
                    matches!(peer.try_read(&mut extra), Err(error) if error.kind() == io::ErrorKind::WouldBlock),
                    "socket contained bytes beyond the exact payload"
                );

                harness
                    .control
                    .send(JobControl::Close)
                    .expect("failed to close JobTransport");
                join_transport_while_draining(transport, &mut harness.events, &mut harness.data).await;
            }));
        }

        #[test]
        fn large_write_waits_for_a_free_pipe_slot_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            let runtime = build_current_thread().expect("failed to build JobTransport test runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let (reader, writer) = pipe_with(PipeFlags::NONBLOCK).expect("failed to create pipe");
                assert_eq!(fcntl_setpipe_size(&writer, 4096).expect("failed to size pipe"), 4096);
                // One byte holds the pipe's only page: the kernel refuses a large
                // write and does not report the pipe writable until it is read.
                assert_eq!(write(&writer, b"x").expect("failed to occupy pipe"), 1);
                let mut harness = pollable_harness(writer);
                harness
                    .output
                    .send(vec![b'y'; 12_288])
                    .await
                    .expect("failed to queue large pipe write");
                let transport = tokio::task::spawn_local(
                    harness
                        .transport
                        .run(),
                );

                // Upstream's evbuffer write waits for the reader instead of
                // squeezing shrinking writes into the page's remaining room.
                tokio::time::sleep(Duration::from_millis(50)).await;
                let mut held = [0; 2];
                assert_eq!(
                    read(&reader, &mut held).expect("failed to read pipe output"),
                    1,
                    "the transport wrote into a pipe with no free slot"
                );
                assert_eq!(held[0], b'x');

                let written = next_write_progress(&mut harness.data).await;
                assert_eq!(written, 4096, "a freed slot takes one whole page");
                let mut actual = vec![0; written + 1];
                assert_eq!(read(&reader, &mut actual).expect("failed to read pipe output"), written);
                assert!(
                    actual[..written]
                        .iter()
                        .all(|byte| *byte == b'y')
                );

                harness
                    .control
                    .send(JobControl::Close)
                    .expect("failed to close JobTransport");
                timeout(TEST_TIMEOUT, transport)
                    .await
                    .expect("JobTransport did not close")
                    .expect("JobTransport task panicked");
                drop(reader);
            }));
        }

        #[test]
        fn pty_tail_precedes_eio_and_join_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            let runtime = build_current_thread().expect("failed to build JobTransport test runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let pty = open_pty(None, None).expect("failed to create JobTransport PTY");
                let (master, slave) = pty.into_parts();
                let flags = fcntl_getfl(&master).expect("failed to read PTY master flags");
                fcntl_setfl(&master, flags | OFlags::NONBLOCK).expect("failed to make PTY master nonblocking");

                let tail = b"\0soma-pty-tail:\x01\x7f\x80\xff";
                let mut child = Command::new("/usr/bin/printf")
                    .args(["%b", "\\000soma-pty-tail:\\001\\177\\200\\377"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::from(slave))
                    .stderr(Stdio::null())
                    .spawn()
                    .expect("failed to spawn private PTY writer");
                let mut harness = pollable_harness(master);
                let mut transport = tokio::task::spawn_local(
                    harness
                        .transport
                        .run(),
                );

                let mut output = Vec::new();
                let mut terminal_count = 0;
                let mut events_open = true;
                let mut data_open = true;
                let mut joined = false;
                timeout(TEST_TIMEOUT, async {
                    loop {
                        tokio::select! {
                            biased;
                            event = harness.events.recv(), if events_open => match event {
                                Some(JobDriverEvent::Output { bytes, .. }) => {
                                    assert_eq!(terminal_count, 0, "PTY output followed its terminal event");
                                    output.extend_from_slice(&bytes);
                                }
                                Some(JobDriverEvent::Terminal { cause, .. }) => {
                                    terminal_count += 1;
                                    assert_eq!(terminal_count, 1, "PTY published more than one terminal event");
                                    assert_eq!(cause, StreamTerminalCause::Eof);
                                    assert_eq!(output, tail, "PTY terminal event bypassed tail output");
                                }
                                Some(JobDriverEvent::WriteProgress { .. }) => {
                                    panic!("read-only PTY transport reported write progress");
                                }
                                None => events_open = false,
                            },
                            fact = std::future::poll_fn(|context| harness.data.poll_recv(context)), if data_open => {
                                data_open = fact.is_some();
                            }
                            result = &mut transport, if !joined => {
                                result.expect("JobTransport task panicked");
                                joined = true;
                                assert_eq!(
                                    terminal_count, 1,
                                    "JobTransport join bypassed PTY output and terminal owner events"
                                );
                            }
                        }
                        if joined && terminal_count == 1 {
                            break;
                        }
                    }
                })
                .await
                .expect("PTY tail and EIO did not complete");

                assert_eq!(output, tail);
                assert_eq!(terminal_count, 1);
                let status = child
                    .wait()
                    .expect("failed to wait for private PTY writer");
                assert!(status.success(), "private PTY writer failed: {status}");
                eprintln!(
                    "PTY EIO trace: output_bytes={} terminal_count={terminal_count} joined={joined}",
                    output.len()
                );
            }));
        }
    }

    mod job_spawn_data {
        use crate::process::test_support::private_child;

        #[test]
        fn job_spawn_contracts_run_in_private_processes() {
            for case in ["job-preparation", "job-raw-exec", "job-socket-stderr", "job-pty"] {
                let status = private_child(case);
                assert!(status.success(), "private {case} test failed: {status}");
            }
        }
    }

    use super::*;
    use crate::app::core::test_support::test_core;
    use crate::app::driver::{RoleDriver, run_role};
    use crate::process::ProcessIo;
    use crate::process::job_check_died;
    use crate::process::{JobDelivery, JobDrive, drive_job, finish_job_complete};
    use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;
    use tokio::sync::mpsc;

    mod launch {
        use super::*;
        use crate::process::test_support::environment_entries;

        /// C job.c:142–153,182–185 exports selected PWD before replacing or appending DEFAULTSHELL's SHELL.
        #[test]
        fn cwd_variants_apply_pwd_before_late_shell_without_mutating_the_snapshot() {
            for inherited_shell in [None, Some(b"inherited-\xff".as_slice())] {
                let mut environment = Environment::default();
                environment.set(b"Z_LAST", b"raw-\xfe", false);
                if let Some(shell) = inherited_shell {
                    environment.set(b"SHELL", shell, false);
                }
                let prepared = PreparedEnvironment::prepare(&environment);
                let before = environment_entries(prepared.child_view());
                let (requested_cwd, home_dir) = (ExecString::new(b"/requested"), ExecString::new(b"/home"));
                let (preserved, requested, home, root) = JobLaunch::environment_variants(
                    &prepared,
                    Some(&requested_cwd),
                    Some(&home_dir),
                    b"/bin/sh",
                    true,
                );

                let shell_and_last = if inherited_shell.is_some() {
                    [b"SHELL=/bin/sh".to_vec(), b"Z_LAST=raw-\xfe".to_vec()]
                } else {
                    [b"Z_LAST=raw-\xfe".to_vec(), b"SHELL=/bin/sh".to_vec()]
                };
                assert_eq!(environment_entries(preserved.child_view()), shell_and_last);
                for (variant, pwd) in
                    [(requested, b"PWD=/requested".as_slice()), (home, b"PWD=/home"), (root, b"PWD=/")]
                {
                    let mut expected = vec![pwd.to_vec()];
                    expected.extend_from_slice(&shell_and_last);
                    assert_eq!(
                        environment_entries(
                            variant
                                .unwrap()
                                .child_view()
                        ),
                        expected
                    );
                }

                let unchanged_shell =
                    prepare_job_environment_variant(&prepared, Some(b"/requested"), b"/bin/sh", false);
                let mut expected = vec![b"PWD=/requested".to_vec()];
                expected.extend_from_slice(&before);
                assert_eq!(environment_entries(unchanged_shell.child_view()), expected);
                assert_eq!(environment_entries(prepared.child_view()), before);
            }
        }

        /// Given a closing registry, launch admission rejects the request before borrowing snapshot state.
        #[test]
        fn closing_guard_precedes_snapshot_reads() {
            run_role(|| async {
                let owner = test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).expect("job driver startup");
                {
                    let mut io = driver.io_context();
                    crate::process::job_kill_all(
                        io.process_io()
                            .jobs_mut(),
                    );
                    let globals = core
                        .mux_borrow()
                        .globals();
                    let _environment = globals
                        .global_environment()
                        .borrow_mut();
                    let _options = globals
                        .global_session_options()
                        .borrow_mut();
                    let spec = JobSpec {
                        flags: JobFlags::DEFAULTSHELL,
                        cwd: Some(b"/"),
                        ..JobSpec::new(JobCommand::Shell(b"exit 0"))
                    };
                    assert!(
                        io.run_job(core.server_borrow(), spec, JobNotifications::default())
                            .is_err()
                    );
                }
                driver
                    .shutdown()
                    .await
                    .expect("job shutdown");
            })
            .expect("job runtime");
        }

        /// Given no optional reads, snapshot skips shell/home and applies overrides after child identity.
        #[test]
        fn snapshot_skips_optional_facts_and_applies_overrides_last() {
            run_role(|| async {
                let owner = test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).expect("job driver startup");
                {
                    let globals = core
                        .mux_borrow()
                        .globals();
                    globals
                        .global_environment()
                        .borrow_mut()
                        .set(b"TERM", b"inherited", false);
                    let _options = globals
                        .global_session_options()
                        .borrow_mut();
                    let mut overrides = Environment::default();
                    overrides.set(b"TMUX", b"override-\xff", false);
                    let spec = JobSpec {
                        environment: Some(&overrides),
                        ..JobSpec::new(JobCommand::Shell(b"exit 0"))
                    };
                    let facts = crate::server::job_launch::snapshot(core.server_borrow(), &spec);
                    assert!(
                        facts
                            .configured_shell
                            .is_none()
                    );
                    assert!(
                        facts
                            .home
                            .is_none()
                    );
                    assert_eq!(
                        facts
                            .environment
                            .find(b"TERM")
                            .unwrap()
                            .value(),
                        Some(BString::from(b"inherited"))
                    );
                    assert_eq!(
                        facts
                            .environment
                            .find(b"TMUX")
                            .unwrap()
                            .value(),
                        Some(BString::from(b"override-\xff"))
                    );
                    assert!(
                        facts
                            .environment
                            .find(b"TERM_PROGRAM")
                            .is_none()
                    );
                }
                driver
                    .shutdown()
                    .await
                    .expect("job shutdown");
            })
            .expect("job runtime");
        }

        /// Given session/global shell defaults and cwd, snapshot selects the owner and keeps unvalidated bytes.
        #[test]
        fn snapshot_selects_shell_owner_and_reads_home_only_for_cwd() {
            run_role(|| async {
                let owner = test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).expect("job driver startup");
                {
                    let mux = core.mux_borrow();
                    let globals = mux.globals();
                    let definition = crate::config::options::OptionDef::find(b"default-shell").unwrap();
                    globals
                        .global_session_options()
                        .borrow_mut()
                        .set_default(definition, None);
                    globals
                        .global_session_options()
                        .borrow_mut()
                        .set_string(b"default-shell", b"global-\xfe", false);
                    let session = crate::mux::test_support::register_session(core, 0, b"", 0);
                    mux.with_registry_mut(|registry| {
                        registry
                            .session_mut(session)
                            .unwrap()
                            .options_mut()
                            .set_string(b"default-shell", b"session-\xff", false);
                    });
                    let mut spec = JobSpec {
                        flags: JobFlags::DEFAULTSHELL,
                        ..JobSpec::new(JobCommand::Shell(b"exit 0"))
                    };
                    let global = crate::server::job_launch::snapshot(core.server_borrow(), &spec);
                    assert_eq!(global.configured_shell, Some(BString::from(b"global-\xfe")));
                    assert!(
                        global
                            .home
                            .is_none()
                    );
                    spec.session = Some(session);
                    spec.cwd = Some(b"/");
                    let local = crate::server::job_launch::snapshot(core.server_borrow(), &spec);
                    assert_eq!(local.configured_shell, Some(BString::from(b"session-\xff")));
                    assert_eq!(
                        local.home,
                        core.client_borrow()
                            .home()
                            .get()
                    );
                }
                driver
                    .shutdown()
                    .await
                    .expect("job shutdown");
            })
            .expect("job runtime");
        }

        /// Given a missing executable, when a job completes, then its exec diagnostic and status remain unchanged.
        #[test]
        fn missing_executable_reports_the_shell_diagnostic() {
            // Given / When
            let results = outputs([Inputs {
                command: b"exec /soma-no-such-executable",
                flags: JobFlags::SHOWSTDERR,
                ..Inputs::default()
            }]);
            // Then
            let (output, status, callbacks) = &results[0];
            assert!(output.ends_with(b"exec: /soma-no-such-executable: not found\n"), "diagnostic: {output:?}");
            assert_eq!(*status, 127 << 8);
            assert_eq!(&callbacks[callbacks.len() - 2..], ["complete", "release"]);
        }

        /// Given a real shell child, when it completes, then output exposes its pid and completion keeps its status.
        #[test]
        fn child_identity_is_observable_in_output_with_its_exit_status() {
            // Given / When
            let results = outputs([Inputs {
                command: b"printf '%s' \"$$\"; exit 7",
                ..Inputs::default()
            }]);

            // Then
            let (output, status, callbacks) = &results[0];
            let pid: i32 = std::str::from_utf8(output)
                .unwrap()
                .parse()
                .unwrap();
            assert!(pid > 0, "child pid must be positive: {pid}");
            assert_eq!(*status, 7 << 8);
            assert_eq!(&callbacks[callbacks.len() - 2..], ["complete", "release"]);
        }

        /// Parent-prepared inputs for a socket job, without a legacy pointer boundary.
        #[derive(Default)]
        struct Inputs<'a> {
            command: &'a [u8],
            cwd: Option<&'a [u8]>,
            home: Option<BString>,
            shell: Option<BString>,
            environment: Environment,
            flags: JobFlags,
            close_on_complete: bool,
        }

        /// Runs the real transport and child, recording callbacks after all output is drained.
        fn outputs<'a>(inputs: impl IntoIterator<Item = Inputs<'a>>) -> Vec<(Vec<u8>, i32, Vec<&'static str>)> {
            run_role(|| async move {
                let owner = test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).expect("job driver startup");
                let mut results = Vec::new();
                for inputs in inputs {
                    let observed = Rc::new(RefCell::new((Vec::new(), 0, Vec::new())));
                    let updated = Rc::clone(&observed);
                    let completed = Rc::clone(&observed);
                    let close_on_complete = inputs.close_on_complete;
                    let facts = JobLaunchFacts::new(inputs.environment, inputs.shell, inputs.home);
                    let input = JobLaunch::new(
                        JobCommand::Shell(inputs.command),
                        inputs.cwd,
                        facts,
                        inputs.flags,
                        Size {
                            width: 80,
                            height: 24,
                        },
                    );
                    let mut io = driver.io_context();
                    let permit = admit_launch(
                        io.process_io()
                            .jobs(),
                        JobOwner::Detached,
                    )
                    .expect("job admission");
                    let update = move |job, io: &mut ProcessIo<'_>| {
                        let bytes = io
                            .jobs_mut()
                            .take_output(job)
                            .expect("updating job exists");
                        let mut observed = updated.borrow_mut();
                        observed
                            .0
                            .extend_from_slice(&bytes);
                        observed
                            .2
                            .push("update");
                    };
                    let complete = move |job, io: &mut ProcessIo<'_>| {
                        let bytes = io
                            .jobs_mut()
                            .take_output(job)
                            .expect("completing job exists");
                        let mut observed = completed.borrow_mut();
                        observed
                            .0
                            .extend_from_slice(&bytes);
                        observed.1 = io
                            .jobs()
                            .status(job)
                            .expect("completion status");
                        observed
                            .2
                            .push("complete");
                        drop(observed);
                        if close_on_complete {
                            io.jobs_mut()
                                .close(job);
                            let result = io
                                .jobs_mut()
                                .write(job, b"late-\xff");
                            let Err(mpsc::error::TrySendError::Closed(bytes)) = result else {
                                panic!("closing job did not reject input as closed: {result:?}");
                            };
                            assert_eq!(bytes, b"late-\xff");
                        }
                    };
                    let job = io
                        .process_io()
                        .launch_job(permit, input, JobNotifications::OUTPUT)
                        .expect("job startup");
                    let mut io = driver.io_context();
                    let (jobs, resources) = io
                        .process_io()
                        .jobs_and_resources();
                    let ids = jobs.ids();
                    let position = ids
                        .iter()
                        .position(|id| *id == job)
                        .expect("launched job");
                    let mut summaries = Vec::new();
                    crate::process::job_print_summary(jobs, resources, 0, |line| {
                        summaries.push(line.to_vec());
                    });
                    let pid_field = summaries[position]
                        .rsplit(|byte| *byte == b',')
                        .nth(1)
                        .unwrap();
                    let pid = pid_field
                        .strip_prefix(b" pid=")
                        .expect("child pid field");
                    let pid = std::str::from_utf8(pid).unwrap();
                    let pid = Pid::from_raw(
                        pid.parse()
                            .expect("child pid"),
                    );
                    let mut reaped = false;
                    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
                    loop {
                        driver
                            .dispatch_signal_turn(|_, _| {})
                            .expect("signal dispatch");
                        if !reaped {
                            let status = match waitpid(pid, Some(WaitPidFlag::WNOHANG)).expect("child wait") {
                                WaitStatus::Exited(_, code) => Some(code << 8),
                                WaitStatus::Signaled(_, signal, _) => Some(signal as i32),
                                _ => None,
                            };
                            if let Some(status) = status {
                                job_check_died(
                                    driver
                                        .io_context()
                                        .process_io()
                                        .jobs_mut(),
                                    pid.as_raw(),
                                    status,
                                );
                                reaped = true;
                            }
                        }
                        driver
                            .dispatch_io_turn()
                            .expect("I/O dispatch");
                        driver.dispatch_job_turn(|io, event| {
                            if let Some(delivery) = io
                                .jobs_mut()
                                .prepare_event(event)
                            {
                                let JobDelivery::Update {
                                    job,
                                    ..
                                } = delivery
                                else {
                                    panic!("output delivery")
                                };
                                update(job, io);
                                io.jobs_mut()
                                    .finish_update(delivery);
                            }
                        });
                        let mut io = driver.io_context();
                        let (jobs, resources) = io
                            .process_io()
                            .jobs_and_resources();
                        if let Some(step) = drive_job(jobs, resources, job) {
                            let released = match step {
                                JobDrive::Complete(delivery) => {
                                    complete(job, io.process_io());
                                    let (jobs, resources) = io
                                        .process_io()
                                        .jobs_and_resources();
                                    finish_job_complete(jobs, resources, delivery)
                                }
                                JobDrive::Released(released) => Some(released),
                            };
                            if let Some(released) = released {
                                crate::command::jobs::release(core.command_borrow(), released);
                            }
                        }
                        let jobs = io
                            .process_io()
                            .jobs();
                        if !jobs
                            .ids()
                            .contains(&job)
                        {
                            observed
                                .borrow_mut()
                                .2
                                .push("release");
                            break;
                        }
                        tokio::time::timeout_at(deadline, driver.wait_for_progress())
                            .await
                            .expect("job deadline")
                            .expect("job progress");
                    }
                    drop(update);
                    drop(complete);
                    results.push(
                        Rc::try_unwrap(observed)
                            .expect("callbacks released")
                            .into_inner(),
                    );
                }
                driver
                    .shutdown()
                    .await
                    .expect("job shutdown");
                results
            })
            .expect("job runtime")
        }

        /// Given socket and PTY jobs, when launched, then all standard descriptors retain their transport policy.
        #[test]
        fn standard_descriptors_follow_the_selected_transport() {
            // Given
            let command = b"if [ -t 0 ] && [ -t 1 ] && [ -t 2 ]; then printf pty; \
                else printf socket; fi; printf stderr >&2";
            let inputs = [JobFlags::empty(), JobFlags::SHOWSTDERR, JobFlags::PTY].map(|flags| Inputs {
                command,
                flags,
                ..Inputs::default()
            });
            // When
            let results = outputs(inputs);
            // Then
            for ((bytes, status, _), expected) in results
                .into_iter()
                .zip([b"socket".as_slice(), b"socketstderr", b"ptystderr"])
            {
                assert_eq!(bytes, expected, "standard descriptor routing");
                assert_eq!(status, 0, "transport child status");
            }
        }

        /// Given quoted raw command bytes, when exec runs, then arguments are literal and preserve non-UTF-8 bytes.
        #[test]
        fn argv_preserves_literal_bytes() {
            // Given
            let inputs = Inputs {
                command: b"exec /bin/sh -c 'printf \"%s\" \"$1\"' sh \"literal-'\\$\xff\"",
                ..Inputs::default()
            };
            // When
            let (bytes, status, _) = outputs([inputs]).remove(0);
            // Then
            assert_eq!(bytes, b"literal-'$\xff");
            assert_eq!(status, 0);
        }

        /// Given a shell command and environment, when it exits, then output precedes completion and release.
        #[test]
        fn output_and_exit_precede_release() {
            // Given
            let mut environment = Environment::default();
            environment.set(b"JOB_VALUE", b"value-\xff", false);
            let inputs = Inputs {
                command: b"printf '%s' \"$JOB_VALUE\"; printf stderr >&2; exit 7",
                environment,
                flags: JobFlags::SHOWSTDERR,
                ..Inputs::default()
            };
            // When
            let (bytes, status, events) = outputs([inputs]).remove(0);
            // Then
            assert_eq!(bytes, b"value-\xffstderr");
            assert_eq!(status, 7 << 8);
            assert_eq!(&events[events.len() - 2..], ["complete", "release"]);
            assert!(
                events[..events.len() - 2]
                    .iter()
                    .all(|event| *event == "update"),
                "{events:?}"
            );
        }

        /// Given a completed job, when its callback closes it, then output and status precede its single release.
        #[test]
        fn completion_can_close_the_job_before_release() {
            // Given
            let inputs = Inputs {
                command: b"printf '\\377tail'; exit 9",
                close_on_complete: true,
                ..Inputs::default()
            };

            // When
            let (bytes, status, events) = outputs([inputs]).remove(0);

            // Then
            assert_eq!(bytes, b"\xfftail");
            assert_eq!(status, 9 << 8);
            assert_eq!(&events[events.len() - 2..], ["complete", "release"]);
            assert_eq!(
                events
                    .iter()
                    .filter(|event| **event == "release")
                    .count(),
                1,
                "{events:?}"
            );
        }

        /// Given requested, missing and absent cwd, when launched, then PWD follows the selected directory only.
        #[test]
        fn cwd_selection_updates_pwd_only_when_requested() {
            // Given
            let cases = [
                (Some(b"/".as_slice()), None, b"/\n".as_slice()),
                (
                    Some(b"/definitely-missing-job-run-cwd".as_slice()),
                    Some(BString::from("/")),
                    b"/\n".as_slice(),
                ),
                (Some(b"/definitely-missing-job-run-cwd".as_slice()), None, b"/\n".as_slice()),
                (None, None, b"inherited\n".as_slice()),
            ];
            let inputs = cases
                .iter()
                .map(|(cwd, home, _)| {
                    let mut environment = Environment::default();
                    environment.set(b"PWD", b"inherited", false);
                    Inputs {
                        // Use a shell-command receiver that does not rewrite PWD on startup.
                        command: b"import os; os.write(1, os.environb[b'PWD'] + b'\\n')",
                        shell: Some(BString::from(b"/usr/bin/python3")),
                        flags: JobFlags::DEFAULTSHELL,
                        cwd: *cwd,
                        home: home.clone(),
                        environment,
                        ..Inputs::default()
                    }
                });
            // When
            let results = outputs(inputs);
            // Then
            for ((cwd, _, expected), (bytes, status, _)) in cases
                .into_iter()
                .zip(results)
            {
                assert_eq!(bytes, expected, "cwd={cwd:?}");
                assert_eq!(status, 0, "cwd={cwd:?}");
            }
        }

        /// Given a configured shell, when default-shell is used, then invalid shells fall back to /bin/sh.
        #[test]
        fn configured_shell_is_exported_after_validation() {
            // Given
            let shells = [b"/bin/sh".as_slice(), b"/definitely-missing-job-run-shell"];
            let inputs = shells
                .iter()
                .map(|shell| Inputs {
                    command: b"printf '%s' \"$SHELL\"",
                    shell: Some(BString::from(*shell)),
                    flags: JobFlags::DEFAULTSHELL,
                    ..Inputs::default()
                });
            // When
            let results = outputs(inputs);
            // Then
            for (shell, (bytes, status, _)) in shells
                .into_iter()
                .zip(results)
            {
                assert_eq!(bytes, b"/bin/sh", "shell={shell:?}");
                assert_eq!(status, 0, "shell={shell:?}");
            }
        }
    }
}
