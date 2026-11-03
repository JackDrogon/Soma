use async_task::Task;

use crate::scheduler::TaskMeta;

/// Owns a group of tasks; closing or dropping the scope cancels every task it still owns.
///
/// While the scheduler exists, cancellation does not drop a pending future inside the caller's borrow.
/// async-task reschedules an idle canceled task for the scheduler to drop its future. If the scheduler is
/// already gone, the schedule callback drops the future immediately instead.
#[derive(Default)]
pub struct Scope {
    tasks: Vec<(&'static str, Task<(), TaskMeta>)>,
}

impl Scope {
    /// Retains cancellation ownership, pruning completed tasks before admitting another one.
    pub(crate) fn adopt(&mut self, name: &'static str, task: Task<(), TaskMeta>) {
        self.tasks
            .retain(|(_, task)| !task.is_finished());
        self.tasks
            .push((name, task));
    }

    /// Cancels every owned task; their futures are reclaimed when the scheduler next runs them,
    /// or immediately if the scheduler is already gone.
    pub fn close(&mut self) {
        self.tasks
            .clear();
    }

    /// Counts live tasks, excluding completed handles that will be pruned on the next spawn.
    pub fn len(&self) -> usize {
        self.tasks
            .iter()
            .filter(|(_, task)| !task.is_finished())
            .count()
    }

    /// Returns whether every owned task has finished or been canceled.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::future::{self, Future};
    use std::pin::Pin;
    use std::rc::Rc;
    use std::task::{Context, Poll};

    use super::*;
    use crate::scheduler::{Phase, Scheduler};

    /// The test and future share counters to distinguish cancellation from another poll.
    struct TrackedFuture {
        polls: Rc<Cell<usize>>,
        dropped: Rc<Cell<bool>>,
    }

    impl Future for TrackedFuture {
        type Output = ();

        fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<()> {
            self.polls
                .set(
                    self.polls
                        .get()
                        + 1,
                );
            Poll::Pending
        }
    }

    impl Drop for TrackedFuture {
        fn drop(&mut self) {
            self.dropped
                .set(true);
        }
    }

    #[test]
    fn close_cancels_idle_tasks_and_drain_drops_without_polling_again() {
        let mut scheduler = Scheduler::new(2);
        let mut scope = Scope::default();
        let polls = Rc::new(Cell::new(0));
        let dropped = Rc::new(Cell::new(false));
        let home = Phase::new(1);
        scheduler
            .spawner()
            .spawn(
                &mut scope,
                "idle",
                home,
                TrackedFuture {
                    polls: Rc::clone(&polls),
                    dropped: Rc::clone(&dropped),
                },
            );
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(home, 8), 1);
        assert_eq!(polls.get(), 1);
        assert_eq!(scope.len(), 1);
        scope.close();
        scope.close();
        assert_eq!(scope.len(), 0);
        assert!(!dropped.get(), "close must not drop a future inside the caller's borrow");
        assert_eq!(scheduler.drain(Phase::new(0), 8), 0);
        assert!(!dropped.get());
        assert_eq!(scheduler.drain(home, 8), 1);
        assert!(dropped.get());
        assert_eq!(polls.get(), 1);
    }

    #[test]
    fn dropping_scope_cancels_a_task_before_its_first_poll() {
        let mut scheduler = Scheduler::new(1);
        let mut scope = Scope::default();
        let polls = Rc::new(Cell::new(0));
        let dropped = Rc::new(Cell::new(false));
        scheduler
            .spawner()
            .spawn(
                &mut scope,
                "queued",
                Phase::new(0),
                TrackedFuture {
                    polls: Rc::clone(&polls),
                    dropped: Rc::clone(&dropped),
                },
            );
        drop(scope);
        assert!(!dropped.get());
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(Phase::new(0), 8), 1);
        assert_eq!(polls.get(), 0);
        assert!(dropped.get());
    }

    #[test]
    fn adopting_prunes_finished_handles_and_len_counts_only_live_tasks() {
        let mut scheduler = Scheduler::new(1);
        let mut scope = Scope::default();
        let phase = Phase::new(0);
        assert!(scope.is_empty());
        scheduler
            .spawner()
            .spawn(&mut scope, "finished", phase, async {});
        assert_eq!(scope.len(), 1);
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(phase, 8), 1);
        assert_eq!(scope.len(), 0);
        assert!(scope.is_empty());
        assert_eq!(
            scope
                .tasks
                .len(),
            1
        );
        scheduler
            .spawner()
            .spawn(&mut scope, "live", phase, future::pending());
        assert_eq!(scope.len(), 1);
        assert_eq!(
            scope
                .tasks
                .len(),
            1
        );
        assert_eq!(scope.tasks[0].0, "live");
        scope.close();
        assert_eq!(scheduler.drain(phase, 8), 1);
    }
}
