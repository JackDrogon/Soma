use std::collections::VecDeque;
use std::future::Future;
use std::mem;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use async_task::{Builder, Runnable};

use crate::scope::Scope;
use crate::task_census;

/// A task's home queue, named and ordered by the role driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Phase(usize);

impl Phase {
    /// Names a queue by index; the spawner checks it against its scheduler's phase count.
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    /// Returns the queue index chosen by the role.
    pub const fn index(self) -> usize {
        self.0
    }
}

/// Facts stored beside the future so wakeups retain their home phase and I/O loop turn fence.
pub(crate) struct TaskMeta {
    name: &'static str,
    home: Phase,
    is_io_loop: bool,
    last_run: AtomicU64,
}

/// Only the inbox and driver wake registration cross the task/driver boundary.
struct Shared {
    phase_count: usize,
    inbox: Mutex<Option<VecDeque<Runnable<TaskMeta>>>>,
    waker: Mutex<Option<Waker>>,
}

/// A cheap, `Send + Sync` admission handle, independent of the driver's scheduler borrow.
///
/// Spawn on the driver's thread: thread-local futures must be run and dropped on that same thread.
#[derive(Clone)]
pub struct Spawner {
    // Tasks and external wakers share admission without accessing the driver's phase queues.
    shared: Arc<Shared>,
}

impl Spawner {
    /// Queues a thread-local task in `home` and gives its cancellation handle to `scope`.
    ///
    /// If the scheduler has already been dropped, drops the future immediately without polling it.
    ///
    /// # Panics
    ///
    /// Panics if `home` is outside the scheduler's configured phase count.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_turn::scheduler::{Phase, Scheduler};
    /// use soma_turn::scope::Scope;
    ///
    /// let mut scheduler = Scheduler::new(2);
    /// let mut scope = Scope::default();
    /// scheduler
    ///     .spawner()
    ///     .spawn(&mut scope, "work", Phase::new(1), async {});
    /// scheduler.begin_turn();
    /// assert_eq!(scheduler.drain(Phase::new(0), 8), 0);
    /// assert_eq!(scheduler.drain(Phase::new(1), 8), 1);
    /// assert!(scope.is_empty());
    /// ```
    pub fn spawn<F>(&self, scope: &mut Scope, name: &'static str, home: Phase, future: F)
    where
        F: Future<Output = ()> + 'static,
    {
        self.spawn_task(scope, name, home, false, future);
    }

    /// Queues a stream's read/write loop like [`Spawner::spawn`], except that it runs at most once between calls to
    /// [`Scheduler::begin_turn`]: a later wake in the same turn defers it to the next turn, so one stream cannot
    /// monopolise a turn.
    ///
    /// # Panics
    ///
    /// Panics if `home` is outside the scheduler's configured phase count.
    pub fn spawn_io_loop<F>(&self, scope: &mut Scope, name: &'static str, home: Phase, future: F)
    where
        F: Future<Output = ()> + 'static,
    {
        self.spawn_task(scope, name, home, true, future);
    }

    fn spawn_task<F>(&self, scope: &mut Scope, name: &'static str, home: Phase, is_io_loop: bool, future: F)
    where
        F: Future<Output = ()> + 'static,
    {
        let metadata = TaskMeta {
            name,
            home,
            is_io_loop,
            last_run: AtomicU64::new(0),
        };
        assert!(
            metadata
                .home
                .index()
                < self
                    .shared
                    .phase_count,
            "task {} has a home phase outside the scheduler's phase count",
            metadata.name,
        );

        let shared = Arc::clone(&self.shared);
        let (runnable, task) = Builder::new()
            .metadata(metadata)
            .spawn_local(
                move |_| task_census::counted(future),
                move |runnable| {
                    let rejected = {
                        let mut inbox = shared
                            .inbox
                            .lock()
                            .expect("scheduler inbox poisoned");
                        match inbox.as_mut() {
                            Some(inbox) => {
                                inbox.push_back(runnable);
                                None
                            }
                            None => Some(runnable),
                        }
                    };
                    // After shutdown nobody can run it; retaining it would cycle through the closure's Arc.
                    // Drop outside the lock because a future's destructor may wake or spawn another task.
                    if let Some(runnable) = rejected {
                        drop(runnable);
                        return;
                    }
                    let waker = shared
                        .waker
                        .lock()
                        .expect("scheduler waker poisoned")
                        .take();
                    // Waking may reenter admission; neither lock may be held here.
                    if let Some(waker) = waker {
                        waker.wake();
                    }
                },
            );
        runnable.schedule();
        scope.adopt(name, task);
    }
}

/// Driver-owned phase queues for tasks that run on one thread, never inline in a wake callback.
/// Call [`begin_turn`](Self::begin_turn) before draining the first phase of each turn.
pub struct Scheduler {
    // The driver and spawners share only admission; tasks cannot borrow the scheduler.
    shared: Arc<Shared>,
    queues: Vec<VecDeque<Runnable<TaskMeta>>>,
    deferred: Vec<Runnable<TaskMeta>>,
    turn: u64,
}

impl Scheduler {
    /// Creates `phase_count` queues; the role supplies their names and drain order.
    pub fn new(phase_count: usize) -> Self {
        Self {
            shared: Arc::new(Shared {
                phase_count,
                inbox: Mutex::new(Some(VecDeque::new())),
                waker: Mutex::new(None),
            }),
            queues: (0..phase_count)
                .map(|_| VecDeque::new())
                .collect(),
            deferred: Vec::new(),
            turn: 0,
        }
    }

    /// Returns an admission handle tasks may hold while the driver drains `&mut self`.
    pub fn spawner(&self) -> Spawner {
        Spawner {
            shared: Arc::clone(&self.shared),
        }
    }

    /// Reports queued work, or registers the latest driver waker without losing concurrent admission.
    /// Deferred I/O loops count as work because they require a new turn, not another external wakeup.
    pub fn poll_runnable(&self, context: &mut Context<'_>) -> Poll<()> {
        if !self
            .deferred
            .is_empty()
            || self
                .queues
                .iter()
                .any(|queue| !queue.is_empty())
        {
            return Poll::Ready(());
        }
        {
            let inbox = self
                .shared
                .inbox
                .lock()
                .expect("scheduler inbox poisoned");
            if inbox
                .as_ref()
                .is_some_and(|inbox| !inbox.is_empty())
            {
                return Poll::Ready(());
            }
        }

        *self
            .shared
            .waker
            .lock()
            .expect("scheduler waker poisoned") = Some(
            context
                .waker()
                .clone(),
        );
        // Admission between the first check and registration must not let the driver sleep.
        let inbox = self
            .shared
            .inbox
            .lock()
            .expect("scheduler inbox poisoned");
        if inbox
            .as_ref()
            .is_some_and(|inbox| !inbox.is_empty())
        {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }

    /// Advances the turn and restores deferred I/O loops ahead of later work, preserving their FIFO order.
    pub fn begin_turn(&mut self) {
        self.turn += 1;
        for runnable in self
            .deferred
            .drain(..)
            .rev()
        {
            let home = runnable
                .metadata()
                .home
                .index();
            self.queues[home].push_front(runnable);
        }
    }

    /// Runs up to `quota` runnables in `phase`, including same-phase wakeups produced during the drain.
    /// Deferring an I/O loop already run this turn does not spend quota.
    ///
    /// # Panics
    ///
    /// Panics if `phase` is outside the scheduler's configured phase count.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_turn::scheduler::{Phase, Scheduler};
    /// use soma_turn::scope::Scope;
    ///
    /// let mut scheduler = Scheduler::new(1);
    /// let mut scope = Scope::default();
    /// let phase = Phase::new(0);
    /// for _ in 0..3 {
    ///     scheduler
    ///         .spawner()
    ///         .spawn(&mut scope, "work", phase, async {});
    /// }
    /// scheduler.begin_turn();
    /// assert_eq!(scheduler.drain(phase, 2), 2);
    /// assert_eq!(scheduler.drain(phase, 2), 1);
    /// ```
    pub fn drain(&mut self, phase: Phase, quota: usize) -> usize {
        let mut ran = 0;
        while ran < quota {
            // Step 1: route wakeups without holding the inbox lock while a task runs.
            self.sort_inbox();
            let Some(runnable) = self.queues[phase.index()].pop_front() else {
                break;
            };

            // Step 2: only I/O loops have a turn fence; ordinary wake chains keep running within quota.
            let metadata = runnable.metadata();
            if metadata.is_io_loop {
                if metadata
                    .last_run
                    .load(Ordering::Relaxed)
                    == self.turn
                {
                    self.deferred
                        .push(runnable);
                    continue;
                }
                metadata
                    .last_run
                    .store(self.turn, Ordering::Relaxed);
            }
            runnable.run();
            ran += 1;
        }
        ran
    }

    /// Detaches a FIFO batch so task execution never overlaps an inbox lock.
    fn sort_inbox(&mut self) {
        let inbox = {
            let mut inbox = self
                .shared
                .inbox
                .lock()
                .expect("scheduler inbox poisoned");
            let Some(inbox) = inbox.as_mut() else {
                return;
            };
            mem::take(inbox)
        };
        for runnable in inbox {
            let home = runnable
                .metadata()
                .home
                .index();
            self.queues[home].push_back(runnable);
        }
    }
}

impl Drop for Scheduler {
    fn drop(&mut self) {
        let inbox = self
            .shared
            .inbox
            .lock()
            .expect("scheduler inbox poisoned")
            .take();
        // async-task's Runnable::drop cancels the task and drops its future:
        // https://docs.rs/async-task/4.7.1/async_task/struct.Runnable.html
        // Close admission first, then release futures outside the lock so destructors can wake or spawn.
        drop(inbox);
        self.queues
            .clear();
        self.deferred
            .clear();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::Arc;
    use std::task::{Context, Poll, Waker};
    use std::{array, future};

    use super::*;
    use crate::test_fixtures::WakeCount;

    /// The test and future share a flag to observe destruction independently of polling.
    struct DropFlag(Rc<Cell<bool>>);

    impl Drop for DropFlag {
        fn drop(&mut self) {
            self.0
                .set(true);
        }
    }

    #[test]
    fn dropping_scope_after_scheduler_drops_pending_future() {
        let mut scheduler = Scheduler::new(1);
        let mut scope = Scope::default();
        let dropped = Rc::new(Cell::new(false));
        let flag = DropFlag(Rc::clone(&dropped));
        scheduler
            .spawner()
            .spawn(&mut scope, "pending", Phase::new(0), async move {
                let _flag = flag;
                future::pending::<()>().await;
            });
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(Phase::new(0), 8), 1);
        assert!(!dropped.get());

        drop(scheduler);
        assert!(!dropped.get(), "the idle task is still owned by its scope");
        drop(scope);
        assert!(dropped.get(), "dropping the scope after the scheduler must release the pending future");
    }

    #[test]
    fn dropping_scheduler_drops_inbox_phase_queues_and_deferred_futures() {
        let mut scheduler = Scheduler::new(3);
        let mut scope = Scope::default();
        let dropped: [Rc<Cell<bool>>; 4] = array::from_fn(|_| Rc::new(Cell::new(false)));
        for (index, phase) in [Phase::new(1), Phase::new(2)]
            .into_iter()
            .enumerate()
        {
            let flag = DropFlag(Rc::clone(&dropped[index]));
            scheduler
                .spawner()
                .spawn(&mut scope, "queued", phase, async move {
                    let _flag = flag;
                    future::pending::<()>().await;
                });
        }
        let flag = DropFlag(Rc::clone(&dropped[2]));
        scheduler
            .spawner()
            .spawn_io_loop(&mut scope, "deferred", Phase::new(0), async move {
                let _flag = flag;
                future::poll_fn(|context| {
                    context
                        .waker()
                        .wake_by_ref();
                    Poll::<()>::Pending
                })
                .await;
            });
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(Phase::new(0), 8), 1);
        assert_eq!(scheduler.queues[1].len(), 1);
        assert_eq!(scheduler.queues[2].len(), 1);
        assert_eq!(
            scheduler
                .deferred
                .len(),
            1
        );

        let flag = DropFlag(Rc::clone(&dropped[3]));
        scheduler
            .spawner()
            .spawn(&mut scope, "inbox", Phase::new(0), async move {
                let _flag = flag;
                future::pending::<()>().await;
            });
        assert!(
            dropped
                .iter()
                .all(|flag| !flag.get())
        );
        drop(scheduler);
        assert!(
            dropped
                .iter()
                .all(|flag| flag.get())
        );
        assert!(scope.is_empty());
    }

    #[test]
    fn wake_after_scheduler_drops_releases_pending_future() {
        let mut scheduler = Scheduler::new(1);
        let mut scope = Scope::default();
        let dropped = Rc::new(Cell::new(false));
        let flag = DropFlag(Rc::clone(&dropped));
        // The test retains the task's waker after the scheduler releases its queues.
        let waiter = Rc::new(RefCell::new(None));
        let task_waiter = Rc::clone(&waiter);
        scheduler
            .spawner()
            .spawn(&mut scope, "pending", Phase::new(0), async move {
                let _flag = flag;
                future::poll_fn(move |context| {
                    *task_waiter.borrow_mut() = Some(
                        context
                            .waker()
                            .clone(),
                    );
                    Poll::<()>::Pending
                })
                .await;
            });
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(Phase::new(0), 8), 1);
        drop(scheduler);
        assert!(!dropped.get());

        let waker = waiter
            .borrow_mut()
            .take()
            .expect("task registered its waker");
        waker.wake();
        assert!(dropped.get());
        assert!(scope.is_empty());
    }

    #[test]
    fn spawn_after_scheduler_drops_releases_future_without_polling() {
        let scheduler = Scheduler::new(1);
        let spawner = scheduler.spawner();
        let mut scope = Scope::default();
        drop(scheduler);
        for is_io_loop in [false, true] {
            let dropped = Rc::new(Cell::new(false));
            let flag = DropFlag(Rc::clone(&dropped));
            let future = async move {
                let _flag = flag;
                panic!("a task admitted after shutdown must never be polled");
            };
            if is_io_loop {
                spawner.spawn_io_loop(&mut scope, "late-io", Phase::new(0), future);
            } else {
                spawner.spawn(&mut scope, "late", Phase::new(0), future);
            }
            assert!(dropped.get());
            assert!(scope.is_empty());
        }
    }

    #[test]
    fn home_phase_is_the_only_phase_that_runs_a_task() {
        let mut scheduler = Scheduler::new(2);
        let mut scope = Scope::default();
        // The test and its thread-local futures share an observation log, not scheduler access.
        let log = Rc::new(RefCell::new(Vec::new()));
        let task_log = Rc::clone(&log);
        scheduler
            .spawner()
            .spawn(&mut scope, "home", Phase::new(1), async move {
                task_log
                    .borrow_mut()
                    .push("home");
            });
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(Phase::new(0), 8), 0);
        assert!(
            log.borrow()
                .is_empty()
        );
        assert_eq!(scheduler.drain(Phase::new(1), 8), 1);
        assert_eq!(*log.borrow(), ["home"]);
    }

    /// Exercises the same wake chain with either a same-phase or a later-phase waiter.
    fn assert_wake_chain(home: Phase) {
        let mut scheduler = Scheduler::new(2);
        let mut scope = Scope::default();
        // Both futures and the test observe the same local log and transfer one waiter waker.
        let log = Rc::new(RefCell::new(Vec::new()));
        let waiter = Rc::new(RefCell::new(None::<Waker>));
        let task_log = Rc::clone(&log);
        let task_waiter = Rc::clone(&waiter);
        let mut first_poll = true;
        scheduler
            .spawner()
            .spawn(
                &mut scope,
                "b",
                home,
                future::poll_fn(move |context| {
                    if first_poll {
                        first_poll = false;
                        *task_waiter.borrow_mut() = Some(
                            context
                                .waker()
                                .clone(),
                        );
                        return Poll::Pending;
                    }
                    task_log
                        .borrow_mut()
                        .push("b");
                    Poll::Ready(())
                }),
            );
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(home, 8), 1);

        let task_log = Rc::clone(&log);
        scheduler
            .spawner()
            .spawn(&mut scope, "a", Phase::new(0), async move {
                task_log
                    .borrow_mut()
                    .push("a");
                let waker = waiter
                    .borrow_mut()
                    .take()
                    .expect("b registered its waker");
                waker.wake();
            });
        let same_phase = home == Phase::new(0);
        assert_eq!(scheduler.drain(Phase::new(0), 8), if same_phase { 2 } else { 1 });
        if !same_phase {
            assert_eq!(*log.borrow(), ["a"]);
            assert_eq!(scheduler.drain(home, 8), 1);
        }
        assert_eq!(*log.borrow(), ["a", "b"]);
    }

    #[test]
    fn wake_from_another_phase_waits_for_home_in_the_same_turn() {
        assert_wake_chain(Phase::new(1));
    }

    #[test]
    fn same_phase_wake_chain_runs_in_one_drain() {
        assert_wake_chain(Phase::new(0));
    }

    #[test]
    fn io_loops_run_once_per_turn_and_return_to_the_front_in_order() {
        let mut scheduler = Scheduler::new(2);
        let mut scope = Scope::default();
        // The test and its tasks share only the order they observed.
        let log = Rc::new(RefCell::new(Vec::new()));
        let phase = Phase::new(0);
        for name in ["first", "second"] {
            let task_log = Rc::clone(&log);
            scheduler
                .spawner()
                .spawn_io_loop(
                    &mut scope,
                    name,
                    phase,
                    future::poll_fn(move |context| {
                        task_log
                            .borrow_mut()
                            .push(name);
                        context
                            .waker()
                            .wake_by_ref();
                        Poll::Pending
                    }),
                );
        }
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(phase, 8), 2);
        assert_eq!(scheduler.drain(phase, 8), 0);
        assert_eq!(*log.borrow(), ["first", "second"]);

        let task_log = Rc::clone(&log);
        scheduler
            .spawner()
            .spawn(&mut scope, "later", phase, async move {
                task_log
                    .borrow_mut()
                    .push("later");
            });
        assert_eq!(scheduler.drain(Phase::new(1), 8), 0);
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(phase, 8), 3);
        assert_eq!(*log.borrow(), ["first", "second", "first", "second", "later"]);
        scope.close();
        scheduler.begin_turn();
        scheduler.drain(phase, 8);
    }

    #[test]
    fn quota_retains_fifo_leftovers_for_the_next_drain() {
        let mut scheduler = Scheduler::new(1);
        let mut scope = Scope::default();
        // Futures and the test share the log to observe the quota boundary.
        let log = Rc::new(RefCell::new(Vec::new()));
        let phase = Phase::new(0);
        for value in 0..3 {
            let task_log = Rc::clone(&log);
            scheduler
                .spawner()
                .spawn(&mut scope, "work", phase, async move {
                    task_log
                        .borrow_mut()
                        .push(value);
                });
        }
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(phase, 0), 0);
        assert_eq!(scheduler.drain(phase, 2), 2);
        assert_eq!(*log.borrow(), [0, 1]);
        assert_eq!(scheduler.drain(phase, 2), 1);
        assert_eq!(*log.borrow(), [0, 1, 2]);
    }

    #[test]
    fn poll_runnable_tracks_inbox_phase_queues_and_deferred_io_loops() {
        let mut scheduler = Scheduler::new(2);
        let mut scope = Scope::default();
        // Wake implementations need shared ownership because Waker retains their counters.
        let old = Arc::new(WakeCount::default());
        let current = Arc::new(WakeCount::default());
        let old_waker = Waker::from(Arc::clone(&old));
        let waker = Waker::from(Arc::clone(&current));
        assert!(
            scheduler
                .poll_runnable(&mut Context::from_waker(&old_waker))
                .is_pending()
        );
        let mut context = Context::from_waker(&waker);
        assert!(
            scheduler
                .poll_runnable(&mut context)
                .is_pending()
        );

        scheduler
            .spawner()
            .spawn(&mut scope, "work", Phase::new(1), async {});
        assert_eq!(old.count(), 0);
        assert_eq!(current.count(), 1);
        assert!(
            scheduler
                .poll_runnable(&mut context)
                .is_ready()
        );
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(Phase::new(0), 8), 0);
        assert!(
            scheduler
                .poll_runnable(&mut context)
                .is_ready()
        );
        assert_eq!(scheduler.drain(Phase::new(1), 8), 1);
        assert!(
            scheduler
                .poll_runnable(&mut context)
                .is_pending()
        );

        scheduler
            .spawner()
            .spawn_io_loop(
                &mut scope,
                "io-loop",
                Phase::new(0),
                future::poll_fn(|context| {
                    context
                        .waker()
                        .wake_by_ref();
                    Poll::Pending
                }),
            );
        assert_eq!(scheduler.drain(Phase::new(0), 8), 1);
        assert!(
            scheduler
                .poll_runnable(&mut context)
                .is_ready()
        );
        scope.close();
        scheduler.begin_turn();
        scheduler.drain(Phase::new(0), 8);
        assert!(
            scheduler
                .poll_runnable(&mut context)
                .is_pending()
        );
    }

    #[test]
    fn running_task_can_spawn_without_borrowing_the_scheduler() {
        let mut scheduler = Scheduler::new(1);
        let spawner = scheduler.spawner();
        let _: &dyn Send = &spawner;
        let _: &dyn Sync = &spawner;
        let mut scope = Scope::default();
        // The parent and test retain the child's cancellation owner independently of the scheduler.
        let children = Rc::new(RefCell::new(Scope::default()));
        let task_children = Rc::clone(&children);
        scheduler
            .spawner()
            .spawn(&mut scope, "parent", Phase::new(0), async move {
                spawner.spawn(&mut task_children.borrow_mut(), "child", Phase::new(0), async {});
            });
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(Phase::new(0), 8), 2);
        assert!(
            children
                .borrow()
                .is_empty()
        );
    }

    #[test]
    #[should_panic(expected = "task invalid has a home phase outside the scheduler's phase count")]
    fn invalid_home_phase_panics_at_spawn() {
        let scheduler = Scheduler::new(1);
        scheduler
            .spawner()
            .spawn(&mut Scope::default(), "invalid", Phase::new(1), async {});
    }
}
