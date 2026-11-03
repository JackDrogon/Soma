#[cfg(soma_internal_resource_probe)]
use std::cell::Cell;
use std::future::Future;

// Role-local futures are created and dropped on one thread, so diagnostic counts need no shared ledger.
#[cfg(soma_internal_resource_probe)]
thread_local! {
    static LIVE_TASKS: Cell<usize> = const { Cell::new(0) };
}

/// Counts a future until its own destructor runs, not merely until cancellation is requested.
#[cfg(soma_internal_resource_probe)]
struct TaskLifetime;

#[cfg(soma_internal_resource_probe)]
impl TaskLifetime {
    fn begin() -> Self {
        LIVE_TASKS.with(|count| count.set(count.get() + 1));
        Self
    }
}

#[cfg(soma_internal_resource_probe)]
impl Drop for TaskLifetime {
    fn drop(&mut self) {
        LIVE_TASKS.with(|count| count.set(count.get() - 1));
    }
}

/// Returns the number of task futures that still exist on this thread, for diagnostics only.
///
/// Includes cancelled futures not yet dropped. Finished tasks have dropped their futures and are not counted.
#[cfg(soma_internal_resource_probe)]
pub fn live_tasks() -> usize {
    LIVE_TASKS.with(Cell::get)
}

/// Keeps a diagnostic witness inside the future, including before its first poll.
#[cfg(soma_internal_resource_probe)]
pub(crate) fn counted<F: Future>(future: F) -> impl Future<Output = F::Output> {
    let lifetime = TaskLifetime::begin();
    async move {
        let _lifetime = lifetime;
        future.await
    }
}

/// Leaves ordinary builds unchanged, without a wrapper or diagnostic state.
#[cfg(not(soma_internal_resource_probe))]
pub(crate) fn counted<F: Future>(future: F) -> impl Future<Output = F::Output> {
    future
}

#[cfg(all(test, soma_internal_resource_probe))]
mod tests {
    use std::cell::RefCell;
    use std::future;
    use std::rc::Rc;
    use std::task::Poll;

    use super::*;
    use crate::scheduler::{Phase, Scheduler};
    use crate::scope::Scope;

    #[test]
    fn pending_future_is_counted_until_cancelled_and_drained() {
        let baseline = live_tasks();
        let mut scheduler = Scheduler::new(1);
        let mut scope = Scope::default();
        let phase = Phase::new(0);
        scheduler
            .spawner()
            .spawn(&mut scope, "pending", phase, future::pending());
        assert_eq!(live_tasks(), baseline + 1);
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(phase, 8), 1);
        assert_eq!(live_tasks(), baseline + 1);

        scope.close();
        assert_eq!(live_tasks(), baseline + 1, "cancellation alone does not release the future");
        assert_eq!(scheduler.drain(phase, 8), 1);
        assert_eq!(live_tasks(), baseline);
    }

    #[test]
    fn completed_future_is_not_counted_even_while_scope_retains_its_handle() {
        let baseline = live_tasks();
        let mut scheduler = Scheduler::new(1);
        let mut scope = Scope::default();
        let phase = Phase::new(0);
        scheduler
            .spawner()
            .spawn(&mut scope, "finished", phase, async {});
        assert_eq!(live_tasks(), baseline + 1);
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(phase, 8), 1);
        assert!(scope.is_empty());
        assert_eq!(live_tasks(), baseline);
    }

    #[test]
    fn late_wake_releases_counted_future_after_scheduler_drops() {
        let baseline = live_tasks();
        let mut scheduler = Scheduler::new(1);
        let mut scope = Scope::default();
        // The test holds a task waker independently of the scheduler and future.
        let waiter = Rc::new(RefCell::new(None));
        let task_waiter = Rc::clone(&waiter);
        scheduler
            .spawner()
            .spawn(
                &mut scope,
                "pending",
                Phase::new(0),
                future::poll_fn(move |context| {
                    *task_waiter.borrow_mut() = Some(
                        context
                            .waker()
                            .clone(),
                    );
                    Poll::Pending
                }),
            );
        assert_eq!(live_tasks(), baseline + 1);
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(Phase::new(0), 8), 1);
        drop(scheduler);
        assert_eq!(live_tasks(), baseline + 1);

        let waker = waiter
            .borrow_mut()
            .take()
            .expect("task registered its waker");
        waker.wake();
        assert_eq!(live_tasks(), baseline);
    }

    #[test]
    fn spawning_after_scheduler_drops_leaves_no_counted_futures() {
        let baseline = live_tasks();
        let scheduler = Scheduler::new(1);
        let spawner = scheduler.spawner();
        let mut scope = Scope::default();
        drop(scheduler);
        spawner.spawn(&mut scope, "late", Phase::new(0), future::pending());
        assert_eq!(live_tasks(), baseline);
        spawner.spawn_io_loop(&mut scope, "late-io", Phase::new(0), future::pending());
        assert_eq!(live_tasks(), baseline);
    }
}
