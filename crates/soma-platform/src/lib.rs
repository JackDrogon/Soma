//! OS adaptation and BSD compat: getopt, shell and paths, PTYs, terminal settings, accounts, globbing and OS error
//! text. Logging is in `soma-log`; pure text algorithms are in `soma-text`.

// The `close_from` fork tests arm the allocation trap, which needs the fork-aware allocator as this test binary's.
#[cfg(test)]
mod test_allocator {
    use soma_test_harness::allocator;
    #[global_allocator]
    static ALLOCATOR: allocator::ForkAwareTestAllocator = allocator::ForkAwareTestAllocator;
}

pub mod account;
/// Allocation-free descriptor-range closure for child exec, with a Linux procfs fallback.
pub mod close_from;
/// Fixed Linux path constants used for shell, environment and terminal defaults.
pub mod defaults;
pub mod get_opt;
pub mod glob;
pub mod os_error;
/// Linux process, terminal and clock queries corresponding to tmux's `osdep-linux.c`.
pub mod osdep_linux;
/// Argv-derived program names and decimal fallback names for signals.
pub mod process_name;
pub mod pty;
mod query;
/// Shell selection, validation, argv naming and raw-byte path expansion.
pub mod shell;
/// Default and ignored signal dispositions, safe to apply in a post-fork child.
pub mod signal_disposition;
/// Best-effort raw-byte writes and explicit flushes to the process standard streams.
pub mod stdio;
/// Shell command execution preserving libc `system` signal handling and raw wait status.
pub mod system;
/// Terminal-setting application preserving Linux's inherited input-baud-rate convention.
pub mod termios;
