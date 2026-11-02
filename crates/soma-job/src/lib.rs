//! Background commands: run a shell command, stream its output to an owner with backpressure, and report when it
//! ends. Starting the child is `soma-child`'s; this crate owns the job table and transports.

// The job spawn contracts arm the allocation trap, which needs the fork-aware allocator as this test binary's.
#[cfg(test)]
mod test_allocator {
    use soma_test_harness::allocator;
    #[global_allocator]
    static ALLOCATOR: allocator::ForkAwareTestAllocator = allocator::ForkAwareTestAllocator;
}

/// Background-job state, policy flags and notification subscriptions.
pub mod job;
/// Short-lived joint borrows of runtime facilities and job owners.
pub mod job_io;
/// Job admission, child start and supervised transport startup.
pub mod job_launch;
/// Role-owned job storage, event handling and completion through transport quiescence.
pub mod job_registry;
/// Requests raised outside job borrows, applied at the role's next turn.
pub mod job_requests;
/// Bounded job progress routes and transport control messages.
pub mod job_transport;
/// Job I/O fixture backing and a signal-driven job driver for this crate's tests.
#[cfg(test)]
mod test_fixtures;
