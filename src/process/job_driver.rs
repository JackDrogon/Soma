/****************************************************************************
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
 ************************************************************************ */

use std::io;
use std::os::fd::AsRawFd;

use nix::errno::Errno;
use nix::unistd::{read, write};
use tokio::io::Interest;
use tokio::sync::{mpsc, watch};

use crate::platform::libc_bindings::{SocketShutdown, shutdown};
use crate::runtime::flow::{
    IoFailure, IoTaskExit, ResourceEpoch, ResourceFlowProducer, TaskResiduals, TerminalCause,
};
use crate::runtime::io::{PollableTaskResource, TransportTaskResource};

const JOB_EVENT_CAPACITY: usize = 64;
const JOB_OUTPUT_CAPACITY: usize = 32;
const JOB_READ_QUANTUM: usize = 16 * 1024;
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
        bytes: Vec<u8>,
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

pub(crate) type JobEventSender = mpsc::Sender<JobDriverEvent>;
pub(crate) type JobEventReceiver = mpsc::Receiver<JobDriverEvent>;
pub(crate) type JobOutputSender = mpsc::Sender<Vec<u8>>;
pub(crate) type JobOutputReceiver = mpsc::Receiver<Vec<u8>>;

pub(crate) fn job_event_channel() -> (JobEventSender, JobEventReceiver) {
    mpsc::channel(JOB_EVENT_CAPACITY)
}

pub(crate) fn job_output_channel() -> (JobOutputSender, JobOutputReceiver) {
    mpsc::channel(JOB_OUTPUT_CAPACITY)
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
    current_write: Option<(Vec<u8>, usize)>,
    // A new backlog gets one direct nonblocking attempt before readiness is
    // trusted; Linux pipes may have writable space below the POLLOUT threshold.
    write_probe: bool,
    pending_output: Option<Vec<u8>>,
    write_closed: bool,
    handoff_drained: bool,
    // Owner-driven read admission (pane read gate from the minimum consumer
    // offset). `None` means always readable.
    read_gate: Option<watch::Receiver<bool>>,
}

enum JobWake {
    Control(JobControl),
    ReadGate,
    OutputPermit(Result<mpsc::OwnedPermit<JobDriverEvent>, mpsc::error::SendError<()>>),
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
        Self::new(
            source,
            JobEndpoint::Stream(resource),
            output,
            events,
            control,
            keep_write,
            producer,
        )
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
        Self::new(
            source,
            JobEndpoint::Pollable(resource),
            output,
            events,
            control,
            keep_write,
            producer,
        )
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
            read_gate: None,
        }
    }

    /// Install an owner-driven read gate: reads are only attempted while the
    /// watched value is `true`. The pane read gate is driven by the minimum
    /// consumer offset (display, pipe, control clients).
    pub(crate) fn with_read_gate(mut self, gate: watch::Receiver<bool>) -> Self {
        self.read_gate = Some(gate);
        self
    }

    fn append_output(&mut self, mut bytes: Vec<u8>) {
        match &mut self.current_write {
            Some((current, cursor)) => {
                let had_pending = *cursor < current.len();
                if *cursor != 0 {
                    current.drain(..*cursor);
                    *cursor = 0;
                }
                current.append(&mut bytes);
                self.write_probe |= !had_pending && !current.is_empty();
            }
            None => {
                self.write_probe = !bytes.is_empty();
                self.current_write = Some((bytes, 0));
            }
        }
    }

    fn collect_queued_output(&mut self) {
        let mut collected = 0;
        while collected < JOB_OUTPUT_CAPACITY
            && self.buffered_write_len() < JOB_OUTPUT_COALESCE_LIMIT
        {
            let Ok(bytes) = self.output.try_recv() else {
                break;
            };
            self.append_output(bytes);
            collected += 1;
        }
    }

    fn buffered_write_len(&self) -> usize {
        self.current_write
            .as_ref()
            .map_or(0, |(bytes, cursor)| bytes.len() - cursor)
    }

    pub(crate) async fn run(mut self) -> IoTaskExit {
        let cause = self.drive().await;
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
            self.producer.read_fence(terminal),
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
            let control = *self.control.borrow();
            match control {
                JobControl::Running => {}
                JobControl::Close => return JobTerminalCause::Cancelled,
                JobControl::Handoff => return self.drain_for_handoff().await,
            }
            if self
                .current_write
                .as_ref()
                .is_some_and(|(bytes, cursor)| *cursor == bytes.len())
            {
                self.current_write = None;
                self.write_probe = false;
            }
            if !self.write_closed {
                self.collect_queued_output();
                if self.current_write.is_none() && self.output.is_closed() && !self.keep_write {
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
                        if self.producer.report_write(written).await.is_err()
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
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) => {}
                    Err(error) => return terminal_from_error(&error),
                }
            }

            let gate_open = self.read_gate.as_ref().is_none_or(|gate| *gate.borrow());
            let wants_read = self.pending_output.is_none() && gate_open;
            let wants_write = self.current_write.is_some();
            let accepts_output = !self.write_closed
                && !self.output.is_closed()
                && self.buffered_write_len() < JOB_OUTPUT_COALESCE_LIMIT;
            let events = self.events.clone();
            let wake = tokio::select! {
                biased;
                changed = self.control.changed() => {
                    let _ = changed;
                    JobWake::Control(*self.control.borrow())
                }
                changed = gate_changed(self.read_gate.as_mut()), if !gate_open => {
                    if changed.is_err() {
                        return JobTerminalCause::Cancelled;
                    }
                    JobWake::ReadGate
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
                JobWake::Control(JobControl::Running) | JobWake::ReadGate => {}
                JobWake::Control(JobControl::Close) => return JobTerminalCause::Cancelled,
                JobWake::Control(JobControl::Handoff) => return self.drain_for_handoff().await,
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
                JobWake::Output(None) if !self.keep_write && self.current_write.is_none() => {
                    if let Err(error) = self.shutdown_write() {
                        return terminal_from_error(&error);
                    }
                    self.write_closed = true;
                }
                JobWake::Output(None) => {}
                JobWake::Read(Ok(())) => match self.read_once() {
                    Ok(Some(bytes)) => match self.events.try_send(JobDriverEvent::Output {
                        source: self.source,
                        bytes,
                    }) {
                        Ok(()) => {}
                        Err(mpsc::error::TrySendError::Full(event)) => {
                            let JobDriverEvent::Output { bytes, .. } = event else {
                                unreachable!("job read generated a non-output event")
                            };
                            self.pending_output = Some(bytes);
                        }
                        Err(mpsc::error::TrySendError::Closed(_)) => {
                            return JobTerminalCause::Failed(io::ErrorKind::BrokenPipe, None);
                        }
                    },
                    Ok(None) => return JobTerminalCause::Eof,
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) => {}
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
                        if self.producer.report_write(written).await.is_err()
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
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) => {}
                    Err(error) => return terminal_from_error(&error),
                },
                JobWake::Write(Err(error)) => return terminal_from_error(&error),
            }
        }
    }

    async fn drain_for_handoff(&mut self) -> JobTerminalCause {
        if let Some(bytes) = self.pending_output.take()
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
                .is_some_and(|(bytes, cursor)| *cursor == bytes.len())
            {
                self.current_write = None;
                self.write_probe = false;
            }
            self.collect_queued_output();
            if self.current_write.is_none() {
                self.handoff_drained = true;
                return JobTerminalCause::Cancelled;
            }

            if self.write_probe {
                self.write_probe = false;
                match self.probe_write_once() {
                    Ok(written) => {
                        self.write_probe = true;
                        if self.producer.report_write(written).await.is_err()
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
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) => {}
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
                    if self.producer.report_write(written).await.is_err()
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
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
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
            JobEndpoint::Pollable(resource) => {
                resource.registration.try_io(Interest::READABLE, |lease| {
                    read(lease, &mut bytes).map_err(errno_to_io)
                })?
            }
        };
        if read == 0 {
            return Ok(None);
        }
        bytes.truncate(read);
        Ok(Some(bytes))
    }

    fn write_once(&mut self) -> io::Result<usize> {
        let (bytes, cursor) = self
            .current_write
            .as_mut()
            .expect("job writable branch without output");
        let written = match &self.endpoint {
            JobEndpoint::Stream(resource) => resource
                .stream()
                .expect("job stream task lost stream")
                .try_write(&bytes[*cursor..])?,
            JobEndpoint::Pollable(resource) => {
                resource.registration.try_io(Interest::WRITABLE, |lease| {
                    write(lease, &bytes[*cursor..]).map_err(errno_to_io)
                })?
            }
        };
        if written == 0 {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "job write made no progress",
            ));
        }
        *cursor += written;
        Ok(written)
    }

    fn probe_write_once(&mut self) -> io::Result<usize> {
        let (bytes, cursor) = self
            .current_write
            .as_mut()
            .expect("job write probe without output");
        let written = match &self.endpoint {
            JobEndpoint::Stream(resource) => resource
                .stream()
                .expect("job stream task lost stream")
                .try_write(&bytes[*cursor..])?,
            JobEndpoint::Pollable(resource) => {
                let pending = &bytes[*cursor..];
                let mut attempt = pending.len();
                // A large nonblocking pipe write may return EAGAIN while a
                // smaller request fits in the space below PIPE_BUF.
                loop {
                    match write(resource.as_fd(), &pending[..attempt]) {
                        Err(Errno::EAGAIN) if attempt > 1 => attempt /= 2,
                        result => break result.map_err(errno_to_io)?,
                    }
                }
            }
        };
        if written == 0 {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "job write made no progress",
            ));
        }
        *cursor += written;
        Ok(written)
    }

    fn shutdown_write(&self) -> io::Result<()> {
        let fd = match &self.endpoint {
            JobEndpoint::Stream(resource) => resource
                .stream()
                .expect("job stream task lost stream")
                .as_raw_fd(),
            JobEndpoint::Pollable(resource) => resource.as_fd().as_raw_fd(),
        };
        if unsafe { shutdown(fd, SocketShutdown::SHUT_WR.0 as core::ffi::c_int) } == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

async fn gate_changed(
    gate: Option<&mut watch::Receiver<bool>>,
) -> Result<(), watch::error::RecvError> {
    match gate {
        Some(gate) => gate.changed().await,
        None => std::future::pending().await,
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

fn terminal_from_error(error: &io::Error) -> JobTerminalCause {
    JobTerminalCause::Failed(error.kind(), error.raw_os_error())
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::path::Path;
    use std::process::Command;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use nix::fcntl::{FcntlArg, OFlag, fcntl};
    use nix::unistd::{pipe2, write};
    use tokio::net::UnixStream;
    use tokio::task::LocalSet;
    use tokio::time::timeout;

    use super::*;
    use crate::runtime::build_current_thread;
    use crate::runtime::flow::{DataEntryReceiver, data_entry};
    use crate::runtime::io::{IoResources, ModelLink, UnregisteredResource};

    const CHILD_ENV: &str = "SOMA_WP7_JOB_TRANSPORT_CHILD";
    const TEST_TIMEOUT: Duration = Duration::from_secs(1);

    struct TransportHarness {
        transport: JobTransport,
        output: JobOutputSender,
        events: JobEventReceiver,
        control: watch::Sender<JobControl>,
        data: DataEntryReceiver,
        _read_gate: watch::Sender<bool>,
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
        assert!(
            status.success(),
            "isolated JobTransport child failed: {status}"
        );
    }

    fn stream_harness(stream: StdUnixStream) -> TransportHarness {
        stream
            .set_nonblocking(true)
            .expect("failed to make JobTransport stream nonblocking");
        let stream = UnixStream::from_std(stream).expect("failed to create Tokio stream");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(UnregisteredResource::Stream(stream), ModelLink::Role)
            .expect("failed to register JobTransport stream");
        let source = resources.source(resource).expect("stream lost its epoch");
        let lease = resources
            .try_lease_transport(resource)
            .expect("failed to lease JobTransport stream");
        let (output, output_receiver) = job_output_channel();
        let (events_sender, events) = job_event_channel();
        let (control, control_receiver) = watch::channel(JobControl::Running);
        let (read_gate, gate_receiver) = watch::channel(false);
        let (data_sender, data) = data_entry();
        let transport = JobTransport::stream(
            source,
            lease,
            output_receiver,
            events_sender,
            control_receiver,
            true,
            ResourceFlowProducer::new(source, data_sender),
        )
        .with_read_gate(gate_receiver);
        TransportHarness {
            transport,
            output,
            events,
            control,
            data,
            _read_gate: read_gate,
        }
    }

    fn pollable_harness(writer: std::os::fd::OwnedFd) -> TransportHarness {
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(UnregisteredResource::Fd(writer), ModelLink::Role)
            .expect("failed to register JobTransport pipe");
        let source = resources.source(resource).expect("pipe lost its epoch");
        let lease = resources
            .try_lease_pollable(resource)
            .expect("failed to lease JobTransport pipe");
        let (output, output_receiver) = job_output_channel();
        let (events_sender, events) = job_event_channel();
        let (control, control_receiver) = watch::channel(JobControl::Running);
        let (read_gate, gate_receiver) = watch::channel(false);
        let (data_sender, data) = data_entry();
        let transport = JobTransport::pollable(
            source,
            lease,
            output_receiver,
            events_sender,
            control_receiver,
            true,
            ResourceFlowProducer::new(source, data_sender),
        )
        .with_read_gate(gate_receiver);
        TransportHarness {
            transport,
            output,
            events,
            control,
            data,
            _read_gate: read_gate,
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
                    JobDriverEvent::WriteProgress { bytes, .. } => return bytes,
                    JobDriverEvent::Output { .. } | JobDriverEvent::Terminal { .. } => {}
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
            "process::job_driver::tests::large_write_uses_sub_pipe_buf_capacity_child",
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
        harness.transport.current_write = Some((b"written-pending".to_vec(), 7));

        harness.transport.append_output(b"-next".to_vec());

        assert_eq!(
            harness.transport.current_write,
            Some((b"-pending-next".to_vec(), 0)),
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
            let output = harness.output.clone();
            let producer = std::thread::spawn(move || {
                for _ in 0..20_000 {
                    if output.blocking_send(vec![b'x']).is_err() {
                        return;
                    }
                }
                finished.store(true, Ordering::Release);
            });
            let transport = tokio::task::spawn_local(harness.transport.run());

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
            producer.join().expect("output producer panicked");
        }));
    }

    #[test]
    fn large_write_uses_sub_pipe_buf_capacity_child() {
        if std::env::var_os(CHILD_ENV).is_none() {
            return;
        }
        let runtime = build_current_thread().expect("failed to build JobTransport test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let (reader, writer) = pipe2(OFlag::O_NONBLOCK).expect("failed to create pipe");
            assert_eq!(
                fcntl(&writer, FcntlArg::F_SETPIPE_SZ(4096)).expect("failed to size pipe"),
                4096
            );
            assert_eq!(write(&writer, b"x").expect("failed to occupy pipe"), 1);
            let mut harness = pollable_harness(writer);
            harness
                .output
                .send(vec![b'y'; 12_288])
                .await
                .expect("failed to queue large pipe write");
            let transport = tokio::task::spawn_local(harness.transport.run());

            let written = next_write_progress(&mut harness.events).await;
            assert!(
                (1..=4095).contains(&written),
                "large write did not use the pipe capacity below PIPE_BUF: {written}"
            );
            let mut actual = vec![0; written + 1];
            assert_eq!(
                nix::unistd::read(&reader, &mut actual).expect("failed to read pipe output"),
                actual.len()
            );
            assert_eq!(actual[0], b'x');
            assert!(actual[1..].iter().all(|byte| *byte == b'y'));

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
}
