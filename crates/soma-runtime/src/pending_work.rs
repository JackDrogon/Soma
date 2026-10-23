use std::cell::{Cell, RefCell};
use std::task::{Context, Waker};

/// Shared role-local shutdown fence and wake registration for synchronous pending work.
/// Queue owners borrow this same segment; none keeps its own shutdown snapshot or waker.
#[derive(Default)]
pub struct PendingWork {
    shutting_down: Cell<bool>,
    waker: RefCell<Option<Waker>>,
}

impl PendingWork {
    /// Rejects future starts before waking the role to drain existing owners.
    pub fn begin_shutdown(&self) {
        self.shutting_down
            .set(true);
        self.wake();
    }

    /// Reads the live admission fence, including shutdown begun after a caller borrowed this segment.
    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down
            .get()
    }

    /// Registers the waiter only after its caller has checked the concrete pending queues.
    pub fn register(&self, context: &Context<'_>) {
        let mut waker = self
            .waker
            .borrow_mut();
        if !waker
            .as_ref()
            .is_some_and(|registered| registered.will_wake(context.waker()))
        {
            *waker = Some(
                context
                    .waker()
                    .clone(),
            );
        }
    }

    /// Consumes the registered waker after a queue commit, coalescing subsequent synchronous work.
    pub fn wake(&self) {
        let waker = self
            .waker
            .borrow_mut()
            .take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}
