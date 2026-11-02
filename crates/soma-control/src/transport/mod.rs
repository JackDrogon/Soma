//! Control-client stdio lifecycle and the events its tasks report.
//!
//! Ports `control_start()`, `control_ready()`, `control_stop()` and `control_wait_exit()`
//! from upstream `control.c`; the role opens the descriptors and runs the stdio tasks.

/// The client's stdio streams, immediate sink and the state their tasks wait on.
pub mod control_stdio;
pub mod control_transport;
/// Exit-handshake input draining from tmux `control_wait_exit()`.
pub mod control_wait_exit;
