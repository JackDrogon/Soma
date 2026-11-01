use std::future::Future;

#[cfg(soma_internal_resource_probe)]
use super::ledger::LEDGER;

/// A resource whose real lifetime the census follows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Tracked {
    /// A spawned future, alive until its own destructor runs. Completing is
    /// not dying: a finished but unreaped task no longer owns a future, while
    /// a task whose abort has only been requested still does.
    Task,
    /// One owned descriptor, alive until it is really closed. Moving it does
    /// not change the count; duplicating it adds one.
    #[cfg(soma_internal_resource_probe)]
    Descriptor,
    /// One reactor registration, alive until the registration itself drops.
    /// Descriptors and registrations are independent: an immediate descriptor
    /// and a restore lease never register.
    Registration,
    /// One resource root. The witness belongs to the allocation the root
    /// shares with its leases, not to the table entry that points at it, so a
    /// table dropped while a lease is outstanding still reports the root it
    /// failed to release.
    Root,
    /// One lease handed to a borrower, witnessed on the borrower itself. A
    /// lease that outlived every table that knew about it is still a lease.
    Lease,
}

/// A witness that one `Tracked` resource exists.
///
/// Dropping the witness is the only way to stop counting, so a witness placed
/// inside the resource it describes makes the count follow the resource
/// through every move, clone of its owner and change of owner.
#[cfg(soma_internal_resource_probe)]
pub(crate) struct Lifetime {
    tracked: Tracked,
}

/// Zero-sized lifetime witness in builds without the resource probe; owns no resource or counter.
#[cfg(not(soma_internal_resource_probe))]
pub(crate) struct Lifetime(());

impl Lifetime {
    /// Begin counting one resource on this thread; drop must release it on the same role thread.
    #[cfg(soma_internal_resource_probe)]
    pub(crate) fn begin(tracked: Tracked) -> Self {
        LEDGER.with(|ledger| ledger.hold(ledger.counter(tracked), 1));
        Self {
            tracked,
        }
    }

    /// Creates an empty lifetime marker without retaining a resource or touching a diagnostic ledger.
    #[cfg(not(soma_internal_resource_probe))]
    pub(crate) fn begin(_tracked: Tracked) -> Self {
        Self(())
    }
}

#[cfg(soma_internal_resource_probe)]
impl Drop for Lifetime {
    /// Release the resource count when its carrier is destroyed, recording mismatched accounting as a fault.
    fn drop(&mut self) {
        LEDGER.with(|ledger| ledger.release(ledger.counter(self.tracked), 1));
    }
}

/// A spawned future that holds a task witness for exactly as long as the
/// future exists.
///
/// Tokio drops a task's future the moment it completes and keeps only the
/// output until the task is reaped. Counting witnesses therefore counts live
/// futures, not unreaped slots, which is the difference between "still
/// running" and "not yet joined".
pub(crate) fn watch<F: Future>(future: F) -> impl Future<Output = F::Output> {
    let witness = Lifetime::begin(Tracked::Task);
    async move {
        let _witness = witness;
        future.await
    }
}

#[cfg(not(soma_internal_resource_probe))]
const _: () = assert!(size_of::<Lifetime>() == 0);

#[cfg(test)]
#[cfg(soma_internal_resource_probe)]
mod tests {
    use std::future::pending;

    use tokio::task::{JoinSet, LocalSet};

    use super::watch;
    use crate::runtime_startup::build_current_thread;
    use crate::witness::ledger::live_counts;

    #[test]
    fn a_completed_task_stops_being_live_before_it_is_reaped() {
        let runtime = build_current_thread().expect("failed to build the witness test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let baseline = live_counts();
            let mut tasks = JoinSet::new();
            let blocked = tasks.spawn_local(watch(pending::<()>()));
            tasks.spawn_local(watch(async {}));
            assert_eq!(live_counts().tasks - baseline.tasks, 2);

            // Yielding lets the second task finish. Its output is still
            // unreaped, but its future is destroyed, so it is no longer live.
            tokio::task::yield_now().await;
            assert_eq!(tasks.len(), 2, "the finished task is still unreaped");
            assert_eq!(live_counts().tasks - baseline.tasks, 1);

            blocked.abort();
            while tasks
                .join_next()
                .await
                .is_some()
            {}
            assert_eq!(live_counts().tasks - baseline.tasks, 0);
        }));
    }
}
