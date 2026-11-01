//! Control-client transport lifecycle and endpoint-event routing.
//!
//! Ports `control_start()`, `control_ready()`, `control_stop()` and `control_wait_exit()`
//! from upstream `control.c`; native endpoint admission and close barriers run on the owning turn.

pub(crate) mod control_endpoint;
pub(crate) mod control_output;
pub mod control_transport;
pub(crate) mod control_transport_state;
/// Exit-handshake input draining from tmux `control_wait_exit()`.
pub mod control_wait_exit;
