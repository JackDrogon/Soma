use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::{io, mem};

use bstr::BString;
use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use rustix::io::{read, write};
use rustix::net::Shutdown;
use rustix::termios::Winsize;
use rustix::{io as rustix_io, net};
use soma_child::child_signal;
use soma_child::child_signal::ChildSignal;
use soma_child::shell_spawn::{ShellCommand, ShellStdio, spawn_shell};
use soma_id::identity::JobId;
use soma_log::log_bytes::LogBytes;
use soma_runtime::channel;
use soma_runtime::flow::core_flow_state::IoTaskExit;
use soma_runtime::flow::data_entry_sender::DataEntrySender;
use soma_runtime::flow::pending_write::PendingWrite;
use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
use soma_runtime::flow::transit_bytes::TransitBytes;
use soma_runtime::flow::write_protocol::{IoFailure, ResourceEpoch, TerminalCause};
use soma_runtime::identity::ResourceId;
use soma_runtime::io_resources::io_resources::{
    IoResources, IoTaskKind, PollableTaskResource, TaskMetadata, TrackTaskError, TransportTaskResource,
    UnregisteredResource,
};
use soma_runtime::io_resources::lifecycle::QuiesceIntent;
use soma_runtime::io_terminal::{READ_QUANTUM, StreamTerminalCause};
#[cfg(feature = "usdt-probes")]
use soma_runtime::trace;
use tokio::io::Interest;
use tokio::net::UnixStream;
use tokio::sync::{mpsc, watch};

use super::job::{Job, JobFlags, JobInit, JobNotifications};
use super::job_registry::JobRegistry;
use super::job_transport::{JobControl, JobOutputSender};
use crate::job_transport::{JobDriverEvent, JobEventSender};

/// Keeps the registered stream or PTY resource alive until its transport takes ownership.
/// A stream uses the Tokio transport lease; a PTY uses a pollable descriptor lease.
enum JobEndpointLease {
    Stream(TransportTaskResource),
    Pollable(PollableTaskResource),
}

/// Single-use admission while the registry is open, holding no job ID or resource.
/// The caller collects launch facts and launches synchronously in the same role turn.
pub struct JobLaunchPermit(());

/// Rejects launches once shutdown sealed the registry, before the caller reads environment or options.
/// Dropping an unused permit has no side effects.
pub fn admit_launch(jobs: &JobRegistry) -> Option<JobLaunchPermit> {
    (!jobs.closing()).then_some(JobLaunchPermit(()))
}

/// Consumes admission and launch data; `None` covers every startup failure, while exec failure stays
/// asynchronous in the child.
pub(crate) fn launch(
    jobs: &mut JobRegistry,
    resources: &mut IoResources,
    _permit: JobLaunchPermit,
    input: JobLaunch<'_>,
    notifications: JobNotifications,
    routes: (&DataEntrySender, &JobEventSender),
    spawn: impl FnOnce(&mut IoResources, TaskMetadata, JobTransport) -> Result<(), TrackTaskError>,
) -> Option<JobId> {
    input.start(jobs, resources, notifications, routes, spawn)
}

/// tmux `job_run()` inputs other than callbacks: the shell command, the job's policies and a PTY size.
/// Every borrow stays with the caller; the registered job keeps only its command text.
pub struct JobLaunch<'a> {
    /// What the child runs, already resolved by the caller.
    pub shell: ShellCommand<'a>,
    /// Transport, shutdown-wait and stream policies.
    pub flags: JobFlags,
    /// Terminal size for a `PTY` job; ignored for socket-based jobs.
    pub size: Winsize,
}

const JOB_OUTPUT_CAPACITY: usize = 32;
const JOB_OUTPUT_COALESCE_LIMIT: usize = READ_QUANTUM;

/// Transport-owned receiving end of the job's outbound byte queue.
type JobOutputReceiver = channel::receiver::Receiver<Vec<u8>>;

/// Creates a job's outbound route, bounded by message count rather than total payload bytes.
fn job_output_channel() -> (JobOutputSender, JobOutputReceiver) {
    channel::sender::bounded(JOB_OUTPUT_CAPACITY)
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
    OutputPermit(Result<channel::owned_permit::OwnedPermit<JobDriverEvent>, mpsc::error::SendError<()>>),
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
            trace::poll_transport(source, self.drive()).await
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
    async fn prepare_write_turn(&mut self) -> Result<bool, StreamTerminalCause> {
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
            Err(error) if error.raw_os_error() == Some(rustix_io::Errno::IO.raw_os_error()) => {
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
            JobEndpoint::Stream(resource) => net::shutdown(
                resource
                    .stream()
                    .expect("job stream task lost stream"),
                Shutdown::Write,
            ),
            JobEndpoint::Pollable(resource) => net::shutdown(resource.as_fd(), Shutdown::Write),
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

/// Read-only parent admission facts from one completed `job_run()` fork.
/// Routes borrow the role's existing senders; descriptor and callback ownership stay explicit arguments.
struct JobAdmission<'a> {
    command: &'a [u8],
    process_id: u32,
    flags: JobFlags,
    routes: (&'a DataEntrySender, &'a JobEventSender),
}

impl JobLaunch<'_> {
    /// Forks and registers the parent side of tmux's `job_run()`; only the parent registers I/O.
    /// Socket-pair, fork, PTY and post-fork setup failures all yield `None`, terminating the child when needed;
    /// exec failure remains asynchronous in the child.
    /// # Panics
    /// Panics if a newly admitted resource cannot provide its epoch or matching lease, or a job ID overflows.
    fn start(
        self,
        jobs: &mut JobRegistry,
        resources: &mut IoResources,
        mut notifications: JobNotifications,
        routes: (&DataEntrySender, &JobEventSender),
        spawn: impl FnOnce(&mut IoResources, TaskMetadata, JobTransport) -> Result<(), TrackTaskError>,
    ) -> Option<JobId> {
        let mut spawn = Some(spawn);
        // Step 1: the job flags choose how the child's streams reach the parent.
        let Self {
            shell,
            flags,
            size,
        } = self;
        let stdio = if flags.contains(JobFlags::PTY) {
            ShellStdio::Pty(size)
        } else {
            ShellStdio::Socket {
                show_stderr: flags.contains(JobFlags::SHOWSTDERR),
            }
        };
        // Step 2: start the child; every parent exit restores the original signal mask.
        let Ok(Some((process_id, descriptor))) = spawn_shell(&shell, stdio) else {
            return None;
        };
        // Step 3: admit the resource and transport before publishing the job to its registry.
        Self::admit_job(
            jobs,
            resources,
            JobAdmission {
                command: shell.command_text(),
                process_id,
                flags,
                routes,
            },
            descriptor,
            &mut notifications,
            &mut spawn,
        )
    }

    /// Admits the parent endpoint and task before inserting the job, preserving cleanup on rejection.
    /// Every admission failure yields `None` after terminating the child.
    fn admit_job(
        jobs: &mut JobRegistry,
        resources: &mut IoResources,
        admission: JobAdmission<'_>,
        descriptor: OwnedFd,
        notifications: &mut JobNotifications,
        spawn: &mut Option<
            impl FnOnce(&mut IoResources, TaskMetadata, JobTransport) -> Result<(), TrackTaskError>,
        >,
    ) -> Option<JobId> {
        let process_id = admission.process_id;
        let flags = admission.flags;
        let command_text = BString::from(admission.command);
        let Some(id) = jobs.next_id() else {
            let _ = child_signal::signal_child(process_id, ChildSignal::Terminate);
            return None;
        };
        let (resource, source, transport, task_kind) =
            Self::register_endpoint(resources, process_id, descriptor, flags)?;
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
            let _ = child_signal::signal_child(process_id, ChildSignal::Terminate);
            return None;
        }
        let native_job = Box::new(Job::new(JobInit {
            id,
            flags,
            command: command_text,
            pid: Some(process_id),
            notifications: mem::take(notifications),
            resource,
            source,
            output,
            control,
        }));
        let job_pointer = &*native_job as *const Job;
        soma_log::log_debug!(
            "run job {job_pointer:p}: {}, pid {process_id}",
            LogBytes::new(native_job.command())
        );
        jobs.insert(native_job);
        Some(id)
    }

    /// Installs a nonblocking parent endpoint and takes its task lease before transport construction.
    /// Rejection releases the descriptor before SIGTERM where registration consumed it, as before.
    /// # Panics
    /// Panics if a newly registered endpoint has no epoch or cannot provide its matching task lease.
    fn register_endpoint(
        resources: &mut IoResources,
        process_id: u32,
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
                    let _ = child_signal::signal_child(process_id, ChildSignal::Terminate);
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
                let _ = child_signal::signal_child(process_id, ChildSignal::Terminate);
                return None;
            }
            let stream = match UnixStream::from_std(stream) {
                Ok(stream) => stream,
                Err(_) => {
                    let _ = child_signal::signal_child(process_id, ChildSignal::Terminate);
                    return None;
                }
            };
            let resource = match resources.try_register(UnregisteredResource::stream(stream)) {
                Ok(resource) => resource,
                Err(error) => {
                    drop(error.into_resource());
                    let _ = child_signal::signal_child(process_id, ChildSignal::Terminate);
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

#[cfg(test)]
mod tests {
    mod job_transport {
        use std::future;
        use std::os::fd;
        use std::os::unix::net::UnixStream as StdUnixStream;
        use std::process::{Command, Stdio};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;

        use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
        use rustix::net::sockopt::{set_socket_send_buffer_size, socket_send_buffer_size};
        use rustix::pipe::{PipeFlags, fcntl_setpipe_size, pipe, pipe_with};
        use soma_platform::pty::open_pty;
        use soma_runtime::flow::data_entry_receiver::{DataEntryReceiver, data_entry};
        use soma_runtime::flow::write_protocol::IoFailure;
        use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
        use soma_runtime::runtime_startup::build_current_thread;
        use tokio::net::UnixStream;
        use tokio::task;
        use tokio::task::LocalSet;
        use tokio::time::timeout;

        use super::super::{
            IoTaskExit, JOB_OUTPUT_CAPACITY, JOB_OUTPUT_COALESCE_LIMIT, JobControl, JobDriverEvent,
            JobOutputSender, JobTransport, PendingWrite, READ_QUANTUM, ResourceFlowProducer,
            StreamTerminalCause, io, job_output_channel, read, watch, write,
        };
        use crate::job_transport::{JobEventReceiver, job_event_channel};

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

        fn pollable_harness(writer: fd::OwnedFd) -> TransportHarness {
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
                let fact = future::poll_fn(|context| data.poll_recv(context))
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
            mut transport: task::JoinHandle<IoTaskExit>,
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
                        fact = future::poll_fn(|context| data.poll_recv(context)), if data_open => {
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
            use soma_test_harness::child_test;
            for test in [
                "job_launch::tests::job_transport::coalescing_discards_written_prefix_child",
                "job_launch::tests::job_transport::continuous_output_cannot_starve_writes_child",
                "job_launch::tests::job_transport::socket_backpressure_preserves_duplex_bytes_child",
                "job_launch::tests::job_transport::large_write_waits_for_a_free_pipe_slot_child",
                "job_launch::tests::job_transport::pty_tail_precedes_eio_and_join_child",
            ] {
                child_test::run_isolated_child(CHILD_ENV, test);
            }
        }

        #[test]
        fn coalescing_discards_written_prefix_child() {
            use std::env;
            if env::var_os(CHILD_ENV).is_none() {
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
            use std::env;

            use tokio::task;
            if env::var_os(CHILD_ENV).is_none() {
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
                let producer = task::spawn_local(async move {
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
                let transport = task::spawn_local(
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
            use soma_runtime::witness::ledger::live_counts;

            let mut previous = usize::MAX;
            for _ in 0..256 {
                let held = live_counts().payload_bytes - baseline;
                if held != 0 && held == previous {
                    return held;
                }
                previous = held;
                for _ in 0..8 {
                    task::yield_now().await;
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
            use soma_runtime::witness::ledger::live_counts;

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
                let transport = task::spawn_local(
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
            use std::{env, future};

            use tokio::task;
            if env::var_os(CHILD_ENV).is_none() {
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
                let transport = task::spawn_local(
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
                            fact = future::poll_fn(|context| harness.data.poll_recv(context)) => {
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
                            fact = future::poll_fn(|context| harness.data.poll_recv(context)) => {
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
            use std::env;

            use tokio::{task, time};
            if env::var_os(CHILD_ENV).is_none() {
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
                let transport = task::spawn_local(
                    harness
                        .transport
                        .run(),
                );

                // Upstream's evbuffer write waits for the reader instead of
                // squeezing shrinking writes into the page's remaining room.
                time::sleep(Duration::from_millis(50)).await;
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
            use std::{env, future};

            use tokio::task;
            if env::var_os(CHILD_ENV).is_none() {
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
                let mut transport = task::spawn_local(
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
                            fact = future::poll_fn(|context| harness.data.poll_recv(context)), if data_open => {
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
        use std::env;

        use rustix::termios::Winsize;
        use soma_child::shell_spawn::ShellCommand;
        use soma_child::wait_status::reap_child;
        use soma_environ::environment::Environment;
        use soma_id::identity::JobId;
        use soma_test_harness::allocator::ForkAllocatorTrapGuard;
        use soma_test_harness::fork::CHILD_DEADLINE;
        use soma_test_harness::local_runtime::run_local;
        use tokio::time;

        use crate::job::{JobDrive, JobFlags, JobNotifications};
        use crate::job_launch::{JobLaunch, admit_launch};
        use crate::job_registry::{drive_job, finish_job_complete, job_check_died};
        use crate::test_fixtures::local::{JobFixture, private_child};

        const TEST_JOB_SIZE: Winsize = Winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };

        #[test]
        fn job_spawn_contracts_run_in_private_processes() {
            for case in ["job-socket-stderr", "job-pty"] {
                let status = private_child(case);
                assert!(status.success(), "private {case} test failed: {status}");
            }
        }

        #[test]
        fn job_spawn_contract_child() {
            let Some(case) = env::var_os("SOMA_JOB_SPAWN_CASE") else {
                return;
            };
            match case
                .to_str()
                .expect("spawn case name is not UTF-8")
            {
                "job-socket-stderr" => job_socket_stderr_contract(),
                "job-pty" => job_pty_contract(),
                unknown => panic!("unknown spawn case: {unknown}"),
            }
        }

        fn launch_command_job(fixture: &mut JobFixture, command: &[u8], flags: JobFlags) -> JobId {
            let mut io = fixture.io();
            let permit = admit_launch(io.jobs()).expect("command job admission");
            let environment = Environment::default();
            let launch = JobLaunch {
                shell: ShellCommand {
                    command,
                    shell: b"/bin/sh",
                    cwd: None,
                    home: None,
                    environment: &environment,
                    set_shell: false,
                },
                flags,
                size: TEST_JOB_SIZE,
            };
            io.launch_job(permit, launch, JobNotifications::COMPLETE)
                .expect("command job startup failed")
        }

        async fn run_command_job(
            fixture: &mut JobFixture,
            command: &[u8],
            flags: JobFlags,
            input: Option<&[u8]>,
        ) -> (Vec<u8>, i32) {
            let job = launch_command_job(fixture, command, flags);
            if let Some(input) = input {
                fixture
                    .io()
                    .jobs_mut()
                    .write(job, input)
                    .expect("command job input was not accepted");
            }
            completed_job_output(fixture, job).await
        }

        async fn completed_job_output(fixture: &mut JobFixture, job: JobId) -> (Vec<u8>, i32) {
            let mut reaped = false;
            time::timeout(CHILD_DEADLINE, async {
                loop {
                    // The private child process runs this one job, so any reaped child is its child.
                    if !reaped && let Some((pid, status)) = reap_child().expect("job child wait") {
                        assert!(status.has_ended(), "unexpected job child status: {status:?}");
                        job_check_died(
                            fixture
                                .io()
                                .jobs_mut(),
                            pid,
                            status,
                        );
                        reaped = true;
                    }
                    dispatch_job_test_turn(fixture);
                    let mut io = fixture.io();
                    let (jobs, resources) = io.jobs_and_resources();
                    if let Some(step) = drive_job(jobs, resources, job) {
                        let JobDrive::Complete(delivery) = step else {
                            panic!("job released without completion")
                        };
                        let status = io
                            .jobs()
                            .status(job)
                            .expect("completed job status");
                        let output = io
                            .jobs_mut()
                            .take_output(job)
                            .expect("completed job output");
                        let (jobs, resources) = io.jobs_and_resources();
                        if let Some(released) = finish_job_complete(jobs, resources, delivery) {
                            assert_eq!(released, job, "completion releases the completed job");
                        }
                        return (output, status);
                    }
                    fixture
                        .wait_for_progress()
                        .await
                        .expect("job completion made no progress");
                }
            })
            .await
            .expect("job completion timed out")
        }

        fn dispatch_job_test_turn(fixture: &mut JobFixture) {
            fixture.dispatch_signal_turn();
            fixture
                .dispatch_io_turn()
                .expect("job test I/O dispatch failed");
            fixture.dispatch_job_turn(|io, event| {
                if let Some(delivery) = io
                    .jobs_mut()
                    .prepare_event(event)
                {
                    io.jobs_mut()
                        .finish_update(delivery);
                }
            });
        }

        fn job_socket_stderr_contract() {
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            run_local(|| async move {
                let mut fixture = JobFixture::start().expect("failed to start command job driver");
                let (output, status) = run_command_job(
                    &mut fixture,
                    b"printf stdout; printf stderr >&2",
                    JobFlags::SHOWSTDERR,
                    None,
                )
                .await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"stdoutstderr");
                let (output, status) =
                    run_command_job(&mut fixture, b"printf stdout; printf hidden >&2", JobFlags::empty(), None)
                        .await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"stdout");
                let (output, status) = run_command_job(
                    &mut fixture,
                    b"IFS= read -r line; printf 'reply:%s' \"$line\"",
                    JobFlags::empty(),
                    Some(b"queued-input\n"),
                )
                .await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"reply:queued-input");
                fixture
                    .shutdown()
                    .await
                    .expect("command job driver shutdown failed");
            })
            .expect("failed to create command job runtime");
        }

        fn job_pty_contract() {
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            run_local(|| async move {
                let mut fixture = JobFixture::start().expect("failed to start PTY job driver");
                let job = launch_command_job(&mut fixture, b"printf pty-output", JobFlags::PTY);
                let (output, status) = completed_job_output(&mut fixture, job).await;
                assert_eq!(exit_code(status), Some(0));
                assert!(
                    output
                        .windows(b"pty-output".len())
                        .any(|w| w == b"pty-output")
                );
                fixture
                    .shutdown()
                    .await
                    .expect("PTY job driver shutdown failed");
            })
            .expect("failed to create PTY job runtime");
        }

        fn exit_code(status: i32) -> Option<i32> {
            ((status & 0x7f) == 0).then_some((status >> 8) & 0xff)
        }
    }

    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use rustix::process::WaitOptions;
    use soma_environ::environment::Environment;
    use soma_test_harness::local_runtime::run_local;
    use tokio::sync::mpsc;

    use super::*;
    use crate::job::{JobDelivery, JobDrive};
    use crate::job_io::JobIo;
    use crate::job_registry::{drive_job, finish_job_complete, job_check_died};
    use crate::test_fixtures::local::JobFixture;

    mod launch {
        use std::str;

        use rustix::process::{Pid, waitpid};
        use soma_child::wait_status::WaitStatus;
        use tokio::time;

        use super::*;
        use crate::job_registry;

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
            use std::str;
            // Given / When
            let results = outputs([Inputs {
                command: b"printf '%s' \"$$\"; exit 7",
                ..Inputs::default()
            }]);

            // Then
            let (output, status, callbacks) = &results[0];
            let pid: i32 = str::from_utf8(output)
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
            shell: Option<&'a [u8]>,
            environment: Environment,
            flags: JobFlags,
            close_on_complete: bool,
        }

        /// Runs the real transport and child, recording callbacks after all output is drained.
        fn outputs<'a>(inputs: impl IntoIterator<Item = Inputs<'a>>) -> Vec<(Vec<u8>, i32, Vec<&'static str>)> {
            run_local(|| async move {
                let mut fixture = JobFixture::start().expect("job driver startup");
                let mut results = Vec::new();
                for inputs in inputs {
                    let observed = Rc::new(RefCell::new((Vec::new(), 0, Vec::new())));
                    let updated = Rc::clone(&observed);
                    let completed = Rc::clone(&observed);
                    let close_on_complete = inputs.close_on_complete;
                    let input = JobLaunch {
                        shell: ShellCommand {
                            command: inputs.command,
                            shell: inputs
                                .shell
                                .unwrap_or(b"/bin/sh"),
                            cwd: inputs.cwd,
                            home: inputs
                                .home
                                .as_ref()
                                .map(|home| home.as_slice()),
                            environment: &inputs.environment,
                            set_shell: inputs
                                .flags
                                .contains(JobFlags::DEFAULTSHELL),
                        },
                        flags: inputs.flags,
                        size: Winsize {
                            ws_row: 24,
                            ws_col: 80,
                            ws_xpixel: 0,
                            ws_ypixel: 0,
                        },
                    };
                    let mut io = fixture.io();
                    let permit = admit_launch(io.jobs()).expect("job admission");
                    let update = move |job, io: &mut JobIo<'_>| {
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
                    let complete = move |job, io: &mut JobIo<'_>| {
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
                        .launch_job(permit, input, JobNotifications::OUTPUT)
                        .expect("job startup");
                    let mut io = fixture.io();
                    let (jobs, resources) = io.jobs_and_resources();
                    let position = jobs
                        .ids()
                        .iter()
                        .position(|id| *id == job)
                        .expect("launched job");
                    let pid = job_registry::job_summaries(jobs, resources)
                        .nth(position)
                        .and_then(|summary| summary.pid)
                        .expect("launched child pid");
                    // Only this job's child: other tests in this process have children of their own.
                    let child = Pid::from_raw(pid.cast_signed());
                    let mut reaped = false;
                    let deadline = time::Instant::now() + Duration::from_secs(5);
                    loop {
                        fixture.dispatch_signal_turn();
                        if !reaped
                            && let Some((_, status)) = waitpid(child, WaitOptions::NOHANG).expect("child wait")
                        {
                            let status = WaitStatus::from_raw(status.as_raw());
                            assert!(status.has_ended(), "unexpected job child status: {status:?}");
                            job_check_died(
                                fixture
                                    .io()
                                    .jobs_mut(),
                                pid,
                                status,
                            );
                            reaped = true;
                        }
                        fixture
                            .dispatch_io_turn()
                            .expect("I/O dispatch");
                        fixture.dispatch_job_turn(|io, event| {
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
                        let mut io = fixture.io();
                        let (jobs, resources) = io.jobs_and_resources();
                        if let Some(step) = drive_job(jobs, resources, job) {
                            let released = match step {
                                JobDrive::Complete(delivery) => {
                                    complete(job, &mut io);
                                    let (jobs, resources) = io.jobs_and_resources();
                                    finish_job_complete(jobs, resources, delivery)
                                }
                                JobDrive::Released(released) => Some(released),
                            };
                            if let Some(released) = released {
                                assert_eq!(released, job, "drive releases the driven job");
                            }
                        }
                        let jobs = io.jobs();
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
                        time::timeout_at(deadline, fixture.wait_for_progress())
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
                fixture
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
                        shell: Some(b"/usr/bin/python3"),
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

        /// Given a default-shell job, when it runs, then the child's SHELL is the shell that runs it.
        #[test]
        fn default_shell_job_exports_its_shell() {
            // Given
            let mut environment = Environment::default();
            environment.set(b"SHELL", b"/inherited", false);
            let flag_cases =
                [(JobFlags::DEFAULTSHELL, b"/bin/sh".as_slice()), (JobFlags::empty(), b"/inherited")];
            let inputs = flag_cases.map(|(flags, _)| Inputs {
                command: b"printf '%s' \"$SHELL\"",
                flags,
                environment: environment.clone(),
                ..Inputs::default()
            });
            // When
            let results = outputs(inputs);
            // Then
            for ((_, expected), (bytes, status, _)) in flag_cases
                .into_iter()
                .zip(results)
            {
                assert_eq!(bytes, expected);
                assert_eq!(status, 0);
            }
        }
    }
}
