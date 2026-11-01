//! Command handlers and the execution table that binds them, with the owner continuations from
//! `soma-interaction`, into the queue's `Executor`.
//!
//! The handler groups `buffer`, `client`, `server` share their names with the crates `soma_buffer`,
//! `soma_client`, `soma_server`, which are therefore named by their crate names here.

#[cfg(test)]
mod test_allocator {
    use soma_test_harness::allocator;
    #[global_allocator]
    static ALLOCATOR: allocator::ForkAwareTestAllocator = allocator::ForkAwareTestAllocator;
}

pub(crate) mod buffer;
pub(crate) mod client;
pub(crate) mod display;
pub(crate) mod environment;
/// Conditional execution, shell jobs, source files and wait channels.
pub mod flow;
/// Routes process-job progress and completion to the owning command or formatter.
pub mod jobs;
/// Handlers for installing, listing and removing key bindings.
pub mod key;
pub(crate) mod mode;
pub(crate) mod option;
/// Pane command handlers for layout, process, capture and input operations.
pub mod pane;
/// Advances pane close barriers and queued respawn or pipe operations each role turn.
pub mod pane_lifecycle;
pub(crate) mod prompt;
pub(crate) mod server;
pub(crate) mod session;
/// Command catalogue lookup and execution bindings for handlers and continuations.
pub mod table;
pub(crate) mod window;

/// Handler-layer fixtures: the command fixture running the real execution table.
#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixture: a failed setup step fails the test that called it")]
mod test_fixtures;
