use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::task::{Context, Poll, Wake, Waker};

use crate::flow::write_protocol::ResourceEpoch;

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

    /// Queue this identity once until popped; an expired weak queue leaves no core or resource alive.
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

/// Fused resources that asked to be serviced, oldest first. Each waker is queued
/// at most once; the role polls the queue and services what it holds. Endpoints
/// and IPC peers each have a queue of their own.
///
/// # Examples
///
/// Repeated notifications coalesce until the identity is popped:
///
/// ```
/// use std::sync::Arc;
///
/// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
/// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
///
/// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::fd(ours.into())).unwrap();
/// # let source = resources.source(resource).unwrap();
/// let ready = Arc::new(EndpointReadyQueue::default());
/// let waker = ready.waker(source);
/// waker.wake_by_ref();
/// waker.wake_by_ref();
/// assert_eq!(ready.len(), 1);
/// assert_eq!(ready.pop(), Some(source));
/// assert_eq!(ready.pop(), None);
/// waker.wake_by_ref();
/// assert_eq!(ready.pop(), Some(source));
/// ```
#[derive(Default)]
pub struct EndpointReadyQueue {
    state: Mutex<ReadyState>,
}

/// Locked readiness identities and the role waker waiting for the next enqueue.
/// Queued wakers carry no fd or owner reference, and their link back to the queue is weak.
#[derive(Default)]
struct ReadyState {
    ready: VecDeque<Arc<EndpointWaker>>,
    role: Option<Waker>,
}

impl EndpointReadyQueue {
    /// The waker the resource `source` polls its registration with.
    ///
    /// # Examples
    ///
    /// Clones of one waker share its queued flag:
    ///
    /// ```
    /// use std::sync::Arc;
    ///
    /// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    /// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    ///
    /// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(ours.into())).unwrap();
    /// # let source = resources.source(resource).unwrap();
    /// # let ready = Arc::new(EndpointReadyQueue::default());
    /// let waker = ready.waker(source);
    /// let cloned = waker.clone();
    /// waker.wake_by_ref();
    /// cloned.wake_by_ref();
    /// assert_eq!(ready.len(), 1);
    /// assert_eq!(ready.pop(), Some(source));
    /// cloned.wake();
    /// assert_eq!(ready.pop(), Some(source));
    /// ```
    pub fn waker(self: &Arc<Self>, source: ResourceEpoch) -> Waker {
        Waker::from(Arc::new(EndpointWaker {
            source,
            queued: AtomicBool::new(false),
            queue: Arc::downgrade(self),
        }))
    }

    /// Borrow the identity queue, accepting poisoned state because it owns no partially updated I/O.
    fn lock(&self) -> MutexGuard<'_, ReadyState> {
        // Nothing panics while holding the lock, and a queue of identities is
        // valid in any state a panic could have left it in.
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Append an already deduplicated waker and wake the role after releasing the queue lock.
    /// The caller's queued flag is responsible for preventing duplicate entries for that waker.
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
    ///
    /// # Examples
    ///
    /// Polling readiness does not consume the queued identity:
    ///
    /// ```
    /// use std::sync::Arc;
    /// use std::task::{Context, Poll, Waker};
    ///
    /// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    /// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    ///
    /// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(ours.into())).unwrap();
    /// # let source = resources.source(resource).unwrap();
    /// # let ready = Arc::new(EndpointReadyQueue::default());
    /// let mut context = Context::from_waker(Waker::noop());
    /// assert_eq!(ready.poll_ready(&mut context), Poll::Pending);
    /// ready
    ///     .waker(source)
    ///     .wake();
    /// assert_eq!(ready.poll_ready(&mut context), Poll::Ready(()));
    /// assert_eq!(ready.pop(), Some(source));
    /// assert_eq!(ready.poll_ready(&mut context), Poll::Pending);
    /// ```
    pub fn poll_ready(&self, context: &mut Context<'_>) -> Poll<()> {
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

    /// Number of queued readiness identities at this instant; counting does not consume or service them.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::sync::Arc;
    ///
    /// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    /// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    ///
    /// # let (ours, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(ours.into())).unwrap();
    /// # let source = resources.source(resource).unwrap();
    /// # let ready = Arc::new(EndpointReadyQueue::default());
    /// assert_eq!(ready.len(), 0);
    /// let waker = ready.waker(source);
    /// waker.wake_by_ref();
    /// waker.wake_by_ref();
    /// assert_eq!(ready.len(), 1);
    /// assert_eq!(ready.len(), 1);
    /// assert_eq!(ready.pop(), Some(source));
    /// assert_eq!(ready.len(), 0);
    /// ```
    pub fn len(&self) -> usize {
        self.lock()
            .ready
            .len()
    }

    /// Whether no endpoint is queued.
    pub fn is_empty(&self) -> bool {
        self.lock()
            .ready
            .is_empty()
    }

    /// Take the oldest queued endpoint. From here on it may queue itself again.
    ///
    /// # Examples
    ///
    /// Requeued work goes behind the identities still waiting:
    ///
    /// ```
    /// use std::sync::Arc;
    ///
    /// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    /// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    ///
    /// # let (first, second) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let first = resources.try_register(UnregisteredResource::fd(first.into())).unwrap();
    /// # let second = resources.try_register(UnregisteredResource::fd(second.into())).unwrap();
    /// # let first = resources.source(first).unwrap();
    /// # let second = resources.source(second).unwrap();
    /// # let ready = Arc::new(EndpointReadyQueue::default());
    /// let first_waker = ready.waker(first);
    /// let second_waker = ready.waker(second);
    /// first_waker.wake_by_ref();
    /// second_waker.wake_by_ref();
    /// assert_eq!(ready.pop(), Some(first));
    /// first_waker.wake_by_ref();
    /// assert_eq!(ready.pop(), Some(second));
    /// assert_eq!(ready.pop(), Some(first));
    /// assert_eq!(ready.pop(), None);
    /// ```
    pub fn pop(&self) -> Option<ResourceEpoch> {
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
