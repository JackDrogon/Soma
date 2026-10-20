//! Control-client transport lifecycle and endpoint-event routing.
//!
//! Ports `control_start()`, `control_ready()`, `control_stop()` and `control_wait_exit()`
//! from upstream `control.c`; native endpoint admission and close barriers run on the owning turn.

mod control_endpoint;
mod control_output;
mod control_transport;
mod control_transport_state;
mod control_wait_exit;

pub(in crate::control) use control_endpoint::ControlEndpoint;
pub(in crate::control) use control_output::ControlOutput;
pub(in crate::control) use control_transport::ControlTransport;
pub use control_transport::write_control_parse_error;
pub use control_transport::{
    ControlEndpointOutcome, control_endpoint_event, control_lifecycle_dispatch, next_control_line,
};
pub(super) use control_transport_state::ControlLifecycle;
pub use control_wait_exit::control_wait_exit;
