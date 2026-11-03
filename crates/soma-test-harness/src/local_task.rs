//! The owned result of a task on a test's local runtime.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::task::JoinHandle;

/// A Tokio local-task handle; awaiting propagates cancellation or panic as an I/O error.
pub struct LocalTask<T>(JoinHandle<T>);

impl<T> LocalTask<T> {
    /// Adopts the handle created by the harness's local scheduler.
    pub(crate) fn new(task: JoinHandle<T>) -> Self {
        Self(task)
    }

    /// Observes Tokio's completion flag, which becomes true after the task has stopped running.
    pub fn is_finished(&self) -> bool {
        self.0
            .is_finished()
    }
}

impl<T> Future for LocalTask<T> {
    type Output = io::Result<T>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0)
            .poll(cx)
            .map(|result| result.map_err(io::Error::other))
    }
}
