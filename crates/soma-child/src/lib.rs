//! Child processes: freeze everything a child needs before fork, start it on a terminal, socket pair or pipe,
//! and let it exec with only async-signal-safe steps. Callers own the returned pid and descriptor; nothing here
//! knows what the child is for.

// The fork and exec tests arm the allocation trap, which needs the fork-aware allocator as this test binary's.
#[cfg(test)]
mod test_allocator {
    use soma_test_harness::allocator;
    #[global_allocator]
    static ALLOCATOR: allocator::ForkAwareTestAllocator = allocator::ForkAwareTestAllocator;
}

/// Immutable envp views and variable replacements backed by parent-owned preparation storage.
pub mod child_envp;
/// Signals a parent sends to a child or its process group.
pub mod child_signal;
pub mod exec;
/// Prebuilt signal dispositions and saved masks for allocation-free child exec setup.
pub mod exec_signal_state;
mod exec_string;
/// A command fed by and feeding a pipe, with its descriptor wiring and child trampoline.
pub mod pipe_spawn;
/// Owned argument strings and stable argv views prepared before fork.
pub mod prepared_argv;
pub mod prepared_environment;
pub mod prepared_exec;
/// Shell basename and login-prefix preparation for the child's argv zero.
pub mod prepared_shell_argv0;
pub mod process_environment;
/// A program on its own terminal: the terminal fork and its child trampoline.
pub mod pty_spawn;
/// A shell command on a socket pair or terminal, with working-directory fallback.
pub mod shell_spawn;
#[cfg(feature = "usdt-probes")]
pub mod spawn_probe;
/// Fork probes and child-exec test helpers for this crate's tests.
#[cfg(test)]
mod test_fixtures;
/// Child state changes as `waitpid()` reports them, and collecting them.
pub mod wait_status;
