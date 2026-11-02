//! Process logging (tmux `log.c`): the log file, verbosity, byte-preserving messages, fatal exits, and the logged
//! diagnostics plugged into the shared character algorithms. The logging macros are exported at this crate's root
//! (`soma_log::log_debug!`).

/// Borrowed raw-byte log arguments that preserve non-UTF-8 input through message escaping.
pub mod log_bytes;
/// Explicit message buffers and formatting adapters shared by the exported logging macros.
pub mod log_message;
/// Process log-file lifecycle, verbosity, escaping and fatal diagnostics from tmux's `log.c`.
pub mod logger;
pub mod text_diagnostics;
