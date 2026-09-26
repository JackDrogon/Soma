/*****************************************************************************
 * Copyright (c) 2007 Nicholas Marriott <nicm@users.sourceforge.net>
 *
 * Permission to use, copy, modify, and distribute this software for any
 * purpose with or without fee is hereby granted, provided that the above
 * copyright notice and this permission notice appear in all copies.
 *
 * THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
 * WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
 * MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
 * ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
 * WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER IN
 * AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
 * OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
 ****************************************************************************/

use std::io;
use std::os::fd::AsRawFd;

use nix::errno::Errno;
use nix::unistd::{read, write};
use tokio::io::Interest;
use tokio::sync::{mpsc, watch};

use crate::platform::libc_bindings::{SocketShutdown, shutdown};
use crate::runtime::channel::{self, Queued};
use crate::runtime::flow::{
    IoFailure, IoTaskExit, PendingWrite, ResourceEpoch, ResourceFlowProducer, TaskResiduals, TerminalCause,
    TransitBytes,
};
use crate::runtime::io::{PollableTaskResource, TransportTaskResource};

const JOB_EVENT_CAPACITY: usize = 64;
const JOB_OUTPUT_CAPACITY: usize = 32;
pub(crate) const JOB_READ_QUANTUM: usize = 16 * 1024;
const JOB_OUTPUT_COALESCE_LIMIT: usize = JOB_READ_QUANTUM;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum JobTerminalCause {
    Eof,
    Cancelled,
    Failed(io::ErrorKind, Option<i32>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum JobControl {
    Running,
    Close,
    Handoff,
}

pub(crate) enum JobDriverEvent {
    Output {
        source: ResourceEpoch,
        /// Owned by the event until the driver hands it to the job or endpoint
        /// owner, which then reports the same bytes from its own buffer.
        bytes: TransitBytes,
    },
    WriteProgress {
        source: ResourceEpoch,
        bytes: usize,
    },
    Terminal {
        source: ResourceEpoch,
        cause: JobTerminalCause,
    },
}

/// Every byte a job event carries is already witnessed by the transit buffer
/// inside it, so the channel adds nothing of its own.
impl Queued for JobDriverEvent {
    fn queued_payload(&self) -> (usize, usize) {
        (0, 0)
    }
}

pub(crate) type JobEventSender = channel::Sender<JobDriverEvent>;
pub(crate) type JobEventReceiver = channel::Receiver<JobDriverEvent>;
pub(crate) type JobOutputSender = channel::Sender<Vec<u8>>;
pub(crate) type JobOutputReceiver = channel::Receiver<Vec<u8>>;

pub(crate) fn job_event_channel() -> (JobEventSender, JobEventReceiver) {
    channel::bounded(JOB_EVENT_CAPACITY)
}

pub(crate) fn job_output_channel() -> (JobOutputSender, JobOutputReceiver) {
    channel::bounded(JOB_OUTPUT_CAPACITY)
}

enum JobEndpoint {
    Stream(TransportTaskResource),
    Pollable(PollableTaskResource),
}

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
    handoff_drained: bool,
}

enum JobWake {
    Control(JobControl),
    OutputPermit(Result<channel::OwnedPermit<JobDriverEvent>, mpsc::error::SendError<()>>),
    Output(Option<Vec<u8>>),
    Read(io::Result<()>),
    Write(io::Result<()>),
}

impl JobTransport {
    pub(crate) fn stream(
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

    pub(crate) fn pollable(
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
            handoff_drained: false,
        }
    }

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

    fn buffered_write_len(&self) -> usize {
        self.current_write
            .as_ref()
            .map_or(0, |pending| {
                pending
                    .remaining()
                    .len()
            })
    }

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
            JobTerminalCause::Eof => TerminalCause::Eof,
            JobTerminalCause::Cancelled => TerminalCause::Cancelled,
            JobTerminalCause::Failed(kind, raw_os_error) => {
                TerminalCause::Failed(IoFailure::from_parts(kind, raw_os_error))
            }
        };
        IoTaskExit::new(
            self.source,
            self.producer
                .read_fence(terminal),
            self.producer
                .write_fence(if self.write_closed || self.handoff_drained {
                    TerminalCause::Drained
                } else {
                    terminal
                }),
            TaskResiduals::default(),
        )
    }

    async fn drive(&mut self) -> JobTerminalCause {
        loop {
            let control = *self
                .control
                .borrow();
            match control {
                JobControl::Running => {}
                JobControl::Close => return JobTerminalCause::Cancelled,
                JobControl::Handoff => {
                    return self
                        .drain_for_handoff()
                        .await;
                }
            }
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
                        return terminal_from_error(&error);
                    }
                    self.write_closed = true;
                }
            }
            if self.write_probe {
                self.write_probe = false;
                match self.probe_write_once() {
                    Ok(written) => {
                        self.write_probe = true;
                        if self
                            .producer
                            .report_write(written)
                            .await
                            .is_err()
                            || self
                                .events
                                .send(JobDriverEvent::WriteProgress {
                                    source: self.source,
                                    bytes: written,
                                })
                                .await
                                .is_err()
                        {
                            return JobTerminalCause::Failed(io::ErrorKind::BrokenPipe, None);
                        }
                        continue;
                    }
                    Err(error)
                        if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
                    Err(error) => return terminal_from_error(&error),
                }
            }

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

            match wake {
                JobWake::Control(JobControl::Running) => {}
                JobWake::Control(JobControl::Close) => return JobTerminalCause::Cancelled,
                JobWake::Control(JobControl::Handoff) => {
                    return self
                        .drain_for_handoff()
                        .await;
                }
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
                    return JobTerminalCause::Failed(io::ErrorKind::BrokenPipe, None);
                }
                JobWake::Output(Some(bytes)) => self.append_output(bytes),
                JobWake::Output(None)
                    if !self.keep_write
                        && self
                            .current_write
                            .is_none() =>
                {
                    if let Err(error) = self.shutdown_write() {
                        return terminal_from_error(&error);
                    }
                    self.write_closed = true;
                }
                JobWake::Output(None) => {}
                JobWake::Read(Ok(())) => match self.read_once() {
                    Ok(Some(bytes)) => {
                        // The bytes stay counted whether they reach the event
                        // channel or stay parked in `pending_output`.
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
                                return JobTerminalCause::Failed(io::ErrorKind::BrokenPipe, None);
                            }
                        }
                    }
                    Ok(None) => return JobTerminalCause::Eof,
                    Err(error)
                        if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
                    Err(error) if error.raw_os_error() == Some(Errno::EIO as i32) => {
                        return JobTerminalCause::Eof;
                    }
                    Err(error) => return terminal_from_error(&error),
                },
                JobWake::Read(Err(error)) => return terminal_from_error(&error),
                JobWake::Write(Ok(())) => match self.write_once() {
                    Ok(0) => {}
                    Ok(written) => {
                        self.write_probe = true;
                        if self
                            .producer
                            .report_write(written)
                            .await
                            .is_err()
                            || self
                                .events
                                .send(JobDriverEvent::WriteProgress {
                                    source: self.source,
                                    bytes: written,
                                })
                                .await
                                .is_err()
                        {
                            return JobTerminalCause::Failed(io::ErrorKind::BrokenPipe, None);
                        }
                    }
                    Err(error)
                        if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
                    Err(error) => return terminal_from_error(&error),
                },
                JobWake::Write(Err(error)) => return terminal_from_error(&error),
            }
        }
    }

    async fn drain_for_handoff(&mut self) -> JobTerminalCause {
        if let Some(bytes) = self
            .pending_output
            .take()
            && self
                .events
                .send(JobDriverEvent::Output {
                    source: self.source,
                    bytes,
                })
                .await
                .is_err()
        {
            return JobTerminalCause::Failed(io::ErrorKind::BrokenPipe, None);
        }

        loop {
            if self
                .current_write
                .as_ref()
                .is_some_and(PendingWrite::is_drained)
            {
                self.current_write = None;
                self.write_probe = false;
            }
            self.collect_queued_output();
            if self
                .current_write
                .is_none()
            {
                self.handoff_drained = true;
                return JobTerminalCause::Cancelled;
            }

            if self.write_probe {
                self.write_probe = false;
                match self.probe_write_once() {
                    Ok(written) => {
                        self.write_probe = true;
                        if self
                            .producer
                            .report_write(written)
                            .await
                            .is_err()
                            || self
                                .events
                                .send(JobDriverEvent::WriteProgress {
                                    source: self.source,
                                    bytes: written,
                                })
                                .await
                                .is_err()
                        {
                            return JobTerminalCause::Failed(io::ErrorKind::BrokenPipe, None);
                        }
                        continue;
                    }
                    Err(error)
                        if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
                    Err(error) => return terminal_from_error(&error),
                }
            }

            if let Err(error) = endpoint_writable(&self.endpoint).await {
                return terminal_from_error(&error);
            }
            match self.write_once() {
                Ok(0) => {}
                Ok(written) => {
                    self.write_probe = true;
                    if self
                        .producer
                        .report_write(written)
                        .await
                        .is_err()
                        || self
                            .events
                            .send(JobDriverEvent::WriteProgress {
                                source: self.source,
                                bytes: written,
                            })
                            .await
                            .is_err()
                    {
                        return JobTerminalCause::Failed(io::ErrorKind::BrokenPipe, None);
                    }
                }
                Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {
                }
                Err(error) => return terminal_from_error(&error),
            }
        }
    }

    fn read_once(&self) -> io::Result<Option<Vec<u8>>> {
        let mut bytes = vec![0; JOB_READ_QUANTUM];
        let read = match &self.endpoint {
            JobEndpoint::Stream(resource) => resource
                .stream()
                .expect("job stream task lost stream")
                .try_read(&mut bytes)?,
            JobEndpoint::Pollable(resource) => resource
                .registration
                .try_io(Interest::READABLE, |lease| read(lease, &mut bytes).map_err(errno_to_io))?,
        };
        if read == 0 {
            return Ok(None);
        }
        bytes.truncate(read);
        Ok(Some(bytes))
    }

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
                .registration
                .try_io(Interest::WRITABLE, |lease| write(lease, pending.remaining()).map_err(errno_to_io))?,
        };
        if written == 0 {
            return Err(io::Error::new(io::ErrorKind::WriteZero, "job write made no progress"));
        }
        pending.advance(written);
        Ok(written)
    }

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
                write(resource.as_fd(), pending.remaining()).map_err(errno_to_io)?
            }
        };
        if written == 0 {
            return Err(io::Error::new(io::ErrorKind::WriteZero, "job write made no progress"));
        }
        pending.advance(written);
        Ok(written)
    }

    fn shutdown_write(&self) -> io::Result<()> {
        let fd = match &self.endpoint {
            JobEndpoint::Stream(resource) => resource
                .stream()
                .expect("job stream task lost stream")
                .as_raw_fd(),
            JobEndpoint::Pollable(resource) => resource
                .as_fd()
                .as_raw_fd(),
        };
        if unsafe { shutdown(fd, SocketShutdown::SHUT_WR.0 as core::ffi::c_int) } == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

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
            .registration
            .ready(Interest::READABLE)
            .await
            .map(|_| ()),
    }
}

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
            .registration
            .ready(Interest::WRITABLE)
            .await
            .map(|_| ()),
    }
}

fn errno_to_io(error: Errno) -> io::Error {
    io::Error::from_raw_os_error(error as i32)
}

pub(crate) fn terminal_from_error(error: &io::Error) -> JobTerminalCause {
    JobTerminalCause::Failed(error.kind(), error.raw_os_error())
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use nix::fcntl::{FcntlArg, OFlag, fcntl};
    use nix::pty::openpty;
    use nix::unistd::{pipe2, write};
    use rustix::net::sockopt::{set_socket_send_buffer_size, socket_send_buffer_size};
    use tokio::net::UnixStream;
    use tokio::task::LocalSet;
    use tokio::time::timeout;

    use super::*;
    use crate::runtime::build_current_thread;
    use crate::runtime::flow::{DataEntryReceiver, data_entry};
    use crate::runtime::io::{IoResources, ModelLink, UnregisteredResource};
    use crate::runtime::witness::live_counts;

    const CHILD_ENV: &str = "SOMA_WP7_JOB_TRANSPORT_CHILD";
    const TEST_TIMEOUT: Duration = Duration::from_secs(1);

    struct TransportHarness {
        transport: JobTransport,
        output: JobOutputSender,
        events: JobEventReceiver,
        control: watch::Sender<JobControl>,
        data: DataEntryReceiver,
    }

    fn run_isolated_child(test: &str) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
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
            .try_register(UnregisteredResource::stream(stream), ModelLink::Role)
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
            .try_register(UnregisteredResource::fd(writer), ModelLink::Role)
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

    async fn next_write_progress(events: &mut JobEventReceiver) -> usize {
        timeout(TEST_TIMEOUT, async {
            loop {
                match events
                    .recv()
                    .await
                    .expect("JobTransport event channel closed")
                {
                    JobDriverEvent::WriteProgress {
                        bytes,
                        ..
                    } => return bytes,
                    JobDriverEvent::Output {
                        ..
                    }
                    | JobDriverEvent::Terminal {
                        ..
                    } => {}
                }
            }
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
            "process::job_driver::tests::coalescing_discards_written_prefix_child",
            "process::job_driver::tests::continuous_output_cannot_starve_writes_child",
            "process::job_driver::tests::socket_backpressure_preserves_duplex_bytes_child",
            "process::job_driver::tests::large_write_waits_for_a_free_pipe_slot_child",
            "process::job_driver::tests::pty_tail_precedes_eio_and_join_child",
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
                .map(PendingWrite::parts),
            Some((&b"-pending-next"[..], 0)),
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

            let written = next_write_progress(&mut harness.events).await;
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
    async fn settle_held_payload(baseline: usize) -> usize {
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
    #[test]
    fn a_blocked_job_write_stays_counted_until_the_task_is_closed() {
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

            let mut write_progress = next_write_progress(&mut harness.events).await;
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
                            JobDriverEvent::WriteProgress { bytes, .. } => {
                                write_progress += bytes;
                            }
                            JobDriverEvent::Terminal { cause, .. } => {
                                panic!("JobTransport terminated during duplex progress: {cause:?}");
                            }
                        },
                        fact = std::future::poll_fn(|context| harness.data.poll_recv(context)) => {
                            assert!(fact.is_some(), "JobTransport data route closed");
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
                let mut bytes = [0; JOB_READ_QUANTUM];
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
                                JobDriverEvent::WriteProgress { bytes, .. } => {
                                    write_progress += bytes;
                                }
                                JobDriverEvent::Output { bytes, .. } => {
                                    panic!("unexpected extra reverse bytes: {bytes:?}");
                                }
                                JobDriverEvent::Terminal { cause, .. } => {
                                    panic!("JobTransport terminated while draining: {cause:?}");
                                }
                            }
                        }
                        fact = std::future::poll_fn(|context| harness.data.poll_recv(context)) => {
                            assert!(fact.is_some(), "JobTransport data route closed");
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
            let (reader, writer) = pipe2(OFlag::O_NONBLOCK).expect("failed to create pipe");
            assert_eq!(fcntl(&writer, FcntlArg::F_SETPIPE_SZ(4096)).expect("failed to size pipe"), 4096);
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
                nix::unistd::read(&reader, &mut held).expect("failed to read pipe output"),
                1,
                "the transport wrote into a pipe with no free slot"
            );
            assert_eq!(held[0], b'x');

            let written = next_write_progress(&mut harness.events).await;
            assert_eq!(written, 4096, "a freed slot takes one whole page");
            let mut actual = vec![0; written + 1];
            assert_eq!(nix::unistd::read(&reader, &mut actual).expect("failed to read pipe output"), written);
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
            let pty = openpty(None, None).expect("failed to create JobTransport PTY");
            let flags = fcntl(&pty.master, FcntlArg::F_GETFL).expect("failed to read PTY master flags");
            fcntl(&pty.master, FcntlArg::F_SETFL(OFlag::from_bits_truncate(flags) | OFlag::O_NONBLOCK))
                .expect("failed to make PTY master nonblocking");

            let tail = b"\0soma-pty-tail:\x01\x7f\x80\xff";
            let mut child = Command::new("/usr/bin/printf")
                .args(["%b", "\\000soma-pty-tail:\\001\\177\\200\\377"])
                .stdin(Stdio::null())
                .stdout(Stdio::from(pty.slave))
                .stderr(Stdio::null())
                .spawn()
                .expect("failed to spawn private PTY writer");
            let mut harness = pollable_harness(pty.master);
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
                                assert_eq!(cause, JobTerminalCause::Eof);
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
