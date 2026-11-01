//! Owner-side state for a native bidirectional endpoint (pane PTY, pipe-pane
//! socketpair, control client descriptor), replacing the legacy bufferevent
//! for these owners.
//!
//! The endpoint's I/O is fused into the role core: no task owns it. The
//! endpoint keeps its own reactor registration and polls it with a waker that
//! carries nothing but its identity; waking only queues that identity and
//! wakes the role. The core then services the queued endpoints, reading
//! straight into `ingress` -- the buffer the owner consumes -- and writing out
//! of the endpoint's own output buffer.
//!
//! Model owners retain endpoints through close completion. Creation
//! records the descriptor; owner lifecycle pumps open it with the role's resources and ready queue.
#![allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]

use std::fmt::{self, Debug, Formatter};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::Arc;
use std::task::{Context, Poll, Waker, ready};
use std::{io, mem};

use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use rustix::io as rustix_io;

use crate::flow::write_protocol::{IoFailure, ResourceEpoch};
use crate::io_resources::io_resources::{
    IoResources, PollableTaskResource, ResourceOperationError, UnregisteredResource,
};
use crate::io_resources::lifecycle::{QuiesceIntent, QuiesceOutcome, ResourceLifecycle};
use crate::io_terminal::{READ_QUANTUM, StreamTerminalCause};
use crate::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
use crate::witness::descriptor::Descriptor;

/// What servicing an endpoint reports to its owner.
///
/// # Examples
///
/// A readable peer reports raw input without interpreting it:
///
/// ```
/// use std::io::Write;
/// use std::sync::Arc;
///
/// use soma_runtime::io_resources::io_resources::IoResources;
/// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
/// use soma_runtime::native_endpoint::native_endpoint::{EndpointEvent, NativeEndpoint};
///
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # runtime.block_on(async {
/// # let mut resources = IoResources::default();
/// # let ready = Arc::new(EndpointReadyQueue::default());
/// # let (ours, mut peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # let mut endpoint = NativeEndpoint::create(ours.into(), true, false);
/// # endpoint.open(&mut resources, &ready);
/// peer.write_all(b"\0\xff")
///     .unwrap();
/// # let events = tokio::time::timeout(std::time::Duration::from_secs(1), async {
/// loop {
///     std::future::poll_fn(|context| ready.poll_ready(context)).await;
///     assert_eq!(ready.pop(), endpoint.source());
///     let events = endpoint.service();
///     if events != [None, None] {
///         break events;
///     }
/// }
/// # }).await.unwrap();
/// assert_eq!(events, [None, Some(EndpointEvent::Output)]);
/// assert_eq!(endpoint.ingress(), b"\0\xff");
/// # NativeEndpoint::begin_close_set(&mut resources, &mut [&mut endpoint]).unwrap();
/// # });
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EndpointEvent {
    /// New bytes were appended to `ingress`.
    Output,
    /// The descriptor took `bytes` more of the queued output -- or, with
    /// `bytes` 0, became writable after `request_writable` asked for it.
    WriteProgress {
        /// Bytes taken by this service's write, or zero for the requested writable-only callback.
        bytes: usize,
    },
    /// The endpoint stopped on EOF or an I/O failure. It is always the last
    /// event: bytes read before it were already reported as `Output`.
    Terminal {
        /// Observed EOF or classified I/O failure that stopped further endpoint service.
        cause: StreamTerminalCause,
    },
}

/// Invalid close-set state or resource retirement failure, leaving unresolved roots caller-owned.
/// A retry may finish retirement after a borrower or data/task barrier has been released.
///
/// # Examples
///
/// Finishing a close before it has begun returns a protocol error without taking the descriptor:
///
/// ```
/// use soma_runtime::io_resources::io_resources::IoResources;
/// use soma_runtime::native_endpoint::native_endpoint::{EndpointCloseError, NativeEndpoint};
///
/// # let mut resources = IoResources::default();
/// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # let mut endpoint = NativeEndpoint::create(ours.into(), true, true);
/// assert!(matches!(
///     NativeEndpoint::poll_close_set(&mut resources, &mut [&mut endpoint]),
///     Err(EndpointCloseError::InvalidState)
/// ));
/// assert!(
///     endpoint
///         .descriptor()
///         .is_some()
/// );
/// NativeEndpoint::begin_close_set(&mut resources, &mut [&mut endpoint]).unwrap();
/// assert!(
///     endpoint
///         .descriptor()
///         .is_none()
/// );
/// ```
pub enum EndpointCloseError {
    /// Endpoint states, root identities, or shared-root membership violate the close-set protocol.
    InvalidState,
    /// Resource retirement failed or remains blocked; the owner must retain the endpoint for cleanup.
    Resource(ResourceOperationError),
}

impl Debug for EndpointCloseError {
    /// Preserve the resource error classification when displaying a failed close boundary.
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidState => formatter.write_str("InvalidState"),
            Self::Resource(error) => formatter
                .debug_tuple("Resource")
                .field(error)
                .finish(),
        }
    }
}

impl From<ResourceOperationError> for EndpointCloseError {
    fn from(error: ResourceOperationError) -> Self {
        Self::Resource(error)
    }
}

/// Endpoint admission/retirement state, tracking which value owns the fd or pins its table root.
/// Closing and failed-retained states have no registration but still owe explicit root retirement.
enum EndpointState {
    Pending {
        /// Carries its own census witness, so the descriptor is counted from
        /// the moment the endpoint takes it -- before any resource root exists
        /// to be asked about it.
        fd: Descriptor<OwnedFd>,
    },
    Open(OpenEndpoint),
    /// Close dropped the registration but could not retire the root `source` names yet (a
    /// lease elsewhere still pins it); `poll_close_set` retries.
    Closing {
        source: ResourceEpoch,
    },
    Closed,
    /// `open` failed. `retained` is a root it could not retire yet.
    Failed {
        retained: Option<ResourceEpoch>,
    },
}

/// Fused endpoint's root at its epoch, registration pin, and identity-only readiness waker.
/// The resource table owns the fd root; dropping this state ends registration before root retirement.
struct OpenEndpoint {
    source: ResourceEpoch,
    registration: PollableTaskResource,
    waker: Waker,
}

/// Domain-owner-held raw-byte endpoint whose I/O is serviced synchronously by the role core.
///
/// Pending state owns its fd; open state pins the table's root through one registration.
/// Input and output buffers remain owned here across callbacks and close, until consumed or
/// this value is dropped. Owners retain the endpoint until root retirement completes and
/// control read gating around parsing/maintenance; this endpoint owns no task to join.
///
/// # Examples
///
/// Output may be queued before admission; closing without service does not flush it:
///
/// ```
/// use std::sync::Arc;
///
/// use soma_runtime::io_resources::io_resources::IoResources;
/// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
/// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
///
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # let _context = runtime.enter();
/// let mut resources = IoResources::default();
/// let ready = Arc::new(EndpointReadyQueue::default());
/// let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// let mut endpoint = NativeEndpoint::create(ours.into(), true, true);
/// endpoint.write(b"frame");
/// assert_eq!(endpoint.source(), None);
/// endpoint.open(&mut resources, &ready);
/// assert!(
///     endpoint
///         .source()
///         .is_some()
/// );
/// assert_eq!(ready.pop(), endpoint.source());
/// NativeEndpoint::begin_close_set(&mut resources, &mut [&mut endpoint]).unwrap();
/// assert_eq!(endpoint.source(), None);
/// assert_eq!(endpoint.pending_write_bytes(), 5);
/// ```
pub struct NativeEndpoint {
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
    ingress: Vec<u8>,
    terminal: Option<StreamTerminalCause>,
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

impl NativeEndpoint {
    /// Bytes read from the descriptor that its owner has not consumed.
    ///
    /// # Examples
    ///
    /// Buffered input remains raw bytes, including NUL and invalid UTF-8:
    ///
    /// ```
    /// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    ///
    /// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut endpoint = NativeEndpoint::create(ours.into(), true, true);
    /// assert!(
    ///     endpoint
    ///         .ingress()
    ///         .is_empty()
    /// );
    /// endpoint.restore_ingress(b"\0\xfftail".to_vec());
    /// assert_eq!(endpoint.ingress(), b"\0\xfftail");
    /// ```
    pub fn ingress(&self) -> &[u8] {
        &self.ingress
    }

    /// Transfers buffered input for synchronous parsing without lending the endpoint across callbacks.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    ///
    /// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut endpoint = NativeEndpoint::create(ours.into(), true, true);
    /// # endpoint.restore_ingress(b"line\ntail".to_vec());
    /// let input = endpoint.take_ingress();
    /// assert_eq!(input, b"line\ntail");
    /// assert!(
    ///     endpoint
    ///         .ingress()
    ///         .is_empty()
    /// );
    /// assert!(
    ///     endpoint
    ///         .take_ingress()
    ///         .is_empty()
    /// );
    /// endpoint.restore_ingress(input);
    /// assert_eq!(endpoint.ingress(), b"line\ntail");
    /// ```
    pub fn take_ingress(&mut self) -> Vec<u8> {
        mem::take(&mut self.ingress)
    }

    /// Return the unconsumed parser buffer after `take_ingress`, retaining its allocation.
    /// The endpoint's input must still be empty; a debug assertion checks this handoff invariant.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    ///
    /// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut endpoint = NativeEndpoint::create(ours.into(), true, true);
    /// # endpoint.restore_ingress(b"line\ntail".to_vec());
    /// let mut input = endpoint.take_ingress();
    /// let allocation = input.as_ptr();
    /// input.drain(..5);
    /// endpoint.restore_ingress(input);
    /// assert_eq!(endpoint.ingress(), b"tail");
    /// assert_eq!(
    ///     endpoint
    ///         .ingress()
    ///         .as_ptr(),
    ///     allocation
    /// );
    /// ```
    pub fn restore_ingress(&mut self, ingress: Vec<u8>) {
        debug_assert!(
            self.ingress
                .is_empty()
        );
        self.ingress = ingress;
    }

    /// Consume at most the buffered input, keeping its allocation for the next read.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    ///
    /// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut endpoint = NativeEndpoint::create(ours.into(), true, true);
    /// # endpoint.restore_ingress(b"head\0\xfftail".to_vec());
    /// endpoint.consume_ingress(4);
    /// assert_eq!(endpoint.ingress(), b"\0\xfftail");
    /// endpoint.consume_ingress(usize::MAX);
    /// assert!(
    ///     endpoint
    ///         .ingress()
    ///         .is_empty()
    /// );
    /// ```
    pub fn consume_ingress(&mut self, length: usize) {
        let length = length.min(
            self.ingress
                .len(),
        );
        self.ingress
            .drain(..length);
    }

    /// Release drained input storage before a resource census, without discarding a partial line.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    ///
    /// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut endpoint = NativeEndpoint::create(ours.into(), true, true);
    /// # let mut input = Vec::with_capacity(64);
    /// # input.extend_from_slice(b"partial");
    /// # endpoint.restore_ingress(input);
    /// endpoint.release_empty_ingress();
    /// assert_eq!(endpoint.ingress(), b"partial");
    /// let input = endpoint.take_ingress();
    /// assert!(input.capacity() >= 64);
    /// endpoint.restore_ingress(input);
    /// endpoint.consume_ingress(7);
    /// endpoint.release_empty_ingress();
    /// assert_eq!(
    ///     endpoint
    ///         .take_ingress()
    ///         .capacity(),
    ///     0
    /// );
    /// ```
    pub fn release_empty_ingress(&mut self) {
        if self
            .ingress
            .is_empty()
        {
            self.ingress
                .shrink_to_fit();
        }
    }

    /// Observed I/O termination cause, or `None` while active; unread ingress may survive termination.
    ///
    /// # Examples
    ///
    /// EOF stops service but leaves unread input and the resource root for the owner to close:
    ///
    /// ```
    /// use std::sync::Arc;
    ///
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_terminal::StreamTerminalCause;
    /// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    /// use soma_runtime::native_endpoint::native_endpoint::{EndpointEvent, NativeEndpoint};
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(async {
    /// # let mut resources = IoResources::default();
    /// # let ready = Arc::new(EndpointReadyQueue::default());
    /// # let (ours, peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut endpoint = NativeEndpoint::create(ours.into(), true, true);
    /// # endpoint.restore_ingress(b"tail".to_vec());
    /// # endpoint.open(&mut resources, &ready);
    /// assert_eq!(endpoint.terminal(), None);
    /// drop(peer);
    /// # tokio::time::timeout(std::time::Duration::from_secs(1), async {
    /// loop {
    ///     std::future::poll_fn(|context| ready.poll_ready(context)).await;
    ///     assert_eq!(ready.pop(), endpoint.source());
    ///     if endpoint
    ///         .service()
    ///         .contains(&Some(EndpointEvent::Terminal {
    ///             cause: StreamTerminalCause::Eof,
    ///         }))
    ///     {
    ///         break;
    ///     }
    /// }
    /// # }).await.unwrap();
    /// assert_eq!(endpoint.terminal(), Some(StreamTerminalCause::Eof));
    /// assert_eq!(endpoint.ingress(), b"tail");
    /// assert!(
    ///     endpoint
    ///         .source()
    ///         .is_some()
    /// );
    /// assert_eq!(endpoint.service(), [None, None]);
    /// # NativeEndpoint::begin_close_set(&mut resources, &mut [&mut endpoint]).unwrap();
    /// # });
    /// ```
    pub fn terminal(&self) -> Option<StreamTerminalCause> {
        self.terminal
    }

    /// Borrow the descriptor while this endpoint still owns or registers it.
    /// Closing, closed, and failed states return `None`, even if a table root is still retained.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::os::fd::AsRawFd;
    ///
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    ///
    /// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// let original = ours.as_raw_fd();
    /// let mut endpoint = NativeEndpoint::create(ours.into(), true, true);
    /// assert_eq!(
    ///     endpoint
    ///         .descriptor()
    ///         .unwrap()
    ///         .as_raw_fd(),
    ///     original
    /// );
    /// let mut resources = IoResources::default();
    /// NativeEndpoint::begin_close_set(&mut resources, &mut [&mut endpoint]).unwrap();
    /// assert!(
    ///     endpoint
    ///         .descriptor()
    ///         .is_none()
    /// );
    /// ```
    pub fn descriptor(&self) -> Option<BorrowedFd<'_>> {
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
    /// Setting nonblocking flags is best-effort here, not a reported admission result.
    ///
    /// # Examples
    ///
    /// ```
    /// use rustix::fs::{OFlags, fcntl_getfl};
    /// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    ///
    /// let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// let flags = fcntl_getfl(&ours).unwrap();
    /// let mut endpoint = NativeEndpoint::create(ours.into(), true, true);
    /// assert_eq!(
    ///     fcntl_getfl(
    ///         endpoint
    ///             .descriptor()
    ///             .unwrap()
    ///     )
    ///     .unwrap(),
    ///     flags | OFlags::NONBLOCK
    /// );
    /// assert_eq!(endpoint.source(), None);
    /// assert_eq!(endpoint.terminal(), None);
    /// endpoint.write(b"queued");
    /// assert_eq!(endpoint.pending_write_bytes(), 6);
    /// ```
    pub fn create(fd: OwnedFd, read_enabled: bool, write_enabled: bool) -> Self {
        if let Ok(flags) = fcntl_getfl(&fd) {
            let _ = fcntl_setfl(&fd, flags | OFlags::NONBLOCK);
        }
        Self::pending(Descriptor::owned(fd), read_enabled, write_enabled)
    }

    /// Store an already witnessed descriptor and initial I/O gates without admitting a runtime root yet.
    fn pending(fd: Descriptor<OwnedFd>, read_enabled: bool, write_enabled: bool) -> Self {
        Self {
            state: EndpointState::Pending {
                fd,
            },
            outgoing: Outgoing::default(),
            write_enabled,
            writable_requested: false,
            read_enabled,
            ingress: Vec::new(),
            terminal: None,
        }
    }

    /// Admit a pending fd and acquire its sole fused-core registration in the active role runtime.
    /// Other states are unchanged. Failure records a generic terminal I/O cause and closes the fd
    /// or retains a root for later close retry; success queues initial work to arm the readiness waker.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::sync::Arc;
    ///
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    /// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// # let mut resources = IoResources::default();
    /// # let ready = Arc::new(EndpointReadyQueue::default());
    /// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// let mut endpoint = NativeEndpoint::create(ours.into(), true, true);
    /// endpoint.open(&mut resources, &ready);
    /// let source = endpoint
    ///     .source()
    ///     .unwrap();
    /// assert_eq!(ready.pop(), Some(source));
    /// assert_eq!(resources.tracked_task_count(), 0);
    /// endpoint.open(&mut resources, &ready);
    /// assert_eq!(endpoint.source(), Some(source));
    /// assert_eq!(ready.pop(), None);
    /// # NativeEndpoint::begin_close_set(&mut resources, &mut [&mut endpoint]).unwrap();
    /// ```
    pub fn open(&mut self, resources: &mut IoResources, ready: &Arc<EndpointReadyQueue>) {
        if !matches!(self.state, EndpointState::Pending { .. }) {
            return;
        }
        let EndpointState::Pending {
            fd,
        } = mem::replace(
            &mut self.state,
            EndpointState::Failed {
                retained: None,
            },
        )
        else {
            return;
        };
        let failed = StreamTerminalCause::Failed(IoFailure::from_parts(io::ErrorKind::Other, None));
        let resource = match resources.try_register(UnregisteredResource::Fd(fd)) {
            Ok(resource) => resource,
            Err(error) => {
                drop(error.into_resource());
                self.terminal = Some(failed);
                return;
            }
        };
        let source = resources
            .source(resource)
            .expect("new endpoint has no epoch");
        let Ok(registration) = resources.try_register_polled(resource) else {
            self.retain_open_failure(resources, source);
            self.terminal = Some(failed);
            return;
        };
        self.state = EndpointState::Open(OpenEndpoint {
            source,
            registration,
            waker: ready.waker(source),
        });
        // Only a service polls the registration, and polling is what arms its
        // readiness waker, so an endpoint with work to do asks for one now.
        if self.read_enabled || self.wants_write() || self.writable_requested {
            self.request_service();
        }
    }

    /// Try to retire an unregistered failed admission, remembering its root/epoch if cleanup is blocked.
    /// The owner must retain this failed endpoint and complete cleanup through the close-set API.
    fn retain_open_failure(&mut self, resources: &mut IoResources, source: ResourceEpoch) {
        let retained = retire_root(resources, source)
            .is_err()
            .then_some(source);
        self.state = EndpointState::Failed {
            retained,
        };
    }

    /// Identify an open or closing endpoint for driver routing; other states return `None`.
    /// A closing identity remains available while root retirement is still outstanding.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// # let mut resources = IoResources::default();
    /// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut endpoint = NativeEndpoint::create(ours.into(), true, true);
    /// assert_eq!(endpoint.source(), None);
    /// endpoint.open(&mut resources, &std::sync::Arc::default());
    /// let source = endpoint
    ///     .source()
    ///     .unwrap();
    /// assert_eq!(
    ///     resources
    ///         .source(source.resource())
    ///         .unwrap(),
    ///     source
    /// );
    /// NativeEndpoint::begin_close_set(&mut resources, &mut [&mut endpoint]).unwrap();
    /// assert_eq!(endpoint.source(), None);
    /// ```
    pub fn source(&self) -> Option<ResourceEpoch> {
        match &self.state {
            EndpointState::Open(endpoint) => Some(endpoint.source),
            EndpointState::Closing {
                source,
            } => Some(*source),
            _ => None,
        }
    }

    /// Whether this open or closing endpoint belongs to the exact queued resource incarnation.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// # let mut resources = IoResources::default();
    /// # let ready = std::sync::Arc::default();
    /// # let (first, second) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut endpoint = NativeEndpoint::create(first.into(), true, true);
    /// # let mut other = NativeEndpoint::create(second.into(), true, true);
    /// # endpoint.open(&mut resources, &ready);
    /// # other.open(&mut resources, &ready);
    /// let source = endpoint
    ///     .source()
    ///     .unwrap();
    /// assert!(endpoint.is_source(source));
    /// assert!(!other.is_source(source));
    /// NativeEndpoint::begin_close_set(&mut resources, &mut [&mut endpoint, &mut other]).unwrap();
    /// assert!(!endpoint.is_source(source));
    /// ```
    pub fn is_source(&self, source: ResourceEpoch) -> bool {
        self.source() == Some(source)
    }

    /// Copy output into this endpoint's backlog and request service when writing is enabled.
    /// Empty output and terminal/closing/closed/failed endpoints accept nothing; pending endpoints
    /// retain output until opened. Admission here is not a physical write acknowledgement.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    ///
    /// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut endpoint = NativeEndpoint::create(ours.into(), true, false);
    /// endpoint.write(b"frame");
    /// endpoint.write(b"\0\xff");
    /// endpoint.write(b"");
    /// assert_eq!(endpoint.pending_write_bytes(), 7);
    /// // Closing does not flush the backlog, and later writes are not accepted.
    /// let mut resources = IoResources::default();
    /// NativeEndpoint::begin_close_set(&mut resources, &mut [&mut endpoint]).unwrap();
    /// endpoint.write(b"late");
    /// assert_eq!(endpoint.pending_write_bytes(), 7);
    /// ```
    pub fn write(&mut self, bytes: &[u8]) {
        if bytes.is_empty()
            || self
                .terminal()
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

    /// Report a `WriteProgress` once the descriptor is writable, as upstream
    /// enabling EV_WRITE earns a write callback. Queued output answers through
    /// its own write progress instead.
    ///
    /// # Examples
    ///
    /// Requesting writability without output earns one zero-byte progress event:
    ///
    /// ```
    /// use std::sync::Arc;
    ///
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    /// use soma_runtime::native_endpoint::native_endpoint::{EndpointEvent, NativeEndpoint};
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(async {
    /// # let mut resources = IoResources::default();
    /// # let ready = Arc::new(EndpointReadyQueue::default());
    /// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut endpoint = NativeEndpoint::create(ours.into(), false, true);
    /// # endpoint.open(&mut resources, &ready);
    /// assert_eq!(ready.len(), 0);
    /// endpoint.request_writable();
    /// # let events = tokio::time::timeout(std::time::Duration::from_secs(1), async {
    /// loop {
    ///     std::future::poll_fn(|context| ready.poll_ready(context)).await;
    ///     assert_eq!(ready.pop(), endpoint.source());
    ///     let events = endpoint.service();
    ///     if events != [None, None] {
    ///         break events;
    ///     }
    /// }
    /// # }).await.unwrap();
    /// assert_eq!(
    ///     events,
    ///     [
    ///         Some(EndpointEvent::WriteProgress {
    ///             bytes: 0
    ///         }),
    ///         None
    ///     ]
    /// );
    /// assert_eq!(endpoint.pending_write_bytes(), 0);
    /// assert_eq!(endpoint.service(), [None, None]);
    /// # NativeEndpoint::begin_close_set(&mut resources, &mut [&mut endpoint]).unwrap();
    /// # });
    /// ```
    pub fn request_writable(&mut self) {
        if self
            .terminal()
            .is_some()
            || !matches!(self.state, EndpointState::Pending { .. } | EndpointState::Open(_))
        {
            return;
        }
        self.writable_requested = true;
        self.request_service();
    }

    /// Check for queued output permitted to reach the descriptor, independently of writable callbacks.
    fn wants_write(&self) -> bool {
        self.write_enabled
            && !self
                .outgoing
                .pending()
                .is_empty()
    }

    /// Bytes queued but not yet written to the descriptor (upstream:
    /// EVBUFFER_LENGTH(bufferevent output)).
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    ///
    /// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut endpoint = NativeEndpoint::create(ours.into(), true, true);
    /// assert_eq!(endpoint.pending_write_bytes(), 0);
    /// endpoint.write(b"abc");
    /// endpoint.write(b"de");
    /// assert_eq!(endpoint.pending_write_bytes(), 5);
    /// // Pending endpoints cannot write to the descriptor before admission.
    /// assert_eq!(endpoint.service(), [None, None]);
    /// assert_eq!(endpoint.pending_write_bytes(), 5);
    /// ```
    pub fn pending_write_bytes(&self) -> usize {
        self.outgoing
            .pending()
            .len()
    }

    /// Report what this endpoint owns: the output the descriptor has not taken,
    /// the ingress its owner has not consumed, and -- before it opens -- the
    /// descriptor it was created with, which carries its own witness.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::ResourceCensus;
    /// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    ///
    /// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// let mut endpoint = NativeEndpoint::create(ours.into(), true, true);
    /// endpoint.write(b"frame");
    /// endpoint.restore_ingress(b"raw".to_vec());
    /// let mut census = ResourceCensus::new(&[]);
    /// endpoint.census(&mut census);
    /// let snapshot = census.finish();
    /// assert_eq!(snapshot.payload_bytes, 8);
    /// assert!(snapshot.payload_storage >= 8);
    /// assert_eq!(snapshot.owned_fds, 1);
    /// assert_eq!(snapshot.registrations, 0);
    /// assert_eq!(snapshot.faults, 0);
    /// ```
    #[cfg(soma_internal_resource_probe)]
    pub fn census(&self, census: &mut crate::census::resource_census::ResourceCensus) {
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

    /// Change the owner's read gate and explicitly queue a newly permitted read.
    /// Call after the owner has consumed input and applied maintenance policy; cached readiness
    /// need not raise another edge. This does not consume or clear buffered input.
    ///
    /// # Examples
    ///
    /// Re-enabling an idle endpoint queues work without a new reactor edge:
    ///
    /// ```
    /// use std::sync::Arc;
    ///
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    /// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// # let mut resources = IoResources::default();
    /// # let ready = Arc::new(EndpointReadyQueue::default());
    /// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut endpoint = NativeEndpoint::create(ours.into(), false, false);
    /// # endpoint.restore_ingress(b"partial".to_vec());
    /// # endpoint.open(&mut resources, &ready);
    /// assert_eq!(ready.pop(), None);
    /// endpoint.set_read_enabled(true);
    /// assert_eq!(ready.pop(), endpoint.source());
    /// endpoint.set_read_enabled(true);
    /// assert_eq!(ready.pop(), None);
    /// endpoint.set_read_enabled(false);
    /// assert_eq!(endpoint.service(), [None, None]);
    /// assert_eq!(endpoint.ingress(), b"partial");
    /// # NativeEndpoint::begin_close_set(&mut resources, &mut [&mut endpoint]).unwrap();
    /// ```
    pub fn set_read_enabled(&mut self, enabled: bool) {
        let was_enabled = mem::replace(&mut self.read_enabled, enabled);
        // Readiness that is already set raises no new edge, so the read this
        // permits must be asked for here or it could wait forever.
        if enabled
            && !was_enabled
            && self
                .terminal()
                .is_none()
        {
            self.request_service();
        }
    }

    /// Queue the open endpoint's identity without performing I/O; non-open states have no waker to notify.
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
    /// the endpoint for the next turn instead of going again now. The owner is
    /// responsible for disabling reads until parsing and maintenance permit another.
    /// Interrupted I/O requests another turn; read EOF and PTY EIO stop service as EOF.
    /// Other failures record a terminal cause without retiring the registration or root.
    ///
    /// # Examples
    ///
    /// The owner waits for queued readiness, then services one turn and observes physical write progress:
    ///
    /// ```
    /// use std::io::Read;
    /// use std::sync::Arc;
    ///
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    /// use soma_runtime::native_endpoint::native_endpoint::{EndpointEvent, NativeEndpoint};
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(async {
    /// # let mut resources = IoResources::default();
    /// # let ready = Arc::new(EndpointReadyQueue::default());
    /// # let (ours, mut peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # peer.set_read_timeout(Some(std::time::Duration::from_secs(1))).unwrap();
    /// # let mut endpoint = NativeEndpoint::create(ours.into(), false, true);
    /// # endpoint.open(&mut resources, &ready);
    /// endpoint.write(b"frame");
    /// # let events = tokio::time::timeout(std::time::Duration::from_secs(1), async {
    /// loop {
    ///     std::future::poll_fn(|context| ready.poll_ready(context)).await;
    ///     assert_eq!(ready.pop(), endpoint.source());
    ///     let events = endpoint.service();
    ///     if events != [None, None] {
    ///         break events;
    ///     }
    /// }
    /// # }).await.unwrap();
    /// assert_eq!(
    ///     events,
    ///     [
    ///         Some(EndpointEvent::WriteProgress {
    ///             bytes: 5
    ///         }),
    ///         None
    ///     ]
    /// );
    /// assert_eq!(endpoint.pending_write_bytes(), 0);
    /// let mut bytes = [0; 5];
    /// peer.read_exact(&mut bytes)
    ///     .unwrap();
    /// assert_eq!(&bytes, b"frame");
    /// # NativeEndpoint::begin_close_set(&mut resources, &mut [&mut endpoint]).unwrap();
    /// # });
    /// ```
    pub fn service(&mut self) -> [Option<EndpointEvent>; 2] {
        let EndpointState::Open(endpoint) = &self.state else {
            return [None, None];
        };
        if self
            .terminal()
            .is_some()
        {
            return [None, None];
        }
        let mut context = Context::from_waker(&endpoint.waker);
        let registration = endpoint
            .registration
            .registration();
        let mut again = false;

        // Step 1: one write attempt out of the queued output or, with nothing
        // queued, the writable callback the owner asked for.
        let write = if self.write_enabled
            && !self
                .outgoing
                .pending()
                .is_empty()
        {
            endpoint.poll_write(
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
                return [Some(self.stop(StreamTerminalCause::from_error(&error))), None];
            }
        };

        // Step 2: one read into the owner's buffer.
        let read = if self.read_enabled {
            endpoint.poll_read(&mut context, &mut self.ingress)
        } else {
            Poll::Pending
        };
        let read_event = match read {
            Poll::Pending => None,
            Poll::Ready(Ok(0)) => Some(self.stop(StreamTerminalCause::Eof)),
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
            Poll::Ready(Err(error)) if error.raw_os_error() == Some(rustix_io::Errno::IO.raw_os_error()) => {
                Some(self.stop(StreamTerminalCause::Eof))
            }
            Poll::Ready(Err(error)) => Some(self.stop(StreamTerminalCause::from_error(&error))),
        };

        if again
            && self
                .terminal()
                .is_none()
        {
            self.request_service();
        }
        [write_event, read_event]
    }

    /// Latch the terminal cause so later service/admission stops, without closing the owned resource.
    fn stop(&mut self, cause: StreamTerminalCause) -> EndpointEvent {
        self.terminal = Some(cause);
        EndpointEvent::Terminal {
            cause,
        }
    }

    /// Retire any root retained by failed admission, then mark the endpoint closed.
    /// Cleanup errors leave the failed state intact for retry; other states are unchanged.
    fn try_close_open_failure(&mut self, resources: &mut IoResources) -> Result<(), EndpointCloseError> {
        let EndpointState::Failed {
            retained,
        } = self.state
        else {
            return Ok(());
        };
        if let Some(source) = retained {
            retire_root(resources, source)?;
        }
        self.state = EndpointState::Closed;
        Ok(())
    }

    /// Close distinct, exclusively borrowed endpoints together. Owners deduplicate
    /// shared handles (control `-CC`) before borrowing; every open endpoint is
    /// validated before any of them is touched.
    ///
    /// Fused I/O has no task to join, so the close completes here: dropping an
    /// open endpoint's registration ends its reads and writes without flushing output,
    /// and its root is retired. Buffered bytes remain in the endpoint until its owner
    /// consumes or drops it. A root that cannot be retired yet leaves the endpoint
    /// `Closing` and the error is returned; `poll_close_set` retries it.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::io::Read;
    ///
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    ///
    /// let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// let _context = runtime.enter();
    /// let mut resources = IoResources::default();
    /// let (ours, mut theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    /// let mut endpoint = NativeEndpoint::create(ours.into(), true, true);
    /// endpoint.open(&mut resources, &std::sync::Arc::default());
    /// assert!(
    ///     endpoint
    ///         .source()
    ///         .is_some()
    /// );
    ///
    /// NativeEndpoint::begin_close_set(&mut resources, &mut [&mut endpoint]).unwrap();
    /// // Nothing pinned the root, so the close completed at once and the other side sees EOF.
    /// assert_eq!(endpoint.source(), None);
    /// assert_eq!(
    ///     theirs
    ///         .read(&mut [0; 1])
    ///         .unwrap(),
    ///     0
    /// );
    /// ```
    pub fn begin_close_set(
        resources: &mut IoResources,
        endpoints: &mut [&mut Self],
    ) -> Result<(), EndpointCloseError> {
        for (index, owner) in endpoints
            .iter()
            .enumerate()
        {
            let EndpointState::Open(endpoint) = &owner.state else {
                continue;
            };
            let resource = endpoint
                .source
                .resource();
            let lifecycle = resources.lifecycle(resource)?;
            let shares_root = endpoints[..index].iter().any(|other| {
                matches!(&other.state, EndpointState::Open(other) if other.source.resource() == resource)
            });
            if resources.source(resource)? != endpoint.source
                || !matches!(lifecycle, ResourceLifecycle::Active | ResourceLifecycle::Faulted(_))
                || shares_root
            {
                return Err(EndpointCloseError::InvalidState);
            }
        }

        for endpoint in endpoints.iter_mut() {
            let state = &mut endpoint.state;
            *state = match mem::replace(state, EndpointState::Closed) {
                EndpointState::Pending {
                    ..
                } => EndpointState::Closed,
                EndpointState::Open(endpoint) => EndpointState::Closing {
                    source: endpoint.source,
                },
                other => other,
            };
        }
        Self::poll_close_set(resources, endpoints)
    }

    /// Finish a close started by `begin_close_set`: retire every root that is
    /// still pending. Callers retain every endpoint until this returns `Ok(())`.
    /// Cleanup failures preserve the failing endpoint for retry; earlier endpoints in the set may
    /// already be closed. Pending/open endpoints are invalid here, and no output is flushed.
    ///
    /// # Examples
    ///
    /// Only a close that `begin_close_set` started can be finished here; finishing a closed one again is a no-op:
    ///
    /// ```
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::native_endpoint::native_endpoint::{EndpointCloseError, NativeEndpoint};
    ///
    /// let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// let _context = runtime.enter();
    /// let mut resources = IoResources::default();
    /// let (ours, _theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    /// let mut endpoint = NativeEndpoint::create(ours.into(), true, true);
    /// endpoint.open(&mut resources, &std::sync::Arc::default());
    ///
    /// assert!(matches!(
    ///     NativeEndpoint::poll_close_set(&mut resources, &mut [&mut endpoint]),
    ///     Err(EndpointCloseError::InvalidState)
    /// ));
    /// NativeEndpoint::begin_close_set(&mut resources, &mut [&mut endpoint]).unwrap();
    /// NativeEndpoint::poll_close_set(&mut resources, &mut [&mut endpoint]).unwrap();
    /// ```
    pub fn poll_close_set(
        resources: &mut IoResources,
        endpoints: &mut [&mut Self],
    ) -> Result<(), EndpointCloseError> {
        for endpoint in endpoints.iter_mut() {
            endpoint.try_close_open_failure(resources)?;
            match endpoint.state {
                EndpointState::Closing {
                    source,
                } => {
                    retire_root(resources, source)?;
                    endpoint.state = EndpointState::Closed;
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
        Ok(())
    }
}

impl OpenEndpoint {
    /// Wait for write readiness, then make one write attempt.
    /// False readiness retries after clearing `WouldBlock`; positive short writes clear readiness too.
    /// Zero-byte writes become `WriteZero`, and other readiness/syscall errors are returned unchanged.
    fn poll_write(&self, context: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        let registration = self
            .registration
            .registration();
        loop {
            let mut ready = ready!(registration.poll_write_ready(context))?;
            let attempt = ready.try_io(|descriptor| {
                let written = rustix_io::write(descriptor.get_ref(), bytes)?;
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
    /// Successful bytes append unchanged before returning their count; zero means EOF.
    /// False readiness retries after clearing `WouldBlock`, positive short reads clear readiness,
    /// and other readiness/syscall errors propagate without extending the buffer length.
    fn poll_read(&self, context: &mut Context<'_>, ingress: &mut Vec<u8>) -> Poll<io::Result<usize>> {
        let registration = self
            .registration
            .registration();
        loop {
            let mut ready = ready!(registration.poll_read_ready(context))?;
            ingress.reserve(READ_QUANTUM);
            let attempt = ready.try_io(|descriptor| {
                let spare = &mut ingress.spare_capacity_mut()[..READ_QUANTUM];
                let (filled, _) = rustix_io::read(descriptor.get_ref(), spare)?;
                let read = filled.len();
                // SAFETY: the kernel initialised the first `read` bytes of the
                // spare capacity, which is exactly the range the length now covers.
                unsafe { ingress.set_len(ingress.len() + read) };
                Ok(read)
            });
            if let Ok(result) = attempt {
                // A short read drained what the descriptor had; more data raises a
                // new edge, so the next read waits for it instead of an EAGAIN.
                if matches!(result, Ok(read) if read != 0 && read < READ_QUANTUM) {
                    ready.clear_ready();
                }
                return Poll::Ready(result);
            }
        }
    }
}

/// Retire the root `source` names, which this endpoint no longer holds a registration on.
/// Already closed roots succeed; a different epoch, incompatible lifecycle, pending barrier,
/// or outstanding borrower fails. Faulted roots use explicit failed-resource cleanup.
fn retire_root(resources: &mut IoResources, source: ResourceEpoch) -> Result<(), EndpointCloseError> {
    let resource = source.resource();
    let lifecycle = resources.lifecycle(resource)?;
    if lifecycle == ResourceLifecycle::Closed {
        return Ok(());
    }
    if resources.source(resource)? != source {
        return Err(ResourceOperationError::MissingResource.into());
    }
    match lifecycle {
        ResourceLifecycle::Faulted(_) => {
            return Ok(resources.try_close_failed(resource)?);
        }
        ResourceLifecycle::Active => resources.begin_quiesce(resource, QuiesceIntent::Close)?,
        ResourceLifecycle::Quiescing(QuiesceIntent::Close) => {}
        _ => return Err(EndpointCloseError::InvalidState),
    }
    match resources.finish_quiesce(resource)? {
        QuiesceOutcome::Closed => Ok(()),
        _ => Err(ResourceOperationError::WrongResourceKind.into()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::{self, Read, Write};
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use rustix::io as rustix_io;
    use rustix::net::sockopt;
    use soma_test_harness::child_test::run_isolated_child;
    use soma_test_harness::local_runtime;
    use tokio::time::timeout;

    use super::*;
    use crate::identity::ResourceId;
    use crate::test_fixtures;
    use crate::test_fixtures::EndpointHarness;
    #[cfg(soma_internal_resource_probe)]
    use crate::witness::ledger::LiveCounts;
    #[cfg(soma_internal_resource_probe)]
    use crate::witness::ledger::live_counts;

    const CLOSE_PROTOCOL_CHILD_ENV: &str = "SOMA_WP7_ENDPOINT_CLOSE_CHILD";
    const CLOSE_PROTOCOL_CHILD_TEST: &str =
        "native_endpoint::native_endpoint::tests::close_protocol_pending_barriers_and_failures_child";
    const OPEN_ADMISSION_CHILD_ENV: &str = "SOMA_WP8_ENDPOINT_OPEN_ADMISSION_CHILD";
    const OPEN_ADMISSION_CHILD_TEST: &str =
        "native_endpoint::native_endpoint::tests::open_admission_rollback_and_retry_child";
    const FUSED_IO_CHILD_ENV: &str = "SOMA_ENDPOINT_FUSED_IO_CHILD";
    const FUSED_IO_CHILD_TEST: &str = "native_endpoint::native_endpoint::tests::fused_io_child";

    fn pending_endpoint_fd(fd: OwnedFd) -> NativeEndpoint {
        NativeEndpoint::pending(Descriptor::owned(fd), true, true)
    }

    fn pending_endpoint(stream: UnixStream) -> NativeEndpoint {
        stream
            .set_nonblocking(true)
            .expect("failed to make endpoint test stream nonblocking");
        pending_endpoint_fd(OwnedFd::from(stream))
    }

    fn open_endpoint(driver: &mut EndpointHarness, stream: UnixStream) -> Box<NativeEndpoint> {
        let mut endpoint = Box::new(pending_endpoint(stream));
        let mut io = driver.io_context();
        let (resources, ready) = io
            .io()
            .resources_and_endpoint_ready();
        endpoint.open(resources, ready);
        assert!(matches!(endpoint.state, EndpointState::Open(_)));
        let source = endpoint.source();
        endpoint.open(resources, ready);
        assert_eq!(endpoint.source(), source);
        assert!(matches!(endpoint.state, EndpointState::Open(_)));
        endpoint
    }

    fn open_resource(endpoint: &NativeEndpoint) -> ResourceId {
        match &endpoint.state {
            EndpointState::Open(endpoint) => endpoint
                .source
                .resource(),
            _ => panic!("endpoint is not open"),
        }
    }

    /// Run one endpoint dispatch turn and return what `endpoint` reported.
    fn service_turn(driver: &mut EndpointHarness, endpoint: &mut NativeEndpoint) -> Vec<EndpointEvent> {
        let mut events = Vec::new();
        driver.dispatch_endpoint_turn(|_, source| {
            if endpoint.is_source(source) {
                events.extend(
                    endpoint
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
    async fn stays_idle(driver: &mut EndpointHarness) -> bool {
        timeout(Duration::from_millis(50), driver.wait_for_progress())
            .await
            .is_err()
    }

    /// Wait for the role and serve turns until `endpoint` reports something.
    async fn next_events(
        driver: &mut EndpointHarness,
        endpoint: &mut NativeEndpoint,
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
        driver: &mut EndpointHarness,
        endpoint: &mut NativeEndpoint,
        expected: &[u8],
    ) -> io::Result<()> {
        while endpoint
            .ingress
            .len()
            < expected.len()
        {
            assert_eq!(next_events(driver, endpoint).await?, [EndpointEvent::Output]);
        }
        assert_eq!(
            endpoint
                .ingress
                .as_slice(),
            expected
        );
        Ok(())
    }

    /// The witnessed descriptor resources: roots, leases, descriptors and
    /// reactor registrations. A closed endpoint must give every one back.
    #[cfg(soma_internal_resource_probe)]
    fn descriptor_counts(counts: LiveCounts) -> [usize; 4] {
        [counts.roots, counts.leases, counts.descriptors, counts.registrations]
    }

    /// Every `NativeEndpoint::open` admission failure owes the owner the same
    /// state, whichever step rejected it: the io failure is preserved, the
    /// root is retired, and the ordinary close set retires the endpoint.
    fn assert_open_failure_is_retired(driver: &mut EndpointHarness, endpoint: &mut NativeEndpoint) {
        assert!(
            endpoint.terminal
                == Some(StreamTerminalCause::Failed(IoFailure::from_parts(io::ErrorKind::Other, None))),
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

        NativeEndpoint::begin_close_set(
            driver
                .io_context()
                .io()
                .resources_mut(),
            &mut [endpoint],
        )
        .expect("failed open was not closable through the normal close set");
        assert!(matches!(endpoint.state, EndpointState::Closed));
    }

    #[test]
    fn close_protocol_covers_pending_barriers_and_caller_owned_failures() {
        run_isolated_child(CLOSE_PROTOCOL_CHILD_ENV, CLOSE_PROTOCOL_CHILD_TEST);
    }

    #[test]
    fn close_protocol_pending_barriers_and_failures_child() -> io::Result<()> {
        use std::env;
        if env::var_os(CLOSE_PROTOCOL_CHILD_ENV).is_none() {
            return Ok(());
        }

        local_runtime::run_local(|| async {
            let mut driver = EndpointHarness::start()?;
            #[cfg(soma_internal_resource_probe)]
            let baseline = descriptor_counts(live_counts());
            let mut byte = [0; 1];

            // Pending close owns no runtime resource and closes synchronously.
            let (pending_stream, mut pending_peer) = UnixStream::pair()?;
            let mut pending = Box::new(pending_endpoint(pending_stream));
            NativeEndpoint::begin_close_set(
                driver
                    .io_context()
                    .io()
                    .resources_mut(),
                &mut [pending.as_mut()],
            )
            .expect("pending endpoint close failed");
            assert!(matches!(pending.state, EndpointState::Closed));
            assert_eq!(pending_peer.read(&mut byte)?, 0);

            // Open endpoints have no task to join: the set closes at once,
            // deduplicated, and output the descriptor never took is dropped
            // with the registration instead of being flushed on close.
            let (open_stream, mut open_peer) = UnixStream::pair()?;
            let mut open = open_endpoint(&mut driver, open_stream);
            let (sibling_stream, mut sibling_peer) = UnixStream::pair()?;
            let mut sibling = open_endpoint(&mut driver, sibling_stream);
            let open_root = open_resource(&open);
            let sibling_root = open_resource(&sibling);
            open.write(b"never serviced");
            let unwritten = open.pending_write_bytes();
            assert_eq!(unwritten, b"never serviced".len());
            NativeEndpoint::begin_close_set(
                driver
                    .io_context()
                    .io()
                    .resources_mut(),
                &mut [open.as_mut(), sibling.as_mut()],
            )
            .expect("open endpoint close failed");
            NativeEndpoint::begin_close_set(
                driver
                    .io_context()
                    .io()
                    .resources_mut(),
                &mut [open.as_mut()],
            )
            .expect("repeated shared endpoint close failed");
            for (endpoint, root) in [(&open, open_root), (&sibling, sibling_root)] {
                assert!(matches!(endpoint.state, EndpointState::Closed));
                assert!(
                    endpoint
                        .source()
                        .is_none()
                );
                let mut io = driver.io_context();
                assert!(matches!(
                    io.io()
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
            assert!(service_turn(&mut driver, &mut open).is_empty());
            NativeEndpoint::poll_close_set(
                driver
                    .io_context()
                    .io()
                    .resources_mut(),
                &mut [open.as_mut()],
            )
            .expect("closed endpoint poll failed");

            // A root pinned by an outstanding lease cannot be retired. The
            // endpoint stays Closing, the failure is reported, and the retry
            // after the lease is released closes the now faulted root.
            let (pinned_stream, mut pinned_peer) = UnixStream::pair()?;
            pinned_stream.set_nonblocking(true)?;
            let mut io = driver.io_context();
            let io = io.io();
            let pinned_root = io
                .resources_mut()
                .try_register(UnregisteredResource::fd(OwnedFd::from(pinned_stream)))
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
                .try_lease_quiescing(pinned_root)
                .expect("failed to pin endpoint root");
            let mut pinned = Box::new(NativeEndpoint {
                state: EndpointState::Closing {
                    source: pinned_source,
                },
                ..pending_endpoint(UnixStream::pair()?.0)
            });
            assert!(matches!(
                NativeEndpoint::poll_close_set(
                    driver
                        .io_context()
                        .io()
                        .resources_mut(),
                    &mut [pinned.as_mut()]
                ),
                Err(EndpointCloseError::Resource(ResourceOperationError::InvariantOutstandingLease))
            ));
            assert!(matches!(pinned.state, EndpointState::Closing { .. }));
            drop(pin);
            NativeEndpoint::poll_close_set(
                driver
                    .io_context()
                    .io()
                    .resources_mut(),
                &mut [pinned.as_mut()],
            )
            .expect("pinned endpoint did not close after the pin was released");
            assert!(matches!(pinned.state, EndpointState::Closed));
            assert_eq!(pinned_peer.read(&mut byte)?, 0);

            // The caller keeps an open failure until its last lease is
            // released, then the normal close-set API closes the root.
            let (failure_stream, _failure_peer) = UnixStream::pair()?;
            failure_stream.set_nonblocking(true)?;
            let mut io = driver.io_context();
            let io = io.io();
            let failure_root = io
                .resources_mut()
                .try_register(UnregisteredResource::fd(OwnedFd::from(failure_stream)))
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
            failure.retain_open_failure(io.resources_mut(), failure_source);
            assert!(matches!(
                failure.state,
                EndpointState::Failed {
                    retained: Some(_)
                }
            ));
            assert!(matches!(
                NativeEndpoint::begin_close_set(
                    driver
                        .io_context()
                        .io()
                        .resources_mut(),
                    &mut [failure.as_mut()]
                ),
                Err(EndpointCloseError::Resource(ResourceOperationError::InvariantOutstandingLease))
            ));
            drop(failure_lease);
            NativeEndpoint::begin_close_set(
                driver
                    .io_context()
                    .io()
                    .resources_mut(),
                &mut [failure.as_mut()],
            )
            .expect("caller-owned open failure did not become closable");
            assert!(matches!(failure.state, EndpointState::Closed));
            let mut io = driver.io_context();
            assert!(matches!(
                io.io()
                    .resources()
                    .lifecycle(failure_root),
                Ok(ResourceLifecycle::Closed)
            ));

            drop((pending, open, sibling, pinned, failure));
            #[cfg(soma_internal_resource_probe)]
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
        use std::env;
        if env::var_os(OPEN_ADMISSION_CHILD_ENV).is_none() {
            return Ok(());
        }

        const RETRY_PROBE: &[u8] = b"native endpoint retry";

        local_runtime::run_local(|| async {
            let mut driver = EndpointHarness::start()?;
            #[cfg(soma_internal_resource_probe)]
            let baseline = descriptor_counts(live_counts());
            let mut byte = [0; 1];

            // A registered descriptor whose class cannot be polled fails at
            // the reactor registration, so the rollback starts from a live root.
            let mut unpollable = pending_endpoint_fd(OwnedFd::from(File::open("/dev/null")?));
            let mut io = driver.io_context();
            let (resources, ready) = io
                .io()
                .resources_and_endpoint_ready();
            unpollable.open(resources, ready);
            assert_open_failure_is_retired(&mut driver, &mut unpollable);

            // After rollback a fresh endpoint still opens, reads through
            // the core without any task, and gives its root and registration
            // back through the ordinary close set.
            let (retry_stream, mut retry_peer) = UnixStream::pair()?;
            let mut retry = open_endpoint(&mut driver, retry_stream);
            let mut io = driver.io_context();
            assert_eq!(
                io.io()
                    .resources()
                    .tracked_task_count(),
                0
            );
            retry_peer.write_all(RETRY_PROBE)?;
            read_until(&mut driver, &mut retry, RETRY_PROBE).await?;
            NativeEndpoint::begin_close_set(
                driver
                    .io_context()
                    .io()
                    .resources_mut(),
                &mut [retry.as_mut()],
            )
            .expect("retried endpoint close failed");
            assert!(matches!(retry.state, EndpointState::Closed));
            assert_eq!(retry_peer.read(&mut byte)?, 0, "closed endpoint leaked its descriptor");
            drop((unpollable, retry));
            #[cfg(soma_internal_resource_probe)]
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
        use std::env;
        if env::var_os(FUSED_IO_CHILD_ENV).is_none() {
            return Ok(());
        }

        local_runtime::run_local(|| async {
            let mut driver = EndpointHarness::start()?;
            #[cfg(soma_internal_resource_probe)]
            let baseline = descriptor_counts(live_counts());
            a_read_waits_for_its_owner_and_eof_follows_the_tail(&mut driver).await?;
            a_turn_reads_at_most_one_quantum(&mut driver).await?;
            writes_report_progress_and_wait_for_readiness(&mut driver).await?;
            a_write_callback_waits_for_a_writable_descriptor(&mut driver).await?;
            a_short_write_waits_for_the_reader(&mut driver).await?;
            #[cfg(soma_internal_resource_probe)]
            assert_eq!(
                descriptor_counts(live_counts()),
                baseline,
                "a fused endpoint kept a root, lease, descriptor or registration"
            );
            let mut io = driver.io_context();
            assert_eq!(
                io.io()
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
    async fn a_read_waits_for_its_owner_and_eof_follows_the_tail(
        driver: &mut EndpointHarness,
    ) -> io::Result<()> {
        let (master, slave) = test_fixtures::open_pty()?;
        let mut slave = File::from(slave);
        let mut endpoint = test_fixtures::pending_endpoint(master, true, true);
        let mut io = driver.io_context();
        let (resources, ready) = io
            .io()
            .resources_and_endpoint_ready();
        endpoint.open(resources, ready);
        #[cfg(soma_internal_resource_probe)]
        let registered = live_counts();

        slave.write_all(b"first")?;
        read_until(driver, &mut endpoint, b"first").await?;
        // The owner consumed the read and shut the gate until maintenance.
        endpoint.set_read_enabled(false);

        slave.write_all(b"second")?;
        for _ in 0..4 {
            if stays_idle(driver).await {
                break;
            }
            assert!(
                service_turn(driver, &mut endpoint).is_empty(),
                "the endpoint read again before its owner re-enabled it"
            );
        }
        assert_eq!(
            endpoint
                .ingress
                .as_slice(),
            b"first"
        );

        // Re-enabling queues the endpoint itself: its readiness is still set,
        // so no new edge would ever ask for the read.
        endpoint
            .ingress
            .clear();
        endpoint.set_read_enabled(true);
        read_until(driver, &mut endpoint, b"second").await?;

        // Data written before the slave's last close arrives before its EOF,
        // which a PTY master reports as EIO.
        endpoint
            .ingress
            .clear();
        slave.write_all(b"tail")?;
        drop(slave);
        let mut outputs = 0;
        loop {
            let events = next_events(driver, &mut endpoint).await?;
            match events.as_slice() {
                [EndpointEvent::Output] => outputs += 1,
                [
                    EndpointEvent::Terminal {
                        cause: StreamTerminalCause::Eof,
                    },
                ] => break,
                other => panic!("unexpected PTY events: {other:?}"),
            }
        }
        assert!(outputs >= 1, "EOF overtook the PTY tail");
        assert_eq!(
            endpoint
                .ingress
                .as_slice(),
            b"tail"
        );
        assert_eq!(endpoint.terminal, Some(StreamTerminalCause::Eof));
        assert!(stays_idle(driver).await, "a stopped endpoint kept polling");
        assert!(service_turn(driver, &mut endpoint).is_empty());

        #[cfg(soma_internal_resource_probe)]
        {
            assert_eq!(live_counts().registrations, registered.registrations);
            assert_eq!(live_counts().leases, registered.leases);
        }
        NativeEndpoint::begin_close_set(
            driver
                .io_context()
                .io()
                .resources_mut(),
            &mut [endpoint.as_mut()],
        )
        .expect("PTY endpoint close failed");
        drop(endpoint);
        Ok(())
    }

    /// With far more than a quantum ready, each turn reads exactly one
    /// quantum. The short of a WouldBlock keeps the endpoint queued for the
    /// next turn rather than reading again in this one.
    async fn a_turn_reads_at_most_one_quantum(driver: &mut EndpointHarness) -> io::Result<()> {
        let (stream, mut peer) = UnixStream::pair()?;
        let mut endpoint = open_endpoint(driver, stream);
        let total = 2 * READ_QUANTUM + 7;
        peer.write_all(&vec![b'q'; total])?;

        // The first read waits for the reactor to report the data; after that
        // the readiness stays set and each turn takes one more quantum.
        assert_eq!(next_events(driver, &mut endpoint).await?, [EndpointEvent::Output]);
        assert_eq!(
            endpoint
                .ingress
                .len(),
            READ_QUANTUM
        );
        for expected in [2 * READ_QUANTUM, total] {
            assert_eq!(service_turn(driver, &mut endpoint), [EndpointEvent::Output]);
            assert_eq!(
                endpoint
                    .ingress
                    .len(),
                expected
            );
        }
        // The next attempt finds nothing: its WouldBlock clears readiness and
        // the endpoint waits for the peer instead of being queued again.
        assert!(service_turn(driver, &mut endpoint).is_empty());
        assert!(stays_idle(driver).await);

        NativeEndpoint::begin_close_set(
            driver
                .io_context()
                .io()
                .resources_mut(),
            &mut [endpoint.as_mut()],
        )
        .expect("socket endpoint close failed");
        Ok(())
    }

    /// Every successful write reports its progress to the owner; a refused
    /// write waits for readiness instead of probing again, and the peer
    /// draining its side is what resumes the output, byte for byte.
    async fn writes_report_progress_and_wait_for_readiness(driver: &mut EndpointHarness) -> io::Result<()> {
        let (stream, mut peer) = UnixStream::pair()?;
        sockopt::set_socket_send_buffer_size(&stream, 4096)?;
        let mut endpoint = open_endpoint(driver, stream);
        let payload: Vec<u8> = (0..64 * 1024)
            .map(|index| (index * 31 % 251) as u8)
            .collect();
        endpoint.write(&payload);
        assert_eq!(endpoint.pending_write_bytes(), payload.len());

        // The first write waits for the reactor to report the socket
        // writable; later turns write until the socket refuses more.
        let mut progressed = 0;
        let mut events = next_events(driver, &mut endpoint).await?;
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
            events = service_turn(driver, &mut endpoint);
        }
        assert!((1..payload.len()).contains(&progressed), "the socket did not push back: {progressed}");
        assert_eq!(endpoint.pending_write_bytes(), payload.len() - progressed);
        assert!(stays_idle(driver).await, "a refused write kept retrying instead of waiting for readiness");

        let mut received = Vec::new();
        let mut buffer = vec![0; READ_QUANTUM];
        while received.len() < payload.len() {
            if received.len() < progressed {
                let read = peer.read(&mut buffer)?;
                received.extend_from_slice(&buffer[..read]);
                continue;
            }
            for event in next_events(driver, &mut endpoint).await? {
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

        NativeEndpoint::begin_close_set(
            driver
                .io_context()
                .io()
                .resources_mut(),
            &mut [endpoint.as_mut()],
        )
        .expect("writing endpoint close failed");
        Ok(())
    }

    /// Upstream's control output enables EV_WRITE and is called back only once
    /// the descriptor is writable. With nothing queued and a full pipe, asking
    /// for that callback must wait for the reader, not answer at once.
    async fn a_write_callback_waits_for_a_writable_descriptor(driver: &mut EndpointHarness) -> io::Result<()> {
        use rustix::pipe::{PipeFlags, fcntl_setpipe_size, pipe_with};

        let (reader, writer) = pipe_with(PipeFlags::NONBLOCK)?;
        fcntl_setpipe_size(&writer, 4096)?;
        let mut filled = 0;
        while let Ok(written) = rustix_io::write(&writer, &[b'f'; 512]) {
            filled += written;
        }
        let mut endpoint = test_fixtures::pending_endpoint(writer, false, true);
        let mut io = driver.io_context();
        let (resources, ready) = io
            .io()
            .resources_and_endpoint_ready();
        endpoint.open(resources, ready);
        endpoint.request_writable();
        for _ in 0..4 {
            if stays_idle(driver).await {
                break;
            }
            assert!(service_turn(driver, &mut endpoint).is_empty(), "a full pipe answered the write callback");
        }

        let mut drained = vec![0; filled];
        assert_eq!(rustix_io::read(&reader, &mut drained)?, filled);
        assert_eq!(
            next_events(driver, &mut endpoint).await?,
            [EndpointEvent::WriteProgress {
                bytes: 0
            }]
        );
        // One request earns one callback.
        assert!(stays_idle(driver).await);

        NativeEndpoint::begin_close_set(
            driver
                .io_context()
                .io()
                .resources_mut(),
            &mut [endpoint.as_mut()],
        )
        .expect("pipe endpoint close failed");
        drop(endpoint);
        drop(reader);
        Ok(())
    }

    /// A short write means the pipe is full for now. The endpoint must wait
    /// for its reader to make room, not spend another turn to learn about
    /// EAGAIN: a slow pipe-pane reader otherwise costs two role turns per read.
    async fn a_short_write_waits_for_the_reader(driver: &mut EndpointHarness) -> io::Result<()> {
        use rustix::pipe::{PipeFlags, fcntl_setpipe_size, pipe_with};

        let (reader, writer) = pipe_with(PipeFlags::NONBLOCK)?;
        fcntl_setpipe_size(&writer, 4096)?;
        let mut endpoint = test_fixtures::pending_endpoint(writer, false, true);
        let mut io = driver.io_context();
        let (resources, ready) = io
            .io()
            .resources_and_endpoint_ready();
        endpoint.open(resources, ready);
        endpoint.write(&[b's'; 10_000]);
        assert_eq!(
            next_events(driver, &mut endpoint).await?,
            [EndpointEvent::WriteProgress {
                bytes: 4096
            }]
        );
        assert!(stays_idle(driver).await, "a short write queued the endpoint again instead of waiting");

        let mut drained = vec![0; 4096];
        assert_eq!(rustix_io::read(&reader, &mut drained)?, 4096);
        assert_eq!(
            next_events(driver, &mut endpoint).await?,
            [EndpointEvent::WriteProgress {
                bytes: 4096
            }]
        );
        assert_eq!(endpoint.pending_write_bytes(), 10_000 - 2 * 4096);

        NativeEndpoint::begin_close_set(
            driver
                .io_context()
                .io()
                .resources_mut(),
            &mut [endpoint.as_mut()],
        )
        .expect("pipe endpoint close failed");
        drop(endpoint);
        drop(reader);
        Ok(())
    }

    mod owner_input {
        use super::*;

        /// Given a blocking descriptor, when made an endpoint, then only NONBLOCK changes and fd flags survive.
        #[test]
        fn creation_preserves_status_and_descriptor_flags() {
            use rustix::io;
            // Given
            let (stream, _peer) = UnixStream::pair().expect("endpoint socket");
            let status = fcntl_getfl(&stream).expect("initial status flags");
            let descriptor_flags = io::fcntl_getfd(&stream).expect("initial descriptor flags");
            // When
            let endpoint = NativeEndpoint::create(stream.into(), true, true);
            let descriptor = endpoint
                .descriptor()
                .expect("pending endpoint descriptor");
            // Then
            assert_eq!(
                fcntl_getfl(descriptor).expect("endpoint status flags"),
                status | OFlags::NONBLOCK,
                "endpoint changed unrelated status flags"
            );
            assert_eq!(
                io::fcntl_getfd(descriptor).expect("endpoint descriptor flags"),
                descriptor_flags,
                "endpoint changed close-on-exec"
            );
        }

        /// Given a newly created endpoint, when output is queued before opening, then input and terminal stay empty.
        #[test]
        fn creation_keeps_input_empty_while_writes_are_pending() {
            // Given
            let (stream, _peer) = UnixStream::pair().expect("endpoint socket");
            let mut endpoint = NativeEndpoint::create(stream.into(), true, true);

            // When
            endpoint.write(b"queued\0\xff");

            // Then
            assert!(
                endpoint
                    .ingress
                    .is_empty(),
                "pending writes became input"
            );
            assert_eq!(endpoint.terminal, None, "creation recorded a terminal event");
            assert_eq!(endpoint.pending_write_bytes(), 8);
            assert!(
                endpoint
                    .descriptor()
                    .is_some(),
                "pending endpoint lost its descriptor"
            );
        }

        /// Given binary input with a consumed prefix, when its peer closes, then EOF preserves the unread tail.
        #[test]
        fn eof_keeps_the_unread_binary_tail_and_rejects_new_writes() -> io::Result<()> {
            local_runtime::run_local(|| async {
                // Given
                let mut driver = EndpointHarness::start()?;
                let (stream, mut peer) = UnixStream::pair()?;
                let mut endpoint = open_endpoint(&mut driver, stream);
                peer.write_all(b"old\0\xff\npartial")?;
                read_until(&mut driver, &mut endpoint, b"old\0\xff\npartial").await?;
                endpoint
                    .ingress
                    .drain(..3);

                // When
                drop(peer);
                let events = next_events(&mut driver, &mut endpoint).await?;
                endpoint.write(b"ignored");

                // Then
                assert_eq!(
                    events,
                    [EndpointEvent::Terminal {
                        cause: StreamTerminalCause::Eof
                    }]
                );
                assert_eq!(endpoint.ingress, b"\0\xff\npartial", "EOF discarded unread input");
                assert_eq!(endpoint.terminal, Some(StreamTerminalCause::Eof));
                assert_eq!(endpoint.pending_write_bytes(), 0, "stopped endpoint accepted output");
                assert_eq!(endpoint.service(), [None, None], "terminal event was delivered twice");
                NativeEndpoint::begin_close_set(
                    driver
                        .io_context()
                        .io()
                        .resources_mut(),
                    &mut [endpoint.as_mut()],
                )
                .expect("endpoint close");
                driver
                    .shutdown()
                    .await
            })?
        }
    }
}
