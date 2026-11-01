//! OS adaptation and BSD compat: logging, getopt, shell and paths, PTYs, accounts, regex and fnmatch. The logging
//! macros are exported at this crate's root (`soma_platform::log_debug!`).

// The `close_from` fork tests arm the allocation trap, which needs the fork-aware allocator as this test binary's.
#[cfg(test)]
mod test_allocator {
    use soma_test_harness::allocator;
    #[global_allocator]
    static ALLOCATOR: allocator::ForkAwareTestAllocator = allocator::ForkAwareTestAllocator;
}

/// Process logging and byte-preserving message formatting corresponding to tmux's `log.c`.
pub mod log;

pub mod account;
pub mod bytes;
/// Allocation-free descriptor-range closure for child exec, with a Linux procfs fallback.
pub mod close_from;
pub mod command_words;
/// Fixed Linux path constants used for shell, environment and terminal defaults.
pub mod defaults;
/// Diagnostic logging of raw environment entries without filtering hidden variables.
pub mod environment;
/// Shell-style wildcard matching with byte and UTF-8 character interpretations.
pub mod fnmatch;
pub mod get_opt;
pub mod glob;
/// Restricted layout JSON trees, parsing and serialization corresponding to tmux's `json.c`.
pub mod json;
/// Linux process, terminal and clock queries corresponding to tmux's `osdep-linux.c`.
pub mod osdep_linux;
/// Byte-regex matching with tmux's case-folding, newline and capture-offset conventions.
pub mod posix_regex;
/// Argv-derived program names and decimal fallback names for signals.
pub mod process_name;
pub mod pty;
mod query;
/// Shell selection, validation, argv naming and raw-byte path expansion.
pub mod shell;
/// Best-effort raw-byte writes and explicit flushes to the process standard streams.
pub mod stdio;
/// Shell command execution preserving libc `system` signal handling and raw wait status.
pub mod system;
/// Terminal-setting application preserving Linux's inherited input-baud-rate convention.
pub mod termios;
pub mod text_diagnostics;
pub mod x11_colour;
