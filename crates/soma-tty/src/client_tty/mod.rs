//! Client terminal ownership and synchronous output.

mod colour_writer;
mod colours;
pub mod tty;
pub mod tty_client;
mod tty_clip;
mod tty_command;
/// Defines synchronous output requests and prepares screen commands for per-client dispatch.
pub mod tty_command_context;
mod tty_cursor;
/// Drives native terminal I/O and the terminal-owned steps of startup and shutdown.
pub mod tty_driver;
/// Defines the terminal transport states mirrored alongside the role's resource table.
pub mod tty_native;
mod tty_output;
/// Projects disjoint client output fields and collects effects for deferred application.
pub mod tty_output_context;
/// Captures option-derived output policy without retaining configuration borrows.
pub mod tty_output_options;
/// Computes and applies the visible window rectangle for a client's terminal.
pub mod tty_viewport;
