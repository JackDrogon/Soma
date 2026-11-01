//! Command execution core: the queue, targets, arguments, the parser driver, pending owner operations and
//! configuration loading. Handlers and interaction controllers live in `soma-handlers` and `soma-interaction`
//! and reach the queue only through the `Executor` bindings the composition root installs.
//!
//! The core modules `parser`, `queue` share their names with the crates `soma_parser`, `soma_queue`, which are
//! therefore named by their crate names here.

#[cfg(test)]
mod test_allocator {
    use soma_test_harness::allocator;
    #[global_allocator]
    static ALLOCATOR: allocator::ForkAwareTestAllocator = allocator::ForkAwareTestAllocator;
}

pub mod command_borrow;
/// Configuration loading and startup completion orchestration from tmux `cfg.c`.
pub mod configuration;
/// Starts deferred format jobs and commits their output to formatting state.
pub mod format_jobs;
pub mod pending;

pub mod args;
pub mod parser;
pub mod queue;
pub mod target;
/// Wait-for channel orchestration shared by the `wait-for` handler and queue owners.
pub mod wait;

/// Command-layer fixtures, synthetic commands and adapters to private execution steps.
#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixture: a failed setup step fails the test that called it")]
mod test_fixtures;
