/// Borrowed raw-byte log arguments that preserve non-UTF-8 input through message escaping.
pub mod log_bytes;
/// Explicit message buffers and formatting adapters shared by the exported logging macros.
pub mod log_message;
/// Process log-file lifecycle, verbosity, escaping and fatal diagnostics from tmux's `log.c`.
pub mod logger;

// Expansion targets of the exported `log_debug!`, `fatal!`, `fatalx!` and `log_message!` macros, which other crates use.
