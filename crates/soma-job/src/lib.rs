//! Background commands: run a shell command, keep its output for an owner, and report when it ends. Starting the
//! child is `soma-child`'s; this crate owns the job table, and each job's stream lives in the role's resource table.

#![feature(future_join)]

// The job spawn contracts arm the allocation trap, which needs the fork-aware allocator as this test binary's.
#[cfg(test)]
mod test_allocator {
    use soma_test_harness::allocator;
    #[global_allocator]
    static ALLOCATOR: allocator::ForkAwareTestAllocator = allocator::ForkAwareTestAllocator;
}

/// Background-job state, policy flags and notification subscriptions.
pub mod job;
/// Per-job completion futures and their output or cancellation result.
pub mod job_completion;
/// Job admission and child start, opening the job's stream.
pub mod job_launch;
/// Role-owned job storage, session reports and completion.
pub mod job_registry;
/// Requests raised outside job borrows, applied at the role's next turn.
pub mod job_requests;
/// A job stream's reader and writer, and what they report to the role.
pub mod job_session;
/// Job I/O fixture backing and a signal-driven job driver for this crate's tests.
#[cfg(test)]
mod test_fixtures;
