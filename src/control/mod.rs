mod control_borrow;
mod control_clients;
mod control_guard;
mod control_output_queue;
mod control_replies;
mod control_state;
mod control_store;
mod control_subscriptions;
mod output_message;
mod transport;

pub use control_borrow::ControlBorrow;
pub use control_clients::{ControlClients, control_notification};
pub use control_guard::ControlGuard;
pub use control_state::ControlState;
pub use control_state::ControlWindowSize;
pub use control_store::ControlStore;
pub use control_subscriptions::control_sub_change;
pub use transport::control_wait_exit;
pub use transport::write_control_parse_error;
pub use transport::{
    ControlEndpointOutcome, control_endpoint_event, control_lifecycle_dispatch, next_control_line,
};

pub(super) const CONTROL_MAXIMUM_REPLY_BUFFER: usize = 64 * 1024 * 1024;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
