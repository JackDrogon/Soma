use crate::runtime::flow::ResourceEpoch;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::task::{Context, Poll, Wake, Waker};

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
    pub fn len(&self) -> usize {
        self.lock()
            .ready
            .len()
    }

    /// Take the oldest queued endpoint. From here on it may queue itself again.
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
