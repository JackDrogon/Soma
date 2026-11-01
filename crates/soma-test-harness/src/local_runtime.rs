//! Running a test's async body on a current-thread Tokio runtime inside a `LocalSet`.

use std::io;

use tokio::runtime::Builder;
use tokio::task::LocalSet;

/// Runs `main` to completion on a fresh current-thread runtime with I/O and time drivers, inside a `LocalSet` so the
/// body may spawn `!Send` tasks. The drivers are those of the role runtime (`soma_runtime::runtime_startup`);
/// this crate cannot depend on the event runtime, whose own tests use it.
pub fn run_local<R: Future>(main: impl FnOnce() -> R) -> io::Result<R::Output> {
    let runtime = Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?;
    let local = LocalSet::new();
    Ok(runtime.block_on(local.run_until(main())))
}
