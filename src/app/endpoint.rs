//! Owner-side state for a native bidirectional endpoint (pane PTY, pipe-pane
//! socketpair, control client descriptor), replacing the legacy bufferevent
//! for WP7 owners.
//!
//! The endpoint's I/O is fused into the role core: no task owns it. The
//! endpoint keeps its own reactor registration and polls it with a waker that
//! carries nothing but its identity; waking only queues that identity and
//! wakes the role. The core then services the queued endpoints, reading
//! straight into `ingress` -- the buffer the owner consumes -- and writing out
//! of the endpoint's own output buffer.
//!
//! Model owners retain endpoint handles through close completion. Creation
//! records the descriptor; owner lifecycle pumps open it with an `IoContext`.

use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::task::{Context, Poll, Wake, Waker, ready};

use tokio::io::unix::AsyncFd;

use nix::fcntl::{FcntlArg, OFlag, fcntl};

use crate::app::driver::{ContinuationRegistrationError, CoreStep, IoContext, RoleDriver};
use crate::process::job_driver::{JOB_READ_QUANTUM, JobTerminalCause, terminal_from_error};
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{
    FdLease, ModelLink, PollableTaskResource, QuiesceIntent, QuiesceOutcome, ResourceLifecycle,
    ResourceOperationError, UnregisteredResource,
};
use crate::runtime::witness::Descriptor;

/// What servicing an endpoint reports to its owner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EndpointEvent {
    /// New bytes were appended to `ingress`.
    Output,
    /// The descriptor took `bytes` more of the queued output -- or, with
    /// `bytes` 0, became writable after `request_writable` asked for it.
    WriteProgress {
        bytes: usize,
    },
    /// The endpoint stopped on EOF or an I/O failure. It is always the last
    /// event: bytes read before it were already reported as `Output`.
    Terminal {
        cause: JobTerminalCause,
    },
}

/// Fused resources that asked to be serviced, oldest first. Each one is queued
/// at most once; the role polls the queue and services what it holds. Endpoints
/// and IPC peers each have a queue of their own.
#[derive(Default)]
pub(crate) struct EndpointReadyQueue {
    state: Mutex<ReadyState>,
}

#[derive(Default)]
struct ReadyState {
    ready: VecDeque<Arc<EndpointWaker>>,
    role: Option<Waker>,
}

impl EndpointReadyQueue {
    /// The waker the resource `source` polls its registration with.
    pub(crate) fn waker(self: &Arc<Self>, source: ResourceEpoch) -> Waker {
        Waker::from(Arc::new(EndpointWaker {
            source,
            queued: AtomicBool::new(false),
            queue: Arc::downgrade(self),
        }))
    }

    fn lock(&self) -> MutexGuard<'_, ReadyState> {
        // Nothing panics while holding the lock, and a queue of identities is
        // valid in any state a panic could have left it in.
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn push(&self, endpoint: Arc<EndpointWaker>) {
        let role = {
            let mut state = self.lock();
            state
                .ready
                .push_back(endpoint);
            state
                .role
                .take()
        };
        if let Some(role) = role {
            role.wake();
        }
    }

    /// Ready while any endpoint is queued; otherwise the role waits for the
    /// next endpoint to queue itself.
    pub(crate) fn poll_ready(&self, context: &mut Context<'_>) -> Poll<()> {
        let mut state = self.lock();
        if !state
            .ready
            .is_empty()
        {
            return Poll::Ready(());
        }
        state.role = Some(
            context
                .waker()
                .clone(),
        );
        Poll::Pending
    }

    pub(crate) fn len(&self) -> usize {
        self.lock()
            .ready
            .len()
    }

    /// Take the oldest queued endpoint. From here on it may queue itself again.
    pub(crate) fn pop(&self) -> Option<ResourceEpoch> {
        let endpoint = self
            .lock()
            .ready
            .pop_front()?;
        endpoint
            .queued
            .store(false, Ordering::Release);
        Some(endpoint.source)
    }
}

/// The waker an endpoint polls its registration with. It never touches the
/// core: waking queues the endpoint's identity once and wakes the role.
struct EndpointWaker {
    source: ResourceEpoch,
    queued: AtomicBool,
    // Weak, so a queued waker and the queue holding it do not keep each other.
    queue: Weak<EndpointReadyQueue>,
}

impl Wake for EndpointWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        if self
            .queued
            .swap(true, Ordering::AcqRel)
        {
            return;
        }
        if let Some(queue) = self
            .queue
            .upgrade()
        {
            queue.push(Arc::clone(self));
        }
    }
}

struct OpenEndpoint {
    resource: ResourceId,
    source: ResourceEpoch,
    registration: PollableTaskResource,
    waker: Waker,
}

enum EndpointState {
    Pending {
        /// Carries its own census witness, so the descriptor is counted from
        /// the moment the endpoint takes it -- before any resource root exists
        /// to be asked about it.
        fd: Descriptor<OwnedFd>,
        model: ModelLink,
    },
    Open(OpenEndpoint),
    /// Close dropped the registration but could not retire the root yet (a
    /// lease elsewhere still pins it); `poll_close_set` retries.
    Closing {
        resource: ResourceId,
        source: ResourceEpoch,
    },
    Closed,
    /// `open` failed. `retained` is a root it could not retire yet.
    Failed {
        retained: Option<(ResourceId, ResourceEpoch)>,
    },
}

#[derive(Debug)]
pub(crate) enum EndpointCloseError {
    NullEndpoint,
    InvalidState,
    ContinuationRegistration(ContinuationRegistrationError),
    Resource(ResourceOperationError),
}

impl From<ResourceOperationError> for EndpointCloseError {
    fn from(error: ResourceOperationError) -> Self {
        Self::Resource(error)
    }
}

/// Output accepted by `write` that the descriptor has not taken yet (upstream:
/// the bufferevent output evbuffer).
#[derive(Default)]
struct Outgoing {
    bytes: Vec<u8>,
    written: usize,
}

impl Outgoing {
    fn pending(&self) -> &[u8] {
        &self.bytes[self.written..]
    }

    fn push(&mut self, bytes: &[u8]) {
        self.bytes
            .extend_from_slice(bytes);
    }

    /// Forget what the descriptor took. A drained buffer gives its storage
    /// back, as a written chunk used to; otherwise the written prefix is only
    /// compacted away once it is at least as long as the rest, so the copy
    /// stays amortised.
    fn advance(&mut self, written: usize) {
        self.written += written;
        if self.written
            == self
                .bytes
                .len()
        {
            *self = Self::default();
        } else if self.written
            >= self
                .bytes
                .len()
                - self.written
        {
            self.bytes
                .drain(..self.written);
            self.written = 0;
        }
    }
}

pub(crate) struct NativeEndpoint {
    state: EndpointState,
    outgoing: Outgoing,
    // Upstream keeps bytes queued while EV_WRITE is disabled.
    write_enabled: bool,
    // The owner asked for a write callback: upstream enables EV_WRITE and
    // libevent calls back once the descriptor is writable, or after a write.
    writable_requested: bool,
    // Upstream EV_READ: a pane owner disables it after consuming a read and
    // enables it again once maintenance allows more.
    read_enabled: bool,
    pub(crate) ingress: Vec<u8>,
    pub(crate) terminal: Option<JobTerminalCause>,
}

/// Opaque handle stored in the `#[repr(C)]` owners; see `JobHandle`.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct EndpointHandle(*mut core::ffi::c_void);

impl EndpointHandle {
    pub const NULL: Self = Self(ptr::null_mut());

    pub(crate) fn new(endpoint: *mut NativeEndpoint) -> Self {
        Self(endpoint.cast())
    }

    pub(crate) fn get(self) -> *mut NativeEndpoint {
        self.0
            .cast()
    }

    pub fn is_null(self) -> bool {
        self.0
            .is_null()
    }
}

impl NativeEndpoint {
    /// Borrow the descriptor while this endpoint still owns or registers it.
    pub(crate) fn descriptor(&self) -> Option<BorrowedFd<'_>> {
        match &self.state {
            EndpointState::Pending {
                fd,
                ..
            } => Some(
                fd.get()
                    .as_fd(),
            ),
            EndpointState::Open(endpoint) => Some(
                endpoint
                    .registration
                    .as_fd(),
            ),
            _ => None,
        }
    }

    /// Take ownership of `fd`; the endpoint is opened by the next server loop
    /// turn. Writes before that are queued.
    pub(crate) fn create(fd: OwnedFd, model: ModelLink, read_enabled: bool, write_enabled: bool) -> *mut Self {
        if let Ok(current) = fcntl(&fd, FcntlArg::F_GETFL) {
            let flags = OFlag::from_bits_retain(current) | OFlag::O_NONBLOCK;
            let _ = fcntl(&fd, FcntlArg::F_SETFL(flags));
        }
        Box::into_raw(Box::new(Self::pending(Descriptor::owned(fd), model, read_enabled, write_enabled)))
    }

    fn pending(fd: Descriptor<OwnedFd>, model: ModelLink, read_enabled: bool, write_enabled: bool) -> Self {
        Self {
            state: EndpointState::Pending {
                fd,
                model,
            },
            outgoing: Outgoing::default(),
            write_enabled,
            writable_requested: false,
            read_enabled,
            ingress: Vec::new(),
            terminal: None,
        }
    }

    pub(crate) fn open(&mut self, io: &mut IoContext<'_>) {
        if !matches!(self.state, EndpointState::Pending { .. }) {
            return;
        }
        let EndpointState::Pending {
            fd,
            model,
        } = std::mem::replace(
            &mut self.state,
            EndpointState::Failed {
                retained: None,
            },
        )
        else {
            return;
        };
        let failed = JobTerminalCause::Failed(io::ErrorKind::Other, None);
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
        let Ok(registration) = io
            .resources()
            .try_register_polled(resource)
        else {
            self.retain_open_failure(io, resource, source);
            self.terminal = Some(failed);
            return;
        };
        self.state = EndpointState::Open(OpenEndpoint {
            resource,
            source,
            registration,
            waker: io
                .endpoint_ready()
                .waker(source),
        });
        // Only a service polls the registration, and polling is what arms its
        // readiness waker, so an endpoint with work to do asks for one now.
        if self.read_enabled || self.wants_write() || self.writable_requested {
            self.request_service();
        }
    }

    fn retain_open_failure(&mut self, io: &mut IoContext<'_>, resource: ResourceId, source: ResourceEpoch) {
        let retained = retire_root(io, resource, source)
            .is_err()
            .then_some((resource, source));
        self.state = EndpointState::Failed {
            retained,
        };
    }

    pub(crate) fn source(&self) -> Option<ResourceEpoch> {
        match &self.state {
            EndpointState::Open(endpoint) => Some(endpoint.source),
            EndpointState::Closing {
                source,
                ..
            } => Some(*source),
            _ => None,
        }
    }

    pub(crate) fn is_source(&self, source: ResourceEpoch) -> bool {
        self.source() == Some(source)
    }

    pub(crate) fn write(&mut self, bytes: &[u8]) {
        if bytes.is_empty()
            || self
                .terminal
                .is_some()
            || !matches!(self.state, EndpointState::Pending { .. } | EndpointState::Open(_))
        {
            return;
        }
        self.outgoing
            .push(bytes);
        if self.write_enabled {
            self.request_service();
        }
    }

    pub(crate) fn set_write_enabled(&mut self, enabled: bool) {
        if !matches!(self.state, EndpointState::Pending { .. } | EndpointState::Open(_)) {
            return;
        }
        self.write_enabled = enabled;
        if self.wants_write() {
            self.request_service();
        }
    }

    /// Report a `WriteProgress` once the descriptor is writable, as upstream
    /// enabling EV_WRITE earns a write callback. Queued output answers through
    /// its own write progress instead.
    pub(crate) fn request_writable(&mut self) {
        if self
            .terminal
            .is_some()
            || !matches!(self.state, EndpointState::Pending { .. } | EndpointState::Open(_))
        {
            return;
        }
        self.writable_requested = true;
        self.request_service();
    }

    fn wants_write(&self) -> bool {
        self.write_enabled
            && !self
                .outgoing
                .pending()
                .is_empty()
    }

    /// Bytes queued but not yet written to the descriptor (upstream:
    /// EVBUFFER_LENGTH(bufferevent output)).
    pub(crate) fn pending_write_bytes(&self) -> usize {
        self.outgoing
            .pending()
            .len()
    }

    /// Report what this endpoint owns: the output the descriptor has not taken,
    /// the ingress its owner has not consumed, and -- before it opens -- the
    /// descriptor it was created with, which carries its own witness.
    #[cfg(any(test, soma_internal_resource_probe))]
    pub(crate) fn census(&self, census: &mut crate::runtime::census::ResourceCensus) {
        census.add_payload(
            self.outgoing
                .pending()
                .len(),
            self.outgoing
                .bytes
                .capacity(),
        );
        census.add_payload(
            self.ingress
                .len(),
            self.ingress
                .capacity(),
        );
    }

    pub(crate) fn set_read_enabled(&mut self, enabled: bool) {
        let was_enabled = std::mem::replace(&mut self.read_enabled, enabled);
        // Readiness that is already set raises no new edge, so the read this
        // permits must be asked for here or it could wait forever.
        if enabled
            && !was_enabled
            && self
                .terminal
                .is_none()
        {
            self.request_service();
        }
    }

    fn request_service(&self) {
        if let EndpointState::Open(endpoint) = &self.state {
            endpoint
                .waker
                .wake_by_ref();
        }
    }

    /// This endpoint's share of one dispatch turn: at most one write attempt,
    /// then at most one read, straight into `ingress`. The write-side event
    /// comes first; a terminal event is always last.
    ///
    /// A `WouldBlock`, or a short read or write, clears readiness and re-arms
    /// the waker. A direction that is still ready after making progress queues
    /// the endpoint for the next turn instead of going again now: the owner
    /// consumes a read before the next one happens.
    pub(crate) fn service(&mut self) -> [Option<EndpointEvent>; 2] {
        let EndpointState::Open(endpoint) = &self.state else {
            return [None, None];
        };
        if self
            .terminal
            .is_some()
        {
            return [None, None];
        }
        let mut context = Context::from_waker(&endpoint.waker);
        let registration = &endpoint
            .registration
            .registration;
        let mut again = false;

        // Step 1: one write attempt out of the queued output or, with nothing
        // queued, the writable callback the owner asked for.
        let write = if self.write_enabled
            && !self
                .outgoing
                .pending()
                .is_empty()
        {
            poll_write(
                registration,
                &mut context,
                self.outgoing
                    .pending(),
            )
        } else if self.writable_requested {
            registration
                .poll_write_ready(&mut context)
                .map_ok(|_| 0)
        } else {
            Poll::Pending
        };
        let write_event = match write {
            Poll::Pending => None,
            Poll::Ready(Ok(bytes)) => {
                self.writable_requested = false;
                self.outgoing
                    .advance(bytes);
                // Still ready after a full write: go again next turn. After a
                // short one the readiness is cleared and this arms the waker.
                if !self
                    .outgoing
                    .pending()
                    .is_empty()
                {
                    again |= registration
                        .poll_write_ready(&mut context)
                        .is_ready();
                }
                Some(EndpointEvent::WriteProgress {
                    bytes,
                })
            }
            Poll::Ready(Err(error)) if error.kind() == io::ErrorKind::Interrupted => {
                again = true;
                None
            }
            Poll::Ready(Err(error)) => {
                let cause = terminal_from_error(&error);
                self.terminal = Some(cause);
                return [
                    Some(EndpointEvent::Terminal {
                        cause,
                    }),
                    None,
                ];
            }
        };

        // Step 2: one read into the owner's buffer.
        let read = if self.read_enabled {
            poll_read(registration, &mut context, &mut self.ingress)
        } else {
            Poll::Pending
        };
        let read_event = match read {
            Poll::Pending => None,
            Poll::Ready(Ok(0)) => Some(self.stop(JobTerminalCause::Eof)),
            Poll::Ready(Ok(_)) => {
                again |= registration
                    .poll_read_ready(&mut context)
                    .is_ready();
                Some(EndpointEvent::Output)
            }
            Poll::Ready(Err(error)) if error.kind() == io::ErrorKind::Interrupted => {
                again = true;
                None
            }
            // A PTY master reports its slave's last close as EIO once the tail
            // has been read.
            Poll::Ready(Err(error)) if error.raw_os_error() == Some(rustix::io::Errno::IO.raw_os_error()) => {
                Some(self.stop(JobTerminalCause::Eof))
            }
            Poll::Ready(Err(error)) => Some(self.stop(terminal_from_error(&error))),
        };

        if again
            && self
                .terminal
                .is_none()
        {
            self.request_service();
        }
        [write_event, read_event]
    }

    fn stop(&mut self, cause: JobTerminalCause) -> EndpointEvent {
        self.terminal = Some(cause);
        EndpointEvent::Terminal {
            cause,
        }
    }

    fn try_close_open_failure(&mut self, io: &mut IoContext<'_>) -> Result<(), EndpointCloseError> {
        let EndpointState::Failed {
            retained,
        } = self.state
        else {
            return Ok(());
        };
        if let Some((resource, source)) = retained {
            retire_root(io, resource, source)?;
        }
        self.state = EndpointState::Closed;
        Ok(())
    }
}

/// Wait for write readiness, then make one write attempt.
fn poll_write(
    registration: &AsyncFd<FdLease>,
    context: &mut Context<'_>,
    bytes: &[u8],
) -> Poll<io::Result<usize>> {
    loop {
        let mut ready = ready!(registration.poll_write_ready(context))?;
        let attempt = ready.try_io(|descriptor| {
            let written = rustix::io::write(descriptor.get_ref(), bytes)?;
            if written == 0 {
                return Err(io::Error::new(io::ErrorKind::WriteZero, "endpoint write made no progress"));
            }
            Ok(written)
        });
        // `Err` is a WouldBlock that cleared the readiness; polling again
        // arms the waker unless a new edge has already arrived.
        if let Ok(result) = attempt {
            // A short write means the descriptor is full for now, as Tokio's
            // own streams assume: the next write waits for writability instead
            // of spending a dispatch turn to learn about EAGAIN.
            if matches!(result, Ok(written) if written < bytes.len()) {
                ready.clear_ready();
            }
            return Poll::Ready(result);
        }
    }
}

/// Wait for read readiness, then read at most one quantum into the spare
/// capacity of `ingress`, without zeroing it first.
fn poll_read(
    registration: &AsyncFd<FdLease>,
    context: &mut Context<'_>,
    ingress: &mut Vec<u8>,
) -> Poll<io::Result<usize>> {
    loop {
        let mut ready = ready!(registration.poll_read_ready(context))?;
        ingress.reserve(JOB_READ_QUANTUM);
        let attempt = ready.try_io(|descriptor| {
            let spare = &mut ingress.spare_capacity_mut()[..JOB_READ_QUANTUM];
            let (filled, _) = rustix::io::read(descriptor.get_ref(), spare)?;
            let read = filled.len();
            // SAFETY: the kernel initialised the first `read` bytes of the
            // spare capacity, which is exactly the range the length now covers.
            unsafe { ingress.set_len(ingress.len() + read) };
            Ok(read)
        });
        if let Ok(result) = attempt {
            // A short read drained what the descriptor had; more data raises a
            // new edge, so the next read waits for it instead of an EAGAIN.
            if matches!(result, Ok(read) if read != 0 && read < JOB_READ_QUANTUM) {
                ready.clear_ready();
            }
            return Poll::Ready(result);
        }
    }
}

/// Retire a root this endpoint no longer holds a registration on.
fn retire_root(
    io: &mut IoContext<'_>,
    resource: ResourceId,
    source: ResourceEpoch,
) -> Result<(), EndpointCloseError> {
    let lifecycle = io
        .resources()
        .lifecycle(resource)?;
    if lifecycle == ResourceLifecycle::Closed {
        return Ok(());
    }
    if io
        .resources()
        .source(resource)?
        != source
    {
        return Err(ResourceOperationError::MissingResource.into());
    }
    match lifecycle {
        ResourceLifecycle::Faulted(_) => {
            return Ok(io
                .resources_mut()
                .try_close_failed(resource)?);
        }
        ResourceLifecycle::Active => io
            .resources_mut()
            .begin_quiesce(resource, QuiesceIntent::Close)?,
        ResourceLifecycle::Quiescing(QuiesceIntent::Close) => {}
        _ => return Err(EndpointCloseError::InvalidState),
    }
    match io
        .resources_mut()
        .finish_quiesce(resource)?
    {
        QuiesceOutcome::Closed => Ok(()),
        _ => Err(ResourceOperationError::WrongResourceKind.into()),
    }
}

fn unique_endpoint_pointers(
    endpoints: &[*mut NativeEndpoint],
) -> Result<Vec<*mut NativeEndpoint>, EndpointCloseError> {
    let mut unique = Vec::new();
    unique
        .try_reserve_exact(endpoints.len())
        .map_err(|_| {
            EndpointCloseError::ContinuationRegistration(ContinuationRegistrationError::StorageUnavailable)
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

/// Close a set of endpoints together. `endpoints` may contain the same pointer
/// more than once (the control `-CC` case); duplicates are removed before any
/// mutable reference is formed, and every open endpoint is validated before
/// any of them is touched.
///
/// Fused I/O has no task to join, so the close completes here: dropping an
/// open endpoint's registration ends its reads and writes -- output the
/// descriptor has not taken is dropped, as the task close dropped it -- and
/// its root is retired. A root that cannot be retired yet leaves the endpoint
/// `Closing` and the error is returned; `poll_close_set` retries it.
pub(crate) unsafe fn begin_close_set(
    io: &mut IoContext<'_>,
    endpoints: &[*mut NativeEndpoint],
) -> Result<CoreStep, EndpointCloseError> {
    let endpoints = unique_endpoint_pointers(endpoints)?;
    for (index, &pointer) in endpoints
        .iter()
        .enumerate()
    {
        let EndpointState::Open(endpoint) = &(*pointer).state else {
            continue;
        };
        let lifecycle = io
            .resources()
            .lifecycle(endpoint.resource)?;
        let shares_root = endpoints[..index].iter().any(|&other| {
            matches!(&(*other).state, EndpointState::Open(other) if other.resource == endpoint.resource)
        });
        if io
            .resources()
            .source(endpoint.resource)?
            != endpoint.source
            || !matches!(lifecycle, ResourceLifecycle::Active | ResourceLifecycle::Faulted(_))
            || shares_root
        {
            return Err(EndpointCloseError::InvalidState);
        }
    }

    for &pointer in &endpoints {
        let state = &mut (*pointer).state;
        *state = match std::mem::replace(state, EndpointState::Closed) {
            EndpointState::Pending {
                ..
            } => EndpointState::Closed,
            EndpointState::Open(endpoint) => EndpointState::Closing {
                resource: endpoint.resource,
                source: endpoint.source,
            },
            other => other,
        };
    }
    poll_close_set(io, &endpoints)
}

/// Finish a close started by `begin_close_set`: retire every root that is
/// still pending. Callers retain every endpoint until this returns `Complete`.
pub(crate) unsafe fn poll_close_set(
    io: &mut IoContext<'_>,
    endpoints: &[*mut NativeEndpoint],
) -> Result<CoreStep, EndpointCloseError> {
    let endpoints = unique_endpoint_pointers(endpoints)?;
    for &pointer in &endpoints {
        (*pointer).try_close_open_failure(io)?;
        match (*pointer).state {
            EndpointState::Closing {
                resource,
                source,
            } => {
                retire_root(io, resource, source)?;
                (*pointer).state = EndpointState::Closed;
            }
            EndpointState::Closed => {}
            EndpointState::Pending {
                ..
            }
            | EndpointState::Open(_)
            | EndpointState::Failed {
                ..
            } => {
                return Err(EndpointCloseError::InvalidState);
            }
        }
    }
    Ok(CoreStep::Complete)
}

/// Visit every endpoint a model owner holds: pane PTY and pipe endpoints, then
/// control read and write endpoints. A `-CC` client's shared endpoint is
/// visited once per handle. `visit` returns `true` to stop.
pub(crate) unsafe fn visit_owned_endpoints(
    io: &mut IoContext<'_>,
    mut visit: impl FnMut(*mut NativeEndpoint) -> bool,
) {
    let (clients, panes) = io
        .model_handle()
        .with_registry(|registry| (registry.client_pointers(), registry.pane_pointers()));
    for pane in panes {
        for handle in [(*pane).endpoint, (*pane).pipe_endpoint] {
            if !handle.is_null() && visit(handle.get()) {
                return;
            }
        }
    }
    for client in clients {
        let control = (*client).control_state;
        if control.is_null() {
            continue;
        }
        for handle in [(*control).read_endpoint, (*control).write_endpoint] {
            if !handle.is_null() && visit(handle.get()) {
                return;
            }
        }
    }
}

/// Service the endpoints whose readiness queued them and route what each one
/// reported to its owner (pane PTY, pipe-pane, control).
pub(crate) fn endpoint_dispatch(driver: &mut RoleDriver) {
    // SAFETY: registry owners retain their endpoints through close completion.
    driver.dispatch_endpoint_turn(|io, source| unsafe {
        let mut found = None;
        visit_owned_endpoints(io, |endpoint| {
            let matched = (*endpoint).is_source(source);
            if matched {
                found = Some(endpoint);
            }
            matched
        });
        // An endpoint closed and freed after it was queued has no owner left.
        let Some(endpoint) = found else {
            return;
        };
        for event in (*endpoint)
            .service()
            .into_iter()
            .flatten()
        {
            if crate::mux::window::window_pane_endpoint_event(io, source, &event) {
                continue;
            }
            if crate::command::cmd_pipe_pane::pipe_pane_endpoint_event(io, source, &event) {
                continue;
            }
            crate::control::control_endpoint_event(io, source, &event);
        }
    });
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

    use tokio::time::timeout;

    use super::*;
    use crate::app::driver::run_role;
    use crate::runtime::io::AdmissionStage;
    use crate::runtime::witness::{LiveCounts, live_counts};

    const CLOSE_PROTOCOL_CHILD_ENV: &str = "SOMA_WP7_ENDPOINT_CLOSE_CHILD";
    const CLOSE_PROTOCOL_CHILD_TEST: &str =
        "app::endpoint::tests::close_protocol_pending_barriers_and_failures_child";
    const OPEN_ADMISSION_CHILD_ENV: &str = "SOMA_WP8_ENDPOINT_OPEN_ADMISSION_CHILD";
    const OPEN_ADMISSION_CHILD_TEST: &str = "app::endpoint::tests::open_admission_rollback_and_retry_child";
    const FUSED_IO_CHILD_ENV: &str = "SOMA_ENDPOINT_FUSED_IO_CHILD";
    const FUSED_IO_CHILD_TEST: &str = "app::endpoint::tests::fused_io_child";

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
        NativeEndpoint::pending(Descriptor::owned(fd), ModelLink::Role, true, true)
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

    fn open_resource(endpoint: &NativeEndpoint) -> ResourceId {
        match &endpoint.state {
            EndpointState::Open(endpoint) => endpoint.resource,
            _ => panic!("endpoint is not open"),
        }
    }

    /// Run one endpoint dispatch turn and return what `endpoint` reported.
    fn service_turn(driver: &mut RoleDriver, endpoint: *mut NativeEndpoint) -> Vec<EndpointEvent> {
        let mut events = Vec::new();
        driver.dispatch_endpoint_turn(|_, source| unsafe {
            if (*endpoint).is_source(source) {
                events.extend(
                    (*endpoint)
                        .service()
                        .into_iter()
                        .flatten(),
                );
            }
        });
        events
    }

    /// Whether the role has nothing to do for a while: no endpoint is queued
    /// and no readiness arrives.
    async fn stays_idle(driver: &mut RoleDriver) -> bool {
        timeout(Duration::from_millis(50), driver.wait_for_progress())
            .await
            .is_err()
    }

    /// Wait for the role and serve turns until `endpoint` reports something.
    async fn next_events(
        driver: &mut RoleDriver,
        endpoint: *mut NativeEndpoint,
    ) -> io::Result<Vec<EndpointEvent>> {
        for _ in 0..16 {
            timeout(Duration::from_millis(250), driver.wait_for_progress())
                .await
                .expect("endpoint made no progress")?;
            let events = service_turn(driver, endpoint);
            if !events.is_empty() {
                return Ok(events);
            }
        }
        panic!("endpoint reported nothing within bounded turns");
    }

    /// Read with the gate left open until `ingress` holds exactly `expected`.
    async fn read_until(
        driver: &mut RoleDriver,
        endpoint: *mut NativeEndpoint,
        expected: &[u8],
    ) -> io::Result<()> {
        while unsafe {
            (*endpoint)
                .ingress
                .len()
        } < expected.len()
        {
            assert_eq!(next_events(driver, endpoint).await?, [EndpointEvent::Output]);
        }
        assert_eq!(
            unsafe {
                (*endpoint)
                    .ingress
                    .as_slice()
            },
            expected
        );
        Ok(())
    }

    /// The witnessed descriptor resources: roots, leases, descriptors and
    /// reactor registrations. A closed endpoint must give every one back.
    fn descriptor_counts(counts: LiveCounts) -> [usize; 4] {
        [counts.roots, counts.leases, counts.descriptors, counts.registrations]
    }

    /// Every `NativeEndpoint::open` admission failure owes the owner the same
    /// state, whichever step rejected it: the io failure is preserved, the
    /// root is retired, and the ordinary close set retires the endpoint.
    fn assert_open_failure_is_retired(driver: &mut RoleDriver, endpoint: &mut NativeEndpoint) {
        assert!(
            matches!(endpoint.terminal, Some(JobTerminalCause::Failed(io::ErrorKind::Other, None))),
            "open failure did not preserve a terminal failure cause"
        );
        // `retained: None` is only reachable through a completed retirement,
        // so the root descriptor was really closed rather than parked.
        assert!(matches!(
            endpoint.state,
            EndpointState::Failed {
                retained: None
            }
        ));

        let pointer = endpoint as *mut NativeEndpoint;
        assert_eq!(
            unsafe { begin_close_set(&mut driver.io_context(), &[pointer]) }
                .expect("failed open was not closable through the normal close set"),
            CoreStep::Complete
        );
        assert!(matches!(endpoint.state, EndpointState::Closed));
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
            let baseline = descriptor_counts(live_counts());
            let mut byte = [0; 1];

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
            assert_eq!(pending_peer.read(&mut byte)?, 0);

            // Open endpoints have no task to join: the set closes at once,
            // deduplicated, and output the descriptor never took is dropped
            // with the registration instead of being flushed on close.
            let (open_stream, mut open_peer) = UnixStream::pair()?;
            let mut open = open_endpoint(&mut driver, open_stream);
            let (sibling_stream, mut sibling_peer) = UnixStream::pair()?;
            let mut sibling = open_endpoint(&mut driver, sibling_stream);
            let open_pointer = &mut *open as *mut NativeEndpoint;
            let sibling_pointer = &mut *sibling as *mut NativeEndpoint;
            let open_root = open_resource(&open);
            let sibling_root = open_resource(&sibling);
            open.write(b"never serviced");
            let unwritten = open.pending_write_bytes();
            assert_eq!(unwritten, b"never serviced".len());
            assert_eq!(
                unsafe {
                    begin_close_set(&mut driver.io_context(), &[open_pointer, sibling_pointer, open_pointer])
                }
                .expect("open endpoint close failed"),
                CoreStep::Complete
            );
            for (endpoint, root) in [(&open, open_root), (&sibling, sibling_root)] {
                assert!(matches!(endpoint.state, EndpointState::Closed));
                assert!(
                    endpoint
                        .source()
                        .is_none()
                );
                assert!(matches!(
                    driver
                        .io_context()
                        .resources()
                        .lifecycle(root),
                    Ok(ResourceLifecycle::Closed)
                ));
            }
            open.write(b"late admission");
            assert_eq!(open.pending_write_bytes(), unwritten);
            assert_eq!(open_peer.read(&mut byte)?, 0, "close flushed or leaked");
            assert_eq!(sibling_peer.read(&mut byte)?, 0);
            // Both were still queued from `open`; a turn finds them closed.
            assert!(service_turn(&mut driver, open_pointer).is_empty());
            assert_eq!(
                unsafe { poll_close_set(&mut driver.io_context(), &[open_pointer]) }
                    .expect("closed endpoint poll failed"),
                CoreStep::Complete
            );

            // A root pinned by an outstanding lease cannot be retired. The
            // endpoint stays Closing, the failure is reported, and the retry
            // after the lease is released closes the now faulted root.
            let (pinned_stream, mut pinned_peer) = UnixStream::pair()?;
            pinned_stream.set_nonblocking(true)?;
            let mut io = driver.io_context();
            let pinned_root = io
                .resources_mut()
                .try_register(UnregisteredResource::fd(OwnedFd::from(pinned_stream)), ModelLink::Role)
                .expect("failed to register pinned endpoint root");
            let pinned_source = io
                .resources()
                .source(pinned_root)
                .expect("pinned endpoint root has no source");
            io.resources_mut()
                .begin_quiesce(pinned_root, QuiesceIntent::Close)
                .expect("failed to quiesce pinned endpoint root");
            let pin = io
                .resources()
                .try_lease_tty_restore(pinned_root)
                .expect("failed to pin endpoint root");
            let mut pinned = Box::new(NativeEndpoint {
                state: EndpointState::Closing {
                    resource: pinned_root,
                    source: pinned_source,
                },
                ..pending_endpoint(UnixStream::pair()?.0)
            });
            let pinned_pointer = &mut *pinned as *mut NativeEndpoint;
            assert!(matches!(
                unsafe { poll_close_set(&mut driver.io_context(), &[pinned_pointer]) },
                Err(EndpointCloseError::Resource(ResourceOperationError::InvariantOutstandingLease))
            ));
            assert!(matches!(pinned.state, EndpointState::Closing { .. }));
            drop(pin);
            assert_eq!(
                unsafe { poll_close_set(&mut driver.io_context(), &[pinned_pointer]) }
                    .expect("pinned endpoint did not close after the pin was released"),
                CoreStep::Complete
            );
            assert!(matches!(pinned.state, EndpointState::Closed));
            assert_eq!(pinned_peer.read(&mut byte)?, 0);

            // The caller keeps an open failure until its last lease is
            // released, then the normal close-set API closes the root.
            let (failure_stream, _failure_peer) = UnixStream::pair()?;
            failure_stream.set_nonblocking(true)?;
            let mut io = driver.io_context();
            let failure_root = io
                .resources_mut()
                .try_register(UnregisteredResource::fd(OwnedFd::from(failure_stream)), ModelLink::Role)
                .expect("failed to register open-failure root");
            let failure_source = io
                .resources()
                .source(failure_root)
                .expect("open-failure root has no source");
            let failure_lease = io
                .resources()
                .try_lease_pollable(failure_root)
                .expect("failed to lease open-failure root");
            let mut failure = Box::new(NativeEndpoint {
                state: EndpointState::Failed {
                    retained: None,
                },
                ..pending_endpoint(UnixStream::pair()?.0)
            });
            failure.retain_open_failure(&mut io, failure_root, failure_source);
            assert!(matches!(
                failure.state,
                EndpointState::Failed {
                    retained: Some(_)
                }
            ));
            let failure_pointer = &mut *failure as *mut NativeEndpoint;
            assert!(matches!(
                unsafe { begin_close_set(&mut driver.io_context(), &[failure_pointer]) },
                Err(EndpointCloseError::Resource(ResourceOperationError::InvariantOutstandingLease))
            ));
            drop(failure_lease);
            assert_eq!(
                unsafe { begin_close_set(&mut driver.io_context(), &[failure_pointer]) }
                    .expect("caller-owned open failure did not become closable"),
                CoreStep::Complete
            );
            assert!(matches!(failure.state, EndpointState::Closed));
            assert!(matches!(
                driver
                    .io_context()
                    .resources()
                    .lifecycle(failure_root),
                Ok(ResourceLifecycle::Closed)
            ));

            drop((pending, open, sibling, pinned, failure));
            assert_eq!(
                descriptor_counts(live_counts()),
                baseline,
                "closed endpoints kept a root, lease, descriptor or registration"
            );
            driver
                .shutdown()
                .await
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
            let baseline = descriptor_counts(live_counts());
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
            assert_open_failure_is_retired(&mut driver, &mut registration);
            assert_eq!(registration_peer.read(&mut byte)?, 0, "rejected registration leaked its descriptor");

            // A registered descriptor whose class cannot be polled fails at
            // the reactor registration, so the rollback starts from a live root.
            let mut unpollable = pending_endpoint_fd(OwnedFd::from(File::open("/dev/null")?));
            unpollable.open(&mut driver.io_context());
            assert_open_failure_is_retired(&mut driver, &mut unpollable);

            // After both rollbacks a fresh endpoint still opens, reads through
            // the core without any task, and gives its root and registration
            // back through the ordinary close set.
            let (retry_stream, mut retry_peer) = UnixStream::pair()?;
            let mut retry = open_endpoint(&mut driver, retry_stream);
            let retry_pointer = &mut *retry as *mut NativeEndpoint;
            assert_eq!(
                driver
                    .io_context()
                    .resources()
                    .tracked_task_count(),
                0
            );
            retry_peer.write_all(RETRY_PROBE)?;
            read_until(&mut driver, retry_pointer, RETRY_PROBE).await?;
            assert_eq!(
                unsafe { begin_close_set(&mut driver.io_context(), &[retry_pointer]) }
                    .expect("retried endpoint close failed"),
                CoreStep::Complete
            );
            assert!(matches!(retry.state, EndpointState::Closed));
            assert_eq!(retry_peer.read(&mut byte)?, 0, "closed endpoint leaked its descriptor");
            drop((registration, unpollable, retry));
            assert_eq!(descriptor_counts(live_counts()), baseline);

            driver
                .shutdown()
                .await
        })?
    }

    #[test]
    fn fused_io_reads_writes_and_stops_in_a_fresh_sandbox() {
        run_isolated_child(FUSED_IO_CHILD_ENV, FUSED_IO_CHILD_TEST);
    }

    #[test]
    fn fused_io_child() -> io::Result<()> {
        if std::env::var_os(FUSED_IO_CHILD_ENV).is_none() {
            return Ok(());
        }

        run_role(|| async {
            let mut driver = RoleDriver::start()?;
            let baseline = descriptor_counts(live_counts());
            a_read_waits_for_its_owner_and_eof_follows_the_tail(&mut driver).await?;
            a_turn_reads_at_most_one_quantum(&mut driver).await?;
            writes_report_progress_and_wait_for_readiness(&mut driver).await?;
            a_write_callback_waits_for_a_writable_descriptor(&mut driver).await?;
            a_short_write_waits_for_the_reader(&mut driver).await?;
            assert_eq!(
                descriptor_counts(live_counts()),
                baseline,
                "a fused endpoint kept a root, lease, descriptor or registration"
            );
            assert_eq!(
                driver
                    .io_context()
                    .resources()
                    .tracked_task_count(),
                0
            );
            driver
                .shutdown()
                .await
        })?
    }

    /// Upstream reads a pane once, parses, disables reading and enables it
    /// again after maintenance. A second read before the owner has consumed
    /// and re-enabled -- what made the kernel wait in `n_tty_read` -- must
    /// not happen, however ready the PTY is.
    async fn a_read_waits_for_its_owner_and_eof_follows_the_tail(driver: &mut RoleDriver) -> io::Result<()> {
        let pty = nix::pty::openpty(None, None)?;
        let mut slave = File::from(pty.slave);
        let endpoint = NativeEndpoint::create(pty.master, ModelLink::Role, true, true);
        unsafe { (*endpoint).open(&mut driver.io_context()) };
        let registered = live_counts();

        slave.write_all(b"first")?;
        read_until(driver, endpoint, b"first").await?;
        // The owner consumed the read and shut the gate until maintenance.
        unsafe { (*endpoint).set_read_enabled(false) };

        slave.write_all(b"second")?;
        for _ in 0..4 {
            if stays_idle(driver).await {
                break;
            }
            assert!(
                service_turn(driver, endpoint).is_empty(),
                "the endpoint read again before its owner re-enabled it"
            );
        }
        assert_eq!(
            unsafe {
                (*endpoint)
                    .ingress
                    .as_slice()
            },
            b"first"
        );

        // Re-enabling queues the endpoint itself: its readiness is still set,
        // so no new edge would ever ask for the read.
        unsafe {
            (*endpoint)
                .ingress
                .clear();
            (*endpoint).set_read_enabled(true);
        }
        read_until(driver, endpoint, b"second").await?;

        // Data written before the slave's last close arrives before its EOF,
        // which a PTY master reports as EIO.
        unsafe {
            (*endpoint)
                .ingress
                .clear()
        };
        slave.write_all(b"tail")?;
        drop(slave);
        let mut outputs = 0;
        loop {
            let events = next_events(driver, endpoint).await?;
            match events.as_slice() {
                [EndpointEvent::Output] => outputs += 1,
                [
                    EndpointEvent::Terminal {
                        cause: JobTerminalCause::Eof,
                    },
                ] => break,
                other => panic!("unexpected PTY events: {other:?}"),
            }
        }
        assert!(outputs >= 1, "EOF overtook the PTY tail");
        assert_eq!(
            unsafe {
                (*endpoint)
                    .ingress
                    .as_slice()
            },
            b"tail"
        );
        assert_eq!(unsafe { (*endpoint).terminal }, Some(JobTerminalCause::Eof));
        assert!(stays_idle(driver).await, "a stopped endpoint kept polling");
        assert!(service_turn(driver, endpoint).is_empty());

        assert_eq!(live_counts().registrations, registered.registrations);
        assert_eq!(live_counts().leases, registered.leases);
        assert_eq!(
            unsafe { begin_close_set(&mut driver.io_context(), &[endpoint]) }
                .expect("PTY endpoint close failed"),
            CoreStep::Complete
        );
        drop(unsafe { Box::from_raw(endpoint) });
        Ok(())
    }

    /// With far more than a quantum ready, each turn reads exactly one
    /// quantum. The short of a WouldBlock keeps the endpoint queued for the
    /// next turn rather than reading again in this one.
    async fn a_turn_reads_at_most_one_quantum(driver: &mut RoleDriver) -> io::Result<()> {
        let (stream, mut peer) = UnixStream::pair()?;
        let mut endpoint = open_endpoint(driver, stream);
        let pointer = &mut *endpoint as *mut NativeEndpoint;
        let total = 2 * JOB_READ_QUANTUM + 7;
        peer.write_all(&vec![b'q'; total])?;

        // The first read waits for the reactor to report the data; after that
        // the readiness stays set and each turn takes one more quantum.
        assert_eq!(next_events(driver, pointer).await?, [EndpointEvent::Output]);
        assert_eq!(
            endpoint
                .ingress
                .len(),
            JOB_READ_QUANTUM
        );
        for expected in [2 * JOB_READ_QUANTUM, total] {
            assert_eq!(service_turn(driver, pointer), [EndpointEvent::Output]);
            assert_eq!(
                endpoint
                    .ingress
                    .len(),
                expected
            );
        }
        // The next attempt finds nothing: its WouldBlock clears readiness and
        // the endpoint waits for the peer instead of being queued again.
        assert!(service_turn(driver, pointer).is_empty());
        assert!(stays_idle(driver).await);

        assert_eq!(
            unsafe { begin_close_set(&mut driver.io_context(), &[pointer]) }
                .expect("socket endpoint close failed"),
            CoreStep::Complete
        );
        Ok(())
    }

    /// Every successful write reports its progress to the owner; a refused
    /// write waits for readiness instead of probing again, and the peer
    /// draining its side is what resumes the output, byte for byte.
    async fn writes_report_progress_and_wait_for_readiness(driver: &mut RoleDriver) -> io::Result<()> {
        let (stream, mut peer) = UnixStream::pair()?;
        rustix::net::sockopt::set_socket_send_buffer_size(&stream, 4096)?;
        let mut endpoint = open_endpoint(driver, stream);
        let pointer = &mut *endpoint as *mut NativeEndpoint;
        let payload: Vec<u8> = (0..64 * 1024)
            .map(|index| (index * 31 % 251) as u8)
            .collect();
        endpoint.write(&payload);
        assert_eq!(endpoint.pending_write_bytes(), payload.len());

        // The first write waits for the reactor to report the socket
        // writable; later turns write until the socket refuses more.
        let mut progressed = 0;
        let mut events = next_events(driver, pointer).await?;
        for _ in 0..64 {
            match events.as_slice() {
                [
                    EndpointEvent::WriteProgress {
                        bytes,
                    },
                ] => progressed += bytes,
                [] => break,
                other => panic!("unexpected write events: {other:?}"),
            }
            events = service_turn(driver, pointer);
        }
        assert!((1..payload.len()).contains(&progressed), "the socket did not push back: {progressed}");
        assert_eq!(endpoint.pending_write_bytes(), payload.len() - progressed);
        assert!(stays_idle(driver).await, "a refused write kept retrying instead of waiting for readiness");

        let mut received = Vec::new();
        let mut buffer = vec![0; JOB_READ_QUANTUM];
        while received.len() < payload.len() {
            if received.len() < progressed {
                let read = peer.read(&mut buffer)?;
                received.extend_from_slice(&buffer[..read]);
                continue;
            }
            for event in next_events(driver, pointer).await? {
                let EndpointEvent::WriteProgress {
                    bytes,
                } = event
                else {
                    panic!("unexpected write event: {event:?}");
                };
                progressed += bytes;
            }
        }
        assert_eq!(progressed, payload.len());
        assert_eq!(received, payload);
        assert_eq!(endpoint.pending_write_bytes(), 0);
        assert_eq!(
            endpoint
                .outgoing
                .bytes
                .capacity(),
            0,
            "drained output kept its storage"
        );

        assert_eq!(
            unsafe { begin_close_set(&mut driver.io_context(), &[pointer]) }
                .expect("writing endpoint close failed"),
            CoreStep::Complete
        );
        Ok(())
    }

    /// Upstream's control output enables EV_WRITE and is called back only once
    /// the descriptor is writable. With nothing queued and a full pipe, asking
    /// for that callback must wait for the reader, not answer at once.
    async fn a_write_callback_waits_for_a_writable_descriptor(driver: &mut RoleDriver) -> io::Result<()> {
        use nix::fcntl::{FcntlArg, OFlag, fcntl};

        let (reader, writer) = nix::unistd::pipe2(OFlag::O_NONBLOCK)?;
        fcntl(&writer, FcntlArg::F_SETPIPE_SZ(4096))?;
        let mut filled = 0;
        while let Ok(written) = nix::unistd::write(&writer, &[b'f'; 512]) {
            filled += written;
        }
        let endpoint = NativeEndpoint::create(writer, ModelLink::Role, false, true);
        unsafe {
            (*endpoint).open(&mut driver.io_context());
            (*endpoint).request_writable();
        }
        for _ in 0..4 {
            if stays_idle(driver).await {
                break;
            }
            assert!(service_turn(driver, endpoint).is_empty(), "a full pipe answered the write callback");
        }

        let mut drained = vec![0; filled];
        assert_eq!(nix::unistd::read(&reader, &mut drained)?, filled);
        assert_eq!(
            next_events(driver, endpoint).await?,
            [EndpointEvent::WriteProgress {
                bytes: 0
            }]
        );
        // One request earns one callback.
        assert!(stays_idle(driver).await);

        assert_eq!(
            unsafe { begin_close_set(&mut driver.io_context(), &[endpoint]) }
                .expect("pipe endpoint close failed"),
            CoreStep::Complete
        );
        drop(unsafe { Box::from_raw(endpoint) });
        drop(reader);
        Ok(())
    }

    /// A short write means the pipe is full for now. The endpoint must wait
    /// for its reader to make room, not spend another turn to learn about
    /// EAGAIN: a slow pipe-pane reader otherwise costs two role turns per read.
    async fn a_short_write_waits_for_the_reader(driver: &mut RoleDriver) -> io::Result<()> {
        use nix::fcntl::{FcntlArg, OFlag, fcntl};

        let (reader, writer) = nix::unistd::pipe2(OFlag::O_NONBLOCK)?;
        fcntl(&writer, FcntlArg::F_SETPIPE_SZ(4096))?;
        let endpoint = NativeEndpoint::create(writer, ModelLink::Role, false, true);
        unsafe {
            (*endpoint).open(&mut driver.io_context());
            (*endpoint).write(&[b's'; 10_000]);
        }
        assert_eq!(
            next_events(driver, endpoint).await?,
            [EndpointEvent::WriteProgress {
                bytes: 4096
            }]
        );
        assert!(stays_idle(driver).await, "a short write queued the endpoint again instead of waiting");

        let mut drained = vec![0; 4096];
        assert_eq!(nix::unistd::read(&reader, &mut drained)?, 4096);
        assert_eq!(
            next_events(driver, endpoint).await?,
            [EndpointEvent::WriteProgress {
                bytes: 4096
            }]
        );
        assert_eq!(unsafe { (*endpoint).pending_write_bytes() }, 10_000 - 2 * 4096);

        assert_eq!(
            unsafe { begin_close_set(&mut driver.io_context(), &[endpoint]) }
                .expect("pipe endpoint close failed"),
            CoreStep::Complete
        );
        drop(unsafe { Box::from_raw(endpoint) });
        drop(reader);
        Ok(())
    }
}
