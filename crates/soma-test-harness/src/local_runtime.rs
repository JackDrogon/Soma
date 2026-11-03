//! Running a test's async body on a current-thread Tokio runtime inside a `LocalSet`.

use std::io;
use std::time::{Duration, Instant};

use tokio::runtime::{Builder, Handle, Runtime};
use tokio::task::{self, LocalSet};
use tokio::time;

use crate::local_task::LocalTask;

/// Keeps a current-thread Tokio reactor alive for synchronous resource fixtures.
pub struct LocalRuntime(Runtime);

impl LocalRuntime {
    /// Enables the same I/O and time drivers as `run_local`, without entering a `LocalSet`.
    pub fn try_new() -> io::Result<Self> {
        let runtime = Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()?;
        Ok(Self(runtime))
    }

    /// Enters Tokio's runtime context for resource registration; this does not poll tasks or drive I/O.
    /// Nested guards must be dropped in reverse order, before their runtimes.
    #[must_use]
    pub fn enter(&self) -> impl Sized + '_ {
        self.0
            .enter()
    }

    /// Drives this current-thread reactor until `future` completes, without a `LocalSet`.
    /// Call outside an async runtime; only `run_local` permits spawning local tasks.
    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        self.0
            .block_on(future)
    }

    /// Uses Tokio's nonwaiting shutdown so a fixture may release its private reactor inside another runtime.
    /// Blocking tasks, if any, continue until they return.
    pub fn shutdown_background(self) {
        self.0
            .shutdown_background();
    }
}

/// Tests whether a Tokio runtime context is entered, including synchronous `LocalRuntime::enter` guards.
pub fn is_entered() -> bool {
    Handle::try_current().is_ok()
}

/// Runs `main` to completion on a fresh current-thread runtime with I/O and time drivers, inside a `LocalSet` so the
/// body may spawn `!Send` tasks. The drivers are those of the role runtime (`soma_runtime::runtime_startup`);
/// this crate cannot depend on the event runtime, whose own tests use it.
pub fn run_local<R: Future>(main: impl FnOnce() -> R) -> io::Result<R::Output> {
    let runtime = LocalRuntime::try_new()?;
    let local = LocalSet::new();
    Ok(runtime.block_on(local.run_until(main())))
}

/// Sleeps on Tokio's time driver in the entered runtime; creates the timer when polled.
pub async fn sleep(duration: Duration) {
    time::sleep(duration).await;
}

/// Uses Tokio's cooperative timeout: expiration drops the future and reports `TimedOut`.
/// Requires an entered runtime with its time driver running; a non-yielding future can overrun the deadline.
pub async fn timeout<F: Future>(duration: Duration, future: F) -> io::Result<F::Output> {
    time::timeout(duration, future)
        .await
        .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))
}

/// Applies an absolute standard-clock deadline through Tokio's time driver, with the same behavior as `timeout`.
pub async fn timeout_at<F: Future>(deadline: Instant, future: F) -> io::Result<F::Output> {
    time::timeout_at(deadline.into(), future)
        .await
        .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))
}

/// Schedules a `!Send` task on `run_local`'s Tokio `LocalSet`; dropping the handle detaches it.
pub fn spawn_local<F: Future + 'static>(future: F) -> LocalTask<F::Output>
where
    F::Output: 'static,
{
    LocalTask::new(task::spawn_local(future))
}

/// Yields to Tokio's scheduler once; Tokio does not guarantee which task it polls next.
pub async fn yield_now() {
    task::yield_now().await;
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::future;
    use std::os::unix::net::UnixStream;
    use std::rc::Rc;

    use tokio::net::UnixStream as AsyncUnixStream;

    use super::*;

    /// A cancellation witness owned by the timed future, not by the runtime.
    struct OnDrop<'a>(&'a Cell<bool>);

    impl Drop for OnDrop<'_> {
        fn drop(&mut self) {
            self.0
                .set(true);
        }
    }

    #[test]
    fn entering_scopes_resource_registration_and_restores_the_previous_context() {
        assert!(!is_entered());
        let runtime = LocalRuntime::try_new().unwrap();

        // Drop the registered stream and context guard before their reactor.
        {
            let _entered = runtime.enter();
            assert!(is_entered());
            let (socket, _peer) = UnixStream::pair().unwrap();
            socket
                .set_nonblocking(/* nonblocking */ true)
                .unwrap();
            let _stream = AsyncUnixStream::from_std(socket).unwrap();
        }

        assert!(!is_entered());
        runtime.block_on(sleep(Duration::ZERO));
    }

    #[test]
    fn local_tasks_share_non_send_state_and_deliver_their_result() {
        run_local(|| async {
            // The test and its local task observe the same owner-thread state.
            let observed = Rc::new(Cell::new(0));
            let state = Rc::clone(&observed);
            let task = spawn_local(async move {
                sleep(Duration::ZERO).await;

                state.set(7);
                9
            });
            assert!(!task.is_finished());

            let value = timeout(Duration::from_secs(1), task)
                .await
                .unwrap()
                .unwrap();

            assert_eq!(value, 9);
            assert_eq!(observed.get(), 7);
        })
        .unwrap();
    }

    #[test]
    fn expiration_drops_the_future_before_returning_timed_out() {
        run_local(|| async {
            let was_dropped = Cell::new(false);
            let witness = OnDrop(&was_dropped);
            let pending = async move {
                let _witness = witness;

                future::pending::<()>().await;
            };

            let error = timeout(Duration::ZERO, pending)
                .await
                .unwrap_err();

            assert_eq!(error.kind(), io::ErrorKind::TimedOut);
            assert!(was_dropped.get(), "a timed-out body must not stay alive");
        })
        .unwrap();
    }

    #[test]
    fn absolute_deadlines_accept_ready_results_and_reject_pending_work() {
        run_local(|| async {
            let deadline = Instant::now() + Duration::from_secs(1);
            let value = timeout_at(deadline, future::ready(7))
                .await
                .unwrap();
            assert_eq!(value, 7);

            let error = timeout_at(Instant::now(), future::pending::<()>())
                .await
                .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::TimedOut);

            // Fixture-owned reactors may be released while the surrounding test is async.
            LocalRuntime::try_new()
                .unwrap()
                .shutdown_background();
        })
        .unwrap();
    }
}
