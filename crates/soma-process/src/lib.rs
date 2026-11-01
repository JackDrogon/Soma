//! Child processes: pane spawn, jobs and their transports, exec preparation and the process role.

// The fork and exec tests arm the allocation trap, which needs the fork-aware allocator as this test binary's.
#[cfg(test)]
mod test_allocator {
    use soma_test_harness::allocator;
    #[global_allocator]
    static ALLOCATOR: allocator::ForkAwareTestAllocator = allocator::ForkAwareTestAllocator;
}

/// Immutable envp views and variable replacements backed by parent-owned preparation storage.
pub mod child_envp;
pub mod exec;
/// Prebuilt signal dispositions and saved masks for allocation-free child exec setup.
pub mod exec_signal_state;
mod exec_string;
/// Background-job state, notification subscriptions and explicit owner-release responsibilities.
pub mod job;
/// Job admission, parent-side exec preparation, fork and supervised transport startup.
pub mod job_launch;
/// Role-owned job storage, event handling and completion through transport quiescence.
pub mod job_registry;
/// Bounded job progress routes and transport control messages.
pub mod job_transport;
/// Pane process companions, PTY I/O state and child startup support.
pub mod pane;
/// Parent-prepared pipe-pane descriptor wiring and the child exec trampoline.
pub mod pipe_pane_spawn_data;
/// Owned argument strings and stable argv views prepared before fork.
pub mod prepared_argv;
pub mod prepared_environment;
pub mod prepared_exec;
/// Shell basename and login-prefix preparation for the child's argv zero.
pub mod prepared_shell_argv0;
/// Process-role bootstrap, daemon socket handoff, signal policy and exit intent.
pub mod process;
pub mod process_environment;
/// Short-lived joint borrows of runtime facilities, process identity and job owners.
pub mod process_io;
/// Pane process companion storage and deferred job requests for the role driver.
pub mod process_state;
/// Process-I/O fixture backing and local child-exec test helpers without application-root dependencies.
#[cfg(test)]
mod test_fixtures;

/// USDT spawn kind for a pane process.
#[cfg(feature = "usdt-probes")]
pub(crate) const SPAWN_PANE: u8 = 1;
/// USDT spawn kind for a background job.
#[cfg(feature = "usdt-probes")]
pub(crate) const SPAWN_JOB: u8 = 2;
/// USDT spawn kind for a pipe-pane process.
#[cfg(feature = "usdt-probes")]
pub const SPAWN_PIPE_PANE: u8 = 3;
