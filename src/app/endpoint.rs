//! Owner-side state for a native bidirectional endpoint (pane PTY, pipe-pane
//! socketpair, control client descriptor). The I/O task is `JobTransport`;
//! this type owns the write backlog, the read gate and the ingress bytes the
//! synchronous core consumes, replacing the legacy bufferevent for WP7 owners.
//!
//! Model owners retain endpoint handles through close completion. Creation
//! records the descriptor; owner lifecycle pumps open it with an `IoContext`.

use std::collections::VecDeque;
use std::os::fd::{AsRawFd, OwnedFd};

use tokio::sync::{mpsc, watch};

use crate::app::driver::{
    ContinuationFailure, ContinuationOutcome, ContinuationRegistrationError, CoreStep, IoContext,
    PendingContinuationId, RoleDriver,
};
use crate::app::tmux::setblocking;
use crate::process::job_driver::{
    JobControl, JobDriverEvent, JobOutputSender, JobTerminalCause, JobTransport, job_output_channel,
};
use crate::runtime::flow::{ResourceEpoch, ResourceFlowProducer};
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{
    IoTaskKind, ModelLink, QuiesceIntent, QuiesceOutcome, ResourceLifecycle,
    ResourceOperationError, TaskMetadata, UnregisteredResource,
};
use crate::runtime::witness::Descriptor;

#[derive(Clone)]
struct OpenEndpoint {
    resource: ResourceId,
    source: ResourceEpoch,
    output: JobOutputSender,
    control: watch::Sender<JobControl>,
    read_gate: watch::Sender<bool>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CloseBarrierOutcome {
    Joining,
    Joined,
    Failed(ContinuationFailure),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct EndpointCloseBarrier {
    id: PendingContinuationId,
    outcome: CloseBarrierOutcome,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EndpointFailure {
    Open,
    Close(ContinuationFailure),
}

enum EndpointState {
    Pending {
        /// Carries its own census witness, so the descriptor is counted from
        /// the moment the endpoint takes it -- before any resource root or
        /// task exists to be asked about it.
        fd: Descriptor<OwnedFd>,
        model: ModelLink,
        read_enabled: bool,
    },
    Open(OpenEndpoint),
    Closing {
        endpoint: OpenEndpoint,
        barrier: EndpointCloseBarrier,
    },
    Closed,
    Failed {
        retained: Option<(ResourceId, ResourceEpoch)>,
        failure: EndpointFailure,
    },
}

#[derive(Debug)]
pub(crate) enum EndpointCloseError {
    NullEndpoint,
    InvalidState,
    EndpointFailed,
    ContinuationRegistration(ContinuationRegistrationError),
    ContinuationFailed(ContinuationFailure),
    Resource(ResourceOperationError),
}

impl From<ContinuationRegistrationError> for EndpointCloseError {
    fn from(error: ContinuationRegistrationError) -> Self {
        Self::ContinuationRegistration(error)
    }
}

impl From<ResourceOperationError> for EndpointCloseError {
    fn from(error: ResourceOperationError) -> Self {
        Self::Resource(error)
    }
}

pub(crate) struct NativeEndpoint {
    state: EndpointState,
    // Bytes accepted by `write` but not yet handed to the task channel.
    backlog: VecDeque<Vec<u8>>,
    // Bytes accepted but not yet written to the descriptor (upstream:
    // EVBUFFER_LENGTH(bufferevent output)).
    unwritten: usize,
    // Upstream keeps bytes queued while EV_WRITE is disabled.
    write_enabled: bool,
    pub(crate) ingress: Vec<u8>,
    pub(crate) terminal: Option<JobTerminalCause>,
}

/// Opaque handle stored in the `#[repr(C)]` owners; see `JobHandle`.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct EndpointHandle(*mut core::ffi::c_void);

impl EndpointHandle {
    pub const NULL: Self = Self(std::ptr::null_mut());

    pub(crate) fn new(endpoint: *mut NativeEndpoint) -> Self {
        Self(endpoint.cast())
    }

    pub(crate) fn get(self) -> *mut NativeEndpoint {
        self.0.cast()
    }

    pub fn is_null(self) -> bool {
        self.0.is_null()
    }
}

impl NativeEndpoint {
    /// Take ownership of `fd`; the endpoint is opened by the next server loop
    /// turn. Writes before that are queued.
    pub(crate) unsafe fn create(
        fd: OwnedFd,
        model: ModelLink,
        read_enabled: bool,
        write_enabled: bool,
    ) -> *mut Self {
        setblocking(fd.as_raw_fd(), 0);
        let endpoint = Box::into_raw(Box::new(Self {
            state: EndpointState::Pending {
                fd: Descriptor::owned(fd),
                model,
                read_enabled,
            },
            backlog: VecDeque::new(),
            unwritten: 0,
            write_enabled,
            ingress: Vec::new(),
            terminal: None,
        }));
        endpoint
    }

    pub(crate) fn open(&mut self, io: &mut IoContext<'_>) {
        if !matches!(self.state, EndpointState::Pending { .. }) {
            return;
        }
        let EndpointState::Pending {
            fd,
            model,
            read_enabled,
        } = std::mem::replace(
            &mut self.state,
            EndpointState::Failed {
                retained: None,
                failure: EndpointFailure::Open,
            },
        )
        else {
            return;
        };
        let failed = JobTerminalCause::Failed(std::io::ErrorKind::Other, None);
        let resource = match io
            .resources_mut()
            .try_register(UnregisteredResource::Fd(fd), model)
        {
            Ok(resource) => resource,
            Err(error) => {
                drop(error.into_resource());
                self.terminal = Some(failed);
                return;
            }
        };
        let source = io
            .resources()
            .source(resource)
            .expect("new endpoint has no epoch");
        let Ok(lease) = io.resources().try_lease_pollable(resource) else {
            self.retain_open_failure(io, resource, source);
            self.terminal = Some(failed);
            return;
        };
        let (output, output_receiver) = job_output_channel();
        let (control, control_receiver) = watch::channel(JobControl::Running);
        let (read_gate, gate_receiver) = watch::channel(read_enabled);
        let transport = JobTransport::pollable(
            source,
            lease,
            output_receiver,
            io.endpoint_events(),
            control_receiver,
            true,
            ResourceFlowProducer::new(source, io.data_entry()),
        )
        .with_read_gate(gate_receiver);
        if io
            .try_spawn_io_task(
                TaskMetadata::new(source, IoTaskKind::Pollable),
                transport.run(),
            )
            .is_err()
        {
            self.retain_open_failure(io, resource, source);
            self.terminal = Some(failed);
            return;
        }
        self.state = EndpointState::Open(OpenEndpoint {
            resource,
            source,
            output,
            control,
            read_gate,
        });
        self.flush();
    }

    fn retain_open_failure(
        &mut self,
        io: &mut IoContext<'_>,
        resource: ResourceId,
        source: ResourceEpoch,
    ) {
        let retained = match io
            .resources_mut()
            .begin_quiesce(resource, QuiesceIntent::Close)
            .and_then(|()| io.resources_mut().finish_quiesce(resource))
        {
            Ok(QuiesceOutcome::Closed) => None,
            Ok(_) | Err(_) => Some((resource, source)),
        };
        self.state = EndpointState::Failed {
            retained,
            failure: EndpointFailure::Open,
        };
    }

    pub(crate) fn source(&self) -> Option<ResourceEpoch> {
        match &self.state {
            EndpointState::Open(endpoint) | EndpointState::Closing { endpoint, .. } => {
                Some(endpoint.source)
            }
            _ => None,
        }
    }

    pub(crate) fn is_source(&self, source: ResourceEpoch) -> bool {
        self.source() == Some(source)
    }

    pub(crate) fn write(&mut self, bytes: &[u8]) {
        if bytes.is_empty()
            || self.terminal.is_some()
            || !matches!(
                self.state,
                EndpointState::Pending { .. } | EndpointState::Open(_)
            )
        {
            return;
        }
        self.backlog.push_back(bytes.to_vec());
        self.unwritten += bytes.len();
        self.flush();
    }

    pub(crate) fn set_write_enabled(&mut self, enabled: bool) {
        if !matches!(
            self.state,
            EndpointState::Pending { .. } | EndpointState::Open(_)
        ) {
            return;
        }
        self.write_enabled = enabled;
        self.flush();
    }

    fn flush(&mut self) {
        if !self.write_enabled {
            return;
        }
        let EndpointState::Open(OpenEndpoint { output, .. }) = &self.state else {
            return;
        };
        while let Some(chunk) = self.backlog.pop_front() {
            match output.try_send(chunk) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(chunk)) => {
                    self.backlog.push_front(chunk);
                    return;
                }
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    self.backlog.clear();
                    return;
                }
            }
        }
    }

    /// Bytes queued but not yet written to the descriptor.
    pub(crate) fn pending_write_bytes(&self) -> usize {
        self.unwritten
    }

    /// Report what this endpoint owns: the chunks still in its backlog, the
    /// ingress it has not handed to the core, and -- before it opens -- the
    /// descriptor it was created with, which no resource root covers yet.
    ///
    /// `unwritten` is not reported. It is the upstream buffer length, and it
    /// spans every stage a chunk passes through: this backlog, the output
    /// channel, the task's own pending write, and bytes the descriptor has
    /// already taken but whose acknowledgement has not come back. Each of the
    /// first three stages already answers for the bytes it holds, and the
    /// fourth is not payload at all. Adding `unwritten` on top would report a
    /// chunk once per stage it is in.
    #[cfg(any(test, soma_internal_resource_probe))]
    pub(crate) fn census(&self, census: &mut crate::runtime::census::ResourceCensus) {
        census.add_payload(
            self.backlog.iter().map(Vec::len).sum(),
            self.backlog.iter().map(Vec::capacity).sum(),
        );
        census.add_payload(self.ingress.len(), self.ingress.capacity());
    }

    pub(crate) fn set_read_enabled(&mut self, enabled: bool) {
        match &mut self.state {
            EndpointState::Pending { read_enabled, .. } => *read_enabled = enabled,
            // send_replace also wakes a task parked on a closed gate.
            EndpointState::Open(OpenEndpoint { read_gate, .. }) => {
                read_gate.send_replace(enabled);
            }
            EndpointState::Closing { .. }
            | EndpointState::Closed
            | EndpointState::Failed { .. } => {}
        }
    }

    /// Shared bookkeeping for a task event addressed to this endpoint; the
    /// owner decides what to do with `ingress` / `terminal` afterwards.
    pub(crate) fn observe(&mut self, event: &JobDriverEvent) {
        match event {
            JobDriverEvent::Output { bytes, .. } => self.ingress.extend_from_slice(bytes),
            JobDriverEvent::WriteProgress { bytes, .. } => {
                self.unwritten = self.unwritten.saturating_sub(*bytes);
                self.flush();
            }
            JobDriverEvent::Terminal { cause, .. } => self.terminal = Some(*cause),
        }
    }

    fn try_cleanup_failed_root(
        &mut self,
        io: &mut IoContext<'_>,
    ) -> Result<(), EndpointCloseError> {
        let EndpointState::Failed {
            retained: Some((resource, source)),
            ..
        } = self.state
        else {
            return Ok(());
        };
        if io.resources().source(resource)? != source {
            return Err(ResourceOperationError::MissingResource.into());
        }
        match io.resources().lifecycle(resource)? {
            ResourceLifecycle::Faulted(_) => {
                io.resources_mut().try_close_failed(resource)?;
            }
            ResourceLifecycle::Quiescing(QuiesceIntent::Close) => {
                let QuiesceOutcome::Closed = io.resources_mut().finish_quiesce(resource)? else {
                    return Err(ResourceOperationError::WrongResourceKind.into());
                };
            }
            ResourceLifecycle::Closed => {}
            _ => return Err(EndpointCloseError::InvalidState),
        }
        let EndpointState::Failed { retained, .. } = &mut self.state else {
            unreachable!();
        };
        *retained = None;
        Ok(())
    }

    fn try_close_open_failure(&mut self, io: &mut IoContext<'_>) -> Result<(), EndpointCloseError> {
        if !matches!(
            self.state,
            EndpointState::Failed {
                failure: EndpointFailure::Open,
                ..
            }
        ) {
            return Ok(());
        }
        self.try_cleanup_failed_root(io)?;
        self.state = EndpointState::Closed;
        Ok(())
    }
}

fn unique_endpoint_pointers(
    endpoints: &[*mut NativeEndpoint],
) -> Result<Vec<*mut NativeEndpoint>, EndpointCloseError> {
    let mut unique = Vec::new();
    unique.try_reserve_exact(endpoints.len()).map_err(|_| {
        EndpointCloseError::ContinuationRegistration(
            ContinuationRegistrationError::StorageUnavailable,
        )
    })?;
    for &endpoint in endpoints {
        if endpoint.is_null() {
            return Err(EndpointCloseError::NullEndpoint);
        }
        if !unique.contains(&endpoint) {
            unique.push(endpoint);
        }
    }
    Ok(unique)
}

/// Atomically register the join set before closing admission or mutating any
/// resource. `endpoints` may contain the same pointer more than once (the
/// control `-CC` case); duplicates are removed before any mutable reference is
/// formed.
pub(crate) unsafe fn begin_close_set(
    io: &mut IoContext<'_>,
    endpoints: &[*mut NativeEndpoint],
) -> Result<CoreStep, EndpointCloseError> {
    let endpoints = unique_endpoint_pointers(endpoints)?;
    let mut open = Vec::new();
    open.try_reserve_exact(endpoints.len()).map_err(|_| {
        EndpointCloseError::ContinuationRegistration(
            ContinuationRegistrationError::StorageUnavailable,
        )
    })?;

    for &pointer in &endpoints {
        (*pointer).try_close_open_failure(io)?;
        match &(*pointer).state {
            EndpointState::Pending { .. } | EndpointState::Closed => {}
            EndpointState::Open(endpoint) => {
                let lifecycle = io.resources().lifecycle(endpoint.resource)?;
                if io.resources().source(endpoint.resource)? != endpoint.source
                    || !matches!(
                        lifecycle,
                        ResourceLifecycle::Active | ResourceLifecycle::Faulted(_)
                    )
                    || open
                        .iter()
                        .any(|(_, existing): &(*mut NativeEndpoint, OpenEndpoint)| {
                            existing.resource == endpoint.resource
                        })
                {
                    return Err(EndpointCloseError::InvalidState);
                }
                open.push((pointer, endpoint.clone()));
            }
            EndpointState::Closing { .. } => return poll_close_set(io, &endpoints),
            EndpointState::Failed { .. } => return Err(EndpointCloseError::EndpointFailed),
        }
    }

    if open.is_empty() {
        for pointer in endpoints {
            if matches!((*pointer).state, EndpointState::Pending { .. }) {
                (*pointer).state = EndpointState::Closed;
            }
        }
        return Ok(CoreStep::Complete);
    }

    let sources: Vec<_> = open.iter().map(|(_, endpoint)| endpoint.source).collect();
    let id = io.try_register_continuation_set(&sources)?;
    let barrier = EndpointCloseBarrier {
        id,
        outcome: CloseBarrierOutcome::Joining,
    };

    let mut begin_error = None;
    for (_, endpoint) in &open {
        if io.resources().lifecycle(endpoint.resource)? == ResourceLifecycle::Active
            && let Err(error) = io
                .resources_mut()
                .begin_quiesce(endpoint.resource, QuiesceIntent::Close)
            && begin_error.is_none()
        {
            begin_error = Some(error);
        }
    }

    for &pointer in &endpoints {
        if matches!((*pointer).state, EndpointState::Pending { .. }) {
            (*pointer).state = EndpointState::Closed;
        }
    }
    for (pointer, endpoint) in open {
        endpoint.control.send_replace(JobControl::Close);
        (*pointer).state = EndpointState::Closing { endpoint, barrier };
    }

    if let Some(error) = begin_error {
        return Err(error.into());
    }
    poll_close_set(io, &endpoints)
}

/// Poll a close previously started by `begin_close_set`. Callers must retain
/// every endpoint and route its FIFO events until this returns `Complete` or a
/// failure. A successful join alone is insufficient: each endpoint's terminal
/// event is the owner-side fence for all preceding output/progress events.
pub(crate) unsafe fn poll_close_set(
    io: &mut IoContext<'_>,
    endpoints: &[*mut NativeEndpoint],
) -> Result<CoreStep, EndpointCloseError> {
    let endpoints = unique_endpoint_pointers(endpoints)?;
    let mut barrier_id = None;
    let mut recorded_failure = None;

    for &pointer in &endpoints {
        (*pointer).try_close_open_failure(io)?;
        match &(*pointer).state {
            EndpointState::Closing { barrier, .. } => {
                if barrier_id
                    .replace(barrier.id)
                    .is_some_and(|id| id != barrier.id)
                {
                    return Err(EndpointCloseError::InvalidState);
                }
                if let CloseBarrierOutcome::Failed(failure) = barrier.outcome {
                    recorded_failure = Some(failure);
                }
            }
            EndpointState::Closed => {}
            EndpointState::Failed {
                failure: EndpointFailure::Close(failure),
                ..
            } => recorded_failure = Some(*failure),
            EndpointState::Failed { .. } => return Err(EndpointCloseError::EndpointFailed),
            EndpointState::Pending { .. } | EndpointState::Open(_) => {
                return Err(EndpointCloseError::InvalidState);
            }
        }
    }

    let Some(id) = barrier_id else {
        return match recorded_failure {
            Some(failure) => Err(EndpointCloseError::ContinuationFailed(failure)),
            None => Ok(CoreStep::Complete),
        };
    };
    if recorded_failure.is_none()
        && let Some(outcome) = io.take_continuation_outcome(id)
    {
        let outcome = match outcome {
            ContinuationOutcome::Completed => CloseBarrierOutcome::Joined,
            ContinuationOutcome::Failed(failure) => {
                recorded_failure = Some(failure);
                CloseBarrierOutcome::Failed(failure)
            }
        };
        for &pointer in &endpoints {
            if let EndpointState::Closing { barrier, .. } = &mut (*pointer).state
                && barrier.id == id
            {
                barrier.outcome = outcome;
            }
        }
    }

    if let Some(failure) = recorded_failure {
        let mut owner_fence_pending = false;
        for &pointer in &endpoints {
            let EndpointState::Closing { endpoint, barrier } = &(*pointer).state else {
                continue;
            };
            if barrier.outcome != CloseBarrierOutcome::Failed(failure) {
                return Err(EndpointCloseError::InvalidState);
            }
            let resource = endpoint.resource;
            let source = endpoint.source;
            if io.resources().source(resource)? != source {
                return Err(ResourceOperationError::MissingResource.into());
            }
            match io.resources().lifecycle(resource)? {
                ResourceLifecycle::Faulted(_) => {
                    io.resources_mut().try_close_failed(resource)?;
                    (*pointer).state = EndpointState::Failed {
                        retained: None,
                        failure: EndpointFailure::Close(failure),
                    };
                }
                ResourceLifecycle::Active => {
                    io.resources_mut()
                        .begin_quiesce(resource, QuiesceIntent::Close)?;
                    owner_fence_pending = true;
                }
                ResourceLifecycle::Quiescing(QuiesceIntent::Close)
                    if (*pointer).terminal.is_none() =>
                {
                    owner_fence_pending = true;
                }
                ResourceLifecycle::Quiescing(QuiesceIntent::Close) => {
                    let QuiesceOutcome::Closed = io.resources_mut().finish_quiesce(resource)?
                    else {
                        return Err(ResourceOperationError::WrongResourceKind.into());
                    };
                    (*pointer).state = EndpointState::Closed;
                }
                ResourceLifecycle::Closed => (*pointer).state = EndpointState::Closed,
                _ => return Err(EndpointCloseError::InvalidState),
            }
        }
        if owner_fence_pending {
            return Ok(CoreStep::Pending(id));
        }
        return Err(EndpointCloseError::ContinuationFailed(failure));
    }

    if endpoints.iter().any(|pointer| {
        matches!(
            &(**pointer).state,
            EndpointState::Closing {
                barrier: EndpointCloseBarrier {
                    outcome: CloseBarrierOutcome::Joining,
                    ..
                },
                ..
            }
        )
    }) {
        return Ok(CoreStep::Pending(id));
    }
    if endpoints.iter().any(|pointer| {
        matches!(&(**pointer).state, EndpointState::Closing { .. })
            && (**pointer).terminal.is_none()
    }) {
        return Ok(CoreStep::Pending(id));
    }

    for &pointer in &endpoints {
        let EndpointState::Closing { endpoint, barrier } = &(*pointer).state else {
            continue;
        };
        if barrier.outcome != CloseBarrierOutcome::Joined {
            return Err(EndpointCloseError::InvalidState);
        }
        let resource = endpoint.resource;
        match io.resources().lifecycle(resource)? {
            ResourceLifecycle::Active => io
                .resources_mut()
                .begin_quiesce(resource, QuiesceIntent::Close)?,
            ResourceLifecycle::Quiescing(QuiesceIntent::Close) => {}
            ResourceLifecycle::Faulted(_) => {
                io.resources_mut().try_close_failed(resource)?;
                (*pointer).state = EndpointState::Closed;
                continue;
            }
            ResourceLifecycle::Closed => {
                (*pointer).state = EndpointState::Closed;
                continue;
            }
            _ => return Err(EndpointCloseError::InvalidState),
        }
        let QuiesceOutcome::Closed = io.resources_mut().finish_quiesce(resource)? else {
            return Err(ResourceOperationError::WrongResourceKind.into());
        };
        (*pointer).state = EndpointState::Closed;
    }
    Ok(CoreStep::Complete)
}

/// Route endpoint task events to their owners (pane PTY, pipe-pane, control).
pub(crate) unsafe fn endpoint_dispatch(driver: &mut RoleDriver) {
    driver.dispatch_endpoint_turn(|io, event| unsafe {
        let source = match &event {
            JobDriverEvent::Output { source, .. }
            | JobDriverEvent::WriteProgress { source, .. }
            | JobDriverEvent::Terminal { source, .. } => *source,
        };
        if crate::mux::window::window_pane_endpoint_event(io, source, &event) {
            return;
        }
        if crate::command::cmd_pipe_pane::pipe_pane_endpoint_event(io, source, &event) {
            return;
        }
        if crate::control::control_endpoint_event(io, source, event) {
            return;
        }
    });
}

#[cfg(test)]
pub(crate) fn endpoint_event_source(event: &JobDriverEvent) -> ResourceEpoch {
    match event {
        JobDriverEvent::Output { source, .. }
        | JobDriverEvent::WriteProgress { source, .. }
        | JobDriverEvent::Terminal { source, .. } => *source,
    }
}

/// Pump bounded driver turns until a close started by `begin_close_set`
/// completes. Shared with the role-driver fixtures, which close their own
/// native endpoints through the same owner protocol.
#[cfg(test)]
pub(crate) async fn drive_close(
    driver: &mut RoleDriver,
    pointers: &[*mut NativeEndpoint],
) -> std::io::Result<()> {
    for _ in 0..16 {
        driver.dispatch_endpoint_turn(|_, event| unsafe {
            let source = endpoint_event_source(&event);
            for &pointer in pointers {
                if (*pointer).is_source(source) {
                    (*pointer).observe(&event);
                }
            }
        });
        driver.dispatch_io_turn()?;
        match unsafe { poll_close_set(&mut driver.io_context(), pointers) } {
            Ok(CoreStep::Complete) => return Ok(()),
            Ok(CoreStep::Pending(_)) => {}
            Err(error) => panic!("endpoint close failed: {error:?}"),
        }
        tokio::time::timeout(
            std::time::Duration::from_millis(250),
            driver.wait_for_progress(),
        )
        .await
        .expect("endpoint close made no progress")?;
    }
    panic!("endpoint close did not complete within bounded turns");
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::{self, Read, Write};
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::path::Path;
    use std::process::Command;
    use std::time::Duration;

    use tokio::sync::oneshot;
    use tokio::time::timeout;

    use super::*;
    use crate::app::driver::{ContinuationFailure, run_role};
    use crate::runtime::flow::{IoTaskExit, TaskResiduals, TerminalCause, TransitBytes};
    use crate::runtime::io::AdmissionStage;

    const CLOSE_PROTOCOL_CHILD_ENV: &str = "SOMA_WP7_ENDPOINT_CLOSE_CHILD";
    const CLOSE_PROTOCOL_CHILD_TEST: &str =
        "app::endpoint::tests::close_protocol_pending_barriers_and_failures_child";
    const OPEN_ADMISSION_CHILD_ENV: &str = "SOMA_WP8_ENDPOINT_OPEN_ADMISSION_CHILD";
    const OPEN_ADMISSION_CHILD_TEST: &str =
        "app::endpoint::tests::open_admission_rollback_and_retry_child";

    fn run_isolated_child(environment: &str, test: &str) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let executable = std::env::current_exe().expect("missing unit-test executable");
        let status = Command::new("/usr/bin/timeout")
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
            .arg(root)
            .arg(executable)
            .args(["--exact", test, "--nocapture", "--test-threads=1"])
            .status()
            .expect("failed to launch isolated endpoint child");
        assert!(status.success(), "isolated endpoint child failed: {status}");
    }

    fn pending_endpoint_fd(fd: OwnedFd) -> NativeEndpoint {
        NativeEndpoint {
            state: EndpointState::Pending {
                fd: Descriptor::owned(fd),
                model: ModelLink::Role,
                read_enabled: true,
            },
            backlog: VecDeque::new(),
            unwritten: 0,
            write_enabled: true,
            ingress: Vec::new(),
            terminal: None,
        }
    }

    fn pending_endpoint(stream: UnixStream) -> NativeEndpoint {
        stream
            .set_nonblocking(true)
            .expect("failed to make endpoint test stream nonblocking");
        pending_endpoint_fd(OwnedFd::from(stream))
    }

    fn open_endpoint(driver: &mut RoleDriver, stream: UnixStream) -> Box<NativeEndpoint> {
        let mut endpoint = Box::new(pending_endpoint(stream));
        endpoint.open(&mut driver.io_context());
        assert!(matches!(endpoint.state, EndpointState::Open(_)));
        let source = endpoint.source();
        endpoint.open(&mut driver.io_context());
        assert_eq!(endpoint.source(), source);
        assert!(matches!(endpoint.state, EndpointState::Open(_)));
        endpoint
    }

    /// Pump bounded turns until the endpoint task has published `expected`,
    /// proving the open actually registered, leased and read the descriptor.
    async fn drive_ingress(
        driver: &mut RoleDriver,
        endpoint: *mut NativeEndpoint,
        expected: &[u8],
    ) -> io::Result<()> {
        for _ in 0..16 {
            driver.dispatch_endpoint_turn(|_, event| unsafe {
                if (*endpoint).is_source(endpoint_event_source(&event)) {
                    (*endpoint).observe(&event);
                }
            });
            driver.dispatch_io_turn()?;
            if unsafe { (*endpoint).ingress.as_slice() } == expected {
                return Ok(());
            }
            timeout(Duration::from_millis(250), driver.wait_for_progress())
                .await
                .expect("endpoint ingress made no progress")?;
        }
        panic!("endpoint ingress did not arrive within bounded turns");
    }

    /// Every `NativeEndpoint::open` admission failure owes the owner the same
    /// state, whichever step rejected it: the io failure is preserved, nothing
    /// stays tracked, and the ordinary close set - not a failure-only API -
    /// retires the endpoint.
    fn assert_open_failure_is_retired(
        driver: &mut RoleDriver,
        endpoint: &mut NativeEndpoint,
        baseline_tasks: usize,
    ) {
        assert!(
            matches!(
                endpoint.terminal,
                Some(JobTerminalCause::Failed(io::ErrorKind::Other, None))
            ),
            "open failure did not preserve a terminal failure cause"
        );
        // `retained: None` is only reachable through a completed quiesce, so
        // the root descriptor was really closed rather than parked.
        assert!(matches!(
            endpoint.state,
            EndpointState::Failed {
                retained: None,
                failure: EndpointFailure::Open,
            }
        ));
        assert_eq!(
            driver.io_context().resources().tracked_task_count(),
            baseline_tasks,
            "failed open left a tracked task behind"
        );

        let pointer = endpoint as *mut NativeEndpoint;
        assert_eq!(
            unsafe { begin_close_set(&mut driver.io_context(), &[pointer]) }
                .expect("failed open was not closable through the normal close set"),
            CoreStep::Complete
        );
        assert!(matches!(endpoint.state, EndpointState::Closed));
    }

    fn registered_endpoint(
        driver: &mut RoleDriver,
        stream: UnixStream,
    ) -> (
        Box<NativeEndpoint>,
        crate::runtime::io::PollableTaskResource,
    ) {
        stream
            .set_nonblocking(true)
            .expect("failed to make registered endpoint nonblocking");
        let mut io = driver.io_context();
        let resource = io
            .resources_mut()
            .try_register(
                UnregisteredResource::fd(OwnedFd::from(stream)),
                ModelLink::Role,
            )
            .expect("failed to register endpoint test resource");
        let source = io
            .resources()
            .source(resource)
            .expect("missing endpoint source");
        let lease = io
            .resources()
            .try_lease_pollable(resource)
            .expect("failed to lease endpoint test resource");
        let (output, _output_receiver) = job_output_channel();
        let (control, _control_receiver) = watch::channel(JobControl::Running);
        let (read_gate, _read_gate_receiver) = watch::channel(true);
        (
            Box::new(NativeEndpoint {
                state: EndpointState::Open(OpenEndpoint {
                    resource,
                    source,
                    output,
                    control,
                    read_gate,
                }),
                backlog: VecDeque::new(),
                unwritten: 0,
                write_enabled: true,
                ingress: Vec::new(),
                terminal: None,
            }),
            lease,
        )
    }

    #[test]
    fn close_protocol_covers_pending_barriers_and_caller_owned_failures() {
        run_isolated_child(CLOSE_PROTOCOL_CHILD_ENV, CLOSE_PROTOCOL_CHILD_TEST);
    }

    #[test]
    fn close_protocol_pending_barriers_and_failures_child() -> io::Result<()> {
        if std::env::var_os(CLOSE_PROTOCOL_CHILD_ENV).is_none() {
            return Ok(());
        }

        run_role(|| async {
            let mut driver = RoleDriver::start()?;

            // Pending close owns no runtime resource and closes synchronously.
            let (pending_stream, mut pending_peer) = UnixStream::pair()?;
            let mut pending = Box::new(pending_endpoint(pending_stream));
            let pending_pointer = &mut *pending as *mut NativeEndpoint;
            assert_eq!(
                unsafe { begin_close_set(&mut driver.io_context(), &[pending_pointer]) }
                    .expect("pending endpoint close failed"),
                CoreStep::Complete
            );
            assert!(matches!(pending.state, EndpointState::Closed));
            let mut byte = [0; 1];
            assert_eq!(pending_peer.read(&mut byte)?, 0);

            // A live open endpoint rejects admission while join and its FIFO
            // terminal event are still outstanding.
            let (open_stream, _open_peer) = UnixStream::pair()?;
            let mut open = open_endpoint(&mut driver, open_stream);
            let (open_sibling_stream, _open_sibling_peer) = UnixStream::pair()?;
            let mut open_sibling = open_endpoint(&mut driver, open_sibling_stream);
            let open_pointer = &mut *open as *mut NativeEndpoint;
            let open_sibling_pointer = &mut *open_sibling as *mut NativeEndpoint;
            let open_resource = match &open.state {
                EndpointState::Open(endpoint) => endpoint.resource,
                _ => unreachable!(),
            };
            let open_sibling_resource = match &open_sibling.state {
                EndpointState::Open(endpoint) => endpoint.resource,
                _ => unreachable!(),
            };
            assert!(matches!(
                unsafe {
                    begin_close_set(
                        &mut driver.io_context(),
                        &[open_pointer, open_sibling_pointer],
                    )
                }
                .expect("failed to begin open endpoint close"),
                CoreStep::Pending(_)
            ));
            assert!(matches!(
                driver.io_context().resources().lifecycle(open_resource),
                Ok(ResourceLifecycle::Quiescing(QuiesceIntent::Close))
            ));
            open.write(b"late admission");
            assert_eq!(open.pending_write_bytes(), 0);
            drive_close(&mut driver, &[open_pointer, open_sibling_pointer]).await?;
            assert!(matches!(open.state, EndpointState::Closed));
            assert!(matches!(open_sibling.state, EndpointState::Closed));
            assert!(matches!(
                driver.io_context().resources().lifecycle(open_resource),
                Ok(ResourceLifecycle::Closed)
            ));
            assert!(matches!(
                driver
                    .io_context()
                    .resources()
                    .lifecycle(open_sibling_resource),
                Ok(ResourceLifecycle::Closed)
            ));

            // A late continuation outcome is available immediately, but the
            // duplicate pointer set still waits for the owner terminal fence.
            let (late_stream, _late_peer) = UnixStream::pair()?;
            let (mut late, late_lease) = registered_endpoint(&mut driver, late_stream);
            let late_pointer = &mut *late as *mut NativeEndpoint;
            let (late_resource, late_source) = match &late.state {
                EndpointState::Open(endpoint) => (endpoint.resource, endpoint.source),
                _ => unreachable!(),
            };
            let producer = ResourceFlowProducer::new(late_source, driver.io_context().data_entry());
            driver
                .io_context()
                .try_spawn_io_task(
                    TaskMetadata::new(late_source, IoTaskKind::Pollable),
                    async move {
                        let _lease = late_lease;
                        IoTaskExit::new(
                            late_source,
                            producer.read_fence(TerminalCause::Eof),
                            producer.write_fence(TerminalCause::Drained),
                            TaskResiduals::default(),
                        )
                    },
                )
                .unwrap_or_else(|_| panic!("failed to spawn late endpoint task"));
            timeout(Duration::from_millis(250), driver.wait_for_progress())
                .await
                .expect("late endpoint task made no progress")?;
            driver.dispatch_io_turn()?;
            let late_step =
                unsafe { begin_close_set(&mut driver.io_context(), &[late_pointer, late_pointer]) }
                    .expect("duplicate endpoint close was not deduplicated");
            let CoreStep::Pending(late_id) = late_step else {
                panic!("late join crossed the owner terminal fence");
            };
            assert_eq!(
                unsafe { poll_close_set(&mut driver.io_context(), &[late_pointer]) }
                    .expect("late endpoint poll failed"),
                CoreStep::Pending(late_id)
            );
            late.observe(&JobDriverEvent::Terminal {
                source: late_source,
                cause: JobTerminalCause::Eof,
            });
            assert_eq!(
                unsafe { poll_close_set(&mut driver.io_context(), &[late_pointer]) }
                    .expect("terminal-fenced endpoint close failed"),
                CoreStep::Complete
            );
            assert!(matches!(
                driver.io_context().resources().lifecycle(late_resource),
                Ok(ResourceLifecycle::Closed)
            ));

            // A failed join has no endpoint terminal event. Only the explicit
            // failed continuation permits try_close_failed to close its root.
            let (failed_stream, _failed_peer) = UnixStream::pair()?;
            let (mut failed, failed_lease) = registered_endpoint(&mut driver, failed_stream);
            let failed_pointer = &mut *failed as *mut NativeEndpoint;
            let (failed_resource, failed_source) = match &failed.state {
                EndpointState::Open(endpoint) => (endpoint.resource, endpoint.source),
                _ => unreachable!(),
            };
            driver
                .io_context()
                .try_spawn_io_task(
                    TaskMetadata::new(failed_source, IoTaskKind::Pollable),
                    async move {
                        let _lease = failed_lease;
                        panic!("injected endpoint task failure")
                    },
                )
                .unwrap_or_else(|_| panic!("failed to spawn failing endpoint task"));
            assert!(matches!(
                unsafe { begin_close_set(&mut driver.io_context(), &[failed_pointer]) }
                    .expect("failed endpoint close did not begin"),
                CoreStep::Pending(_)
            ));
            timeout(Duration::from_millis(250), driver.wait_for_progress())
                .await
                .expect("failing endpoint task made no progress")?;
            driver.dispatch_io_turn()?;
            assert!(matches!(
                unsafe { poll_close_set(&mut driver.io_context(), &[failed_pointer]) },
                Err(EndpointCloseError::ContinuationFailed(
                    ContinuationFailure::Panicked
                ))
            ));
            assert!(matches!(
                failed.state,
                EndpointState::Failed {
                    retained: None,
                    failure: EndpointFailure::Close(ContinuationFailure::Panicked)
                }
            ));
            assert!(matches!(
                driver.io_context().resources().lifecycle(failed_resource),
                Ok(ResourceLifecycle::Closed)
            ));
            assert!(failed.terminal.is_none());

            // A source may fault before close registration. The late barrier
            // still covers it and must wait for a successful sibling's task
            // and owner terminal fence before either root is closed.
            let (late_failed_stream, _late_failed_peer) = UnixStream::pair()?;
            let (mut late_failed, late_failed_lease) =
                registered_endpoint(&mut driver, late_failed_stream);
            let late_failed_pointer = &mut *late_failed as *mut NativeEndpoint;
            let (late_failed_resource, late_failed_source) = match &late_failed.state {
                EndpointState::Open(endpoint) => (endpoint.resource, endpoint.source),
                _ => unreachable!(),
            };
            let (sibling_stream, _sibling_peer) = UnixStream::pair()?;
            let (mut sibling, sibling_lease) = registered_endpoint(&mut driver, sibling_stream);
            let sibling_pointer = &mut *sibling as *mut NativeEndpoint;
            let (sibling_resource, sibling_source) = match &sibling.state {
                EndpointState::Open(endpoint) => (endpoint.resource, endpoint.source),
                _ => unreachable!(),
            };
            driver
                .io_context()
                .try_spawn_io_task(
                    TaskMetadata::new(late_failed_source, IoTaskKind::Pollable),
                    async move {
                        let _lease = late_failed_lease;
                        panic!("injected pre-registration endpoint failure")
                    },
                )
                .unwrap_or_else(|_| panic!("failed to spawn pre-registration failure"));
            let (release_sibling, sibling_released) = oneshot::channel();
            let sibling_producer =
                ResourceFlowProducer::new(sibling_source, driver.io_context().data_entry());
            driver
                .io_context()
                .try_spawn_io_task(
                    TaskMetadata::new(sibling_source, IoTaskKind::Pollable),
                    async move {
                        let _lease = sibling_lease;
                        let _ = sibling_released.await;
                        IoTaskExit::new(
                            sibling_source,
                            sibling_producer.read_fence(TerminalCause::Eof),
                            sibling_producer.write_fence(TerminalCause::Drained),
                            TaskResiduals::default(),
                        )
                    },
                )
                .unwrap_or_else(|_| panic!("failed to spawn successful sibling"));
            timeout(Duration::from_millis(250), driver.wait_for_progress())
                .await
                .expect("pre-registration failure made no progress")?;
            driver.dispatch_io_turn()?;
            assert!(matches!(
                driver
                    .io_context()
                    .resources()
                    .lifecycle(late_failed_resource),
                Ok(ResourceLifecycle::Faulted(_))
            ));
            let late_failed_step = unsafe {
                begin_close_set(
                    &mut driver.io_context(),
                    &[late_failed_pointer, sibling_pointer],
                )
            }
            .expect("faulted source rejected late close registration");
            assert!(matches!(late_failed_step, CoreStep::Pending(_)));
            release_sibling
                .send(())
                .expect("successful sibling release receiver disappeared");
            timeout(Duration::from_millis(250), driver.wait_for_progress())
                .await
                .expect("successful sibling made no progress")?;
            driver.dispatch_io_turn()?;
            assert!(matches!(
                unsafe {
                    poll_close_set(
                        &mut driver.io_context(),
                        &[late_failed_pointer, sibling_pointer],
                    )
                },
                Ok(CoreStep::Pending(_))
            ));
            assert!(matches!(sibling.state, EndpointState::Closing { .. }));
            sibling.observe(&JobDriverEvent::Terminal {
                source: sibling_source,
                cause: JobTerminalCause::Eof,
            });
            assert!(matches!(
                unsafe {
                    poll_close_set(
                        &mut driver.io_context(),
                        &[late_failed_pointer, sibling_pointer],
                    )
                },
                Err(EndpointCloseError::ContinuationFailed(
                    ContinuationFailure::Panicked
                ))
            ));
            assert!(matches!(
                driver
                    .io_context()
                    .resources()
                    .lifecycle(late_failed_resource),
                Ok(ResourceLifecycle::Closed)
            ));
            assert!(matches!(
                driver.io_context().resources().lifecycle(sibling_resource),
                Ok(ResourceLifecycle::Closed)
            ));

            // A close failure reports the outstanding lease and remains
            // retryable. Releasing the lease permits bounded failed-root close.
            let (leased_stream, _leased_peer) = UnixStream::pair()?;
            let (mut leased, leased_task_lease) = registered_endpoint(&mut driver, leased_stream);
            let leased_pointer = &mut *leased as *mut NativeEndpoint;
            let (leased_resource, leased_source) = match &leased.state {
                EndpointState::Open(endpoint) => (endpoint.resource, endpoint.source),
                _ => unreachable!(),
            };
            let (release_leased, leased_released) = oneshot::channel();
            let leased_producer =
                ResourceFlowProducer::new(leased_source, driver.io_context().data_entry());
            driver
                .io_context()
                .try_spawn_io_task(
                    TaskMetadata::new(leased_source, IoTaskKind::Pollable),
                    async move {
                        let _lease = leased_task_lease;
                        let _ = leased_released.await;
                        IoTaskExit::new(
                            leased_source,
                            leased_producer.read_fence(TerminalCause::Eof),
                            leased_producer.write_fence(TerminalCause::Drained),
                            TaskResiduals::default(),
                        )
                    },
                )
                .unwrap_or_else(|_| panic!("failed to spawn leased endpoint task"));
            assert!(matches!(
                unsafe { begin_close_set(&mut driver.io_context(), &[leased_pointer]) }
                    .expect("failed to begin leased endpoint close"),
                CoreStep::Pending(_)
            ));
            release_leased
                .send(())
                .expect("leased endpoint release receiver disappeared");
            timeout(Duration::from_millis(250), driver.wait_for_progress())
                .await
                .expect("leased endpoint made no progress")?;
            driver.dispatch_io_turn()?;
            let retained_lease = driver
                .io_context()
                .resources()
                .try_lease_tty_restore(leased_resource)
                .expect("failed to retain close-time endpoint lease");
            leased.observe(&JobDriverEvent::Terminal {
                source: leased_source,
                cause: JobTerminalCause::Eof,
            });
            let leased_failure =
                unsafe { poll_close_set(&mut driver.io_context(), &[leased_pointer]) };
            assert!(
                matches!(
                    leased_failure,
                    Err(EndpointCloseError::Resource(
                        ResourceOperationError::InvariantOutstandingLease
                    ))
                ),
                "leased close returned {leased_failure:?}"
            );
            drop(retained_lease);
            assert_eq!(
                unsafe { poll_close_set(&mut driver.io_context(), &[leased_pointer]) }
                    .expect("leased endpoint did not close after lease release"),
                CoreStep::Complete
            );
            assert!(matches!(
                driver.io_context().resources().lifecycle(leased_resource),
                Ok(ResourceLifecycle::Closed)
            ));

            // The caller keeps an open failure until its last lease is
            // released, then the normal close-set API closes the root.
            let (open_failure_stream, _open_failure_peer) = UnixStream::pair()?;
            let (mut open_failure, open_failure_lease) =
                registered_endpoint(&mut driver, open_failure_stream);
            let open_failure_resource = match &open_failure.state {
                EndpointState::Open(endpoint) => endpoint.resource,
                _ => unreachable!(),
            };
            let open_failure_source = driver
                .io_context()
                .resources()
                .source(open_failure_resource)
                .expect("missing open-failure source");
            driver
                .io_context()
                .resources_mut()
                .begin_quiesce(open_failure_resource, QuiesceIntent::Close)
                .expect("failed to quiesce open-failure resource");
            assert!(matches!(
                driver
                    .io_context()
                    .resources_mut()
                    .finish_quiesce(open_failure_resource),
                Err(ResourceOperationError::InvariantOutstandingLease)
            ));
            open_failure.state = EndpointState::Failed {
                retained: Some((open_failure_resource, open_failure_source)),
                failure: EndpointFailure::Open,
            };
            let open_failure_pointer = &mut *open_failure as *mut NativeEndpoint;
            assert!(matches!(
                unsafe { begin_close_set(&mut driver.io_context(), &[open_failure_pointer]) },
                Err(EndpointCloseError::Resource(
                    ResourceOperationError::InvariantOutstandingLease
                ))
            ));
            drop(open_failure_lease);
            assert_eq!(
                unsafe { begin_close_set(&mut driver.io_context(), &[open_failure_pointer]) }
                    .expect("caller-owned open failure did not become closable"),
                CoreStep::Complete
            );
            assert!(matches!(open_failure.state, EndpointState::Closed));
            assert!(matches!(
                driver
                    .io_context()
                    .resources()
                    .lifecycle(open_failure_resource),
                Ok(ResourceLifecycle::Closed)
            ));

            // Fill the endpoint event mailbox before closing. The task cannot
            // publish its terminal event or join until the normal event and I/O
            // drains make room; the caller retains it throughout.
            let (saturated_stream, _saturated_peer) = UnixStream::pair()?;
            let mut saturated = open_endpoint(&mut driver, saturated_stream);
            let saturated_source = saturated
                .source()
                .expect("saturated endpoint has no source");
            let sender = driver.io_context().endpoint_events();
            let mut filled = 0;
            while filled < 128 {
                match sender.try_send(JobDriverEvent::Output {
                    source: saturated_source,
                    bytes: TransitBytes::hold(Vec::new()),
                }) {
                    Ok(()) => filled += 1,
                    Err(mpsc::error::TrySendError::Full(_)) => break,
                    Err(error) => panic!("endpoint event mailbox closed: {error}"),
                }
            }
            assert!(filled > 0, "endpoint event mailbox was not filled");
            let saturated_pointer = &mut *saturated as *mut NativeEndpoint;
            assert!(matches!(
                unsafe {
                    begin_close_set(
                        &mut driver.io_context(),
                        &[saturated_pointer, saturated_pointer],
                    )
                }
                .expect("saturated endpoint close did not begin"),
                CoreStep::Pending(_)
            ));
            let mut saturated_completed = false;
            for _ in 0..16 {
                driver.dispatch_endpoint_turn(|_, event| unsafe {
                    if (*saturated_pointer).is_source(endpoint_event_source(&event)) {
                        (*saturated_pointer).observe(&event);
                    }
                });
                driver.dispatch_io_turn()?;
                if unsafe { poll_close_set(&mut driver.io_context(), &[saturated_pointer]) }
                    .expect("saturated endpoint close failed")
                    == CoreStep::Complete
                {
                    saturated_completed = true;
                    break;
                }
                timeout(Duration::from_millis(250), driver.wait_for_progress())
                    .await
                    .expect("saturated endpoint made no progress")?;
            }
            assert!(saturated_completed, "saturated endpoint was not closed");
            assert!(matches!(saturated.state, EndpointState::Closed));
            driver.shutdown().await
        })?
    }

    #[test]
    fn open_admission_failures_roll_back_and_allow_retry() {
        run_isolated_child(OPEN_ADMISSION_CHILD_ENV, OPEN_ADMISSION_CHILD_TEST);
    }

    #[test]
    fn open_admission_rollback_and_retry_child() -> io::Result<()> {
        if std::env::var_os(OPEN_ADMISSION_CHILD_ENV).is_none() {
            return Ok(());
        }

        const RETRY_PROBE: &[u8] = b"native endpoint retry";

        run_role(|| async {
            let mut driver = RoleDriver::start()?;
            let baseline_tasks = driver.io_context().resources().tracked_task_count();
            let mut byte = [0; 1];

            // Registration rejects the endpoint before any runtime state
            // exists. `open` owns the returned descriptor and must close it.
            let (registration_stream, mut registration_peer) = UnixStream::pair()?;
            let mut registration = pending_endpoint(registration_stream);
            driver
                .io_context()
                .resources_mut()
                .fail_next_admission_for_test(AdmissionStage::Registration);
            registration.open(&mut driver.io_context());
            assert_open_failure_is_retired(&mut driver, &mut registration, baseline_tasks);
            assert_eq!(
                registration_peer.read(&mut byte)?,
                0,
                "rejected registration leaked its descriptor"
            );

            // A registered descriptor whose class has no pollable lease fails
            // at `try_lease_pollable`, so the rollback starts from a live root.
            let mut lease = pending_endpoint_fd(OwnedFd::from(File::open("/dev/null")?));
            lease.open(&mut driver.io_context());
            assert_open_failure_is_retired(&mut driver, &mut lease, baseline_tasks);

            // Task admission fails last, after the pollable lease exists. The
            // rejected transport future is dropped, which returns that lease;
            // otherwise the root could not reach `Closed` below.
            let (task_stream, mut task_peer) = UnixStream::pair()?;
            let mut task = pending_endpoint(task_stream);
            driver
                .io_context()
                .resources_mut()
                .fail_next_admission_for_test(AdmissionStage::TaskReservation);
            task.open(&mut driver.io_context());
            assert_open_failure_is_retired(&mut driver, &mut task, baseline_tasks);
            assert_eq!(
                task_peer.read(&mut byte)?,
                0,
                "rejected task admission leaked its descriptor"
            );

            // After the three rollbacks a fresh endpoint still opens, runs a
            // real reading task, and gives root, task and lease back through
            // the ordinary close barrier.
            let (retry_stream, mut retry_peer) = UnixStream::pair()?;
            let mut retry = open_endpoint(&mut driver, retry_stream);
            let retry_pointer = &mut *retry as *mut NativeEndpoint;
            assert_eq!(
                driver.io_context().resources().tracked_task_count(),
                baseline_tasks + 1,
                "retried open did not admit its task"
            );
            retry_peer.write_all(RETRY_PROBE)?;
            drive_ingress(&mut driver, retry_pointer, RETRY_PROBE).await?;
            assert!(matches!(
                unsafe { begin_close_set(&mut driver.io_context(), &[retry_pointer]) }
                    .expect("retried endpoint close did not begin"),
                CoreStep::Pending(_)
            ));
            drive_close(&mut driver, &[retry_pointer]).await?;
            assert!(matches!(retry.state, EndpointState::Closed));
            assert_eq!(
                driver.io_context().resources().tracked_task_count(),
                baseline_tasks,
                "closed endpoint left its task tracked"
            );
            assert_eq!(
                retry_peer.read(&mut byte)?,
                0,
                "closed endpoint leaked its descriptor"
            );

            driver.shutdown().await
        })?
    }
}
