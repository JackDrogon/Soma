use std::collections::VecDeque;
use std::future::Future;
use std::mem;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use async_task::{Builder, Runnable};

use crate::scope::Scope;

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

/// Facts stored beside the future so wakeups retain their home phase and pump budget.
pub(crate) struct TaskMeta {
    name: &'static str,
    home: Phase,
    pump: bool,
    last_run: AtomicU64,
}

/// Only the inbox and driver wake registration cross the task/driver boundary.
struct Shared {
    phase_count: usize,
    inbox: Mutex<VecDeque<Runnable<TaskMeta>>>,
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
    /// A pump may run only once between calls to [`Scheduler::begin_turn`].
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
    ///     .spawn(&mut scope, "work", Phase::new(1), false, async {});
    /// scheduler.begin_turn();
    /// assert_eq!(scheduler.drain(Phase::new(0), 8), 0);
    /// assert_eq!(scheduler.drain(Phase::new(1), 8), 1);
    /// assert!(scope.is_empty());
    /// ```
    pub fn spawn<F>(&self, scope: &mut Scope, name: &'static str, home: Phase, pump: bool, future: F)
    where
        F: Future<Output = ()> + 'static,
    {
        let metadata = TaskMeta {
            name,
            home,
            pump,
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
                move |_| future,
                move |runnable| {
                    shared
                        .inbox
                        .lock()
                        .expect("scheduler inbox poisoned")
                        .push_back(runnable);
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
                inbox: Mutex::new(VecDeque::new()),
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
    /// Deferred pumps count as work because they require a new turn, not another external wakeup.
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
        if !self
            .shared
            .inbox
            .lock()
            .expect("scheduler inbox poisoned")
            .is_empty()
        {
            return Poll::Ready(());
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
        if self
            .shared
            .inbox
            .lock()
            .expect("scheduler inbox poisoned")
            .is_empty()
        {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    }

    /// Advances the turn and restores deferred pumps ahead of later work, preserving their FIFO order.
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
    /// Deferring a pump already serviced this turn does not spend quota.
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
    ///         .spawn(&mut scope, "work", phase, false, async {});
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

            // Step 2: only pumps have a turn fence; ordinary wake chains keep running within quota.
            let metadata = runnable.metadata();
            if metadata.pump {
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
            mem::take(&mut *inbox)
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

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::future;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::task::{Context, Poll, Waker};

    use super::*;
    use crate::test_fixtures::WakeCount;

    #[test]
    fn home_phase_is_the_only_phase_that_runs_a_task() {
        let mut scheduler = Scheduler::new(2);
        let mut scope = Scope::default();
        // The test and its thread-local futures share an observation log, not scheduler access.
        let log = Rc::new(RefCell::new(Vec::new()));
        let task_log = Rc::clone(&log);
        scheduler
            .spawner()
            .spawn(&mut scope, "home", Phase::new(1), false, async move {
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
                false,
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
            .spawn(&mut scope, "a", Phase::new(0), false, async move {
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
    fn pumps_run_once_per_turn_and_return_to_the_front_in_order() {
        let mut scheduler = Scheduler::new(2);
        let mut scope = Scope::default();
        // The test and its pumps share only the order they observed.
        let log = Rc::new(RefCell::new(Vec::new()));
        let phase = Phase::new(0);
        for name in ["first", "second"] {
            let task_log = Rc::clone(&log);
            scheduler
                .spawner()
                .spawn(
                    &mut scope,
                    name,
                    phase,
                    true,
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
            .spawn(&mut scope, "later", phase, false, async move {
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
                .spawn(&mut scope, "work", phase, false, async move {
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
    fn poll_runnable_tracks_inbox_phase_queues_and_deferred_pumps() {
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
            .spawn(&mut scope, "work", Phase::new(1), false, async {});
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
            .spawn(
                &mut scope,
                "pump",
                Phase::new(0),
                true,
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
            .spawn(&mut scope, "parent", Phase::new(0), false, async move {
                spawner.spawn(&mut task_children.borrow_mut(), "child", Phase::new(0), false, async {});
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
            .spawn(&mut Scope::default(), "invalid", Phase::new(1), false, async {});
    }
}
