//! Client terminal ownership and synchronous output.

mod colour_writer;
mod colours;
mod tty;
mod tty_client;
mod tty_clip;
mod tty_command;
mod tty_command_context;
mod tty_cursor;
pub(crate) mod tty_driver;
mod tty_native;
mod tty_output;
mod tty_output_context;
mod tty_output_options;
mod tty_viewport;

pub use tty::DragAction;
pub use tty::{Tty, TtyFlags};
pub use tty_client::{request_time, tty_create_log};
pub use tty_command_context::{PreparedTtyDispatch, TtyOutputCommand, client_ready};
pub use tty_driver::{TtyDriveOutcome, TtyDriver, TtyTransport};
pub use tty_native::TtyNativeLifecycle;
pub use tty_output_context::TtyEffects;
pub use tty_output_context::TtyOutputContext;
pub use tty_output_options::TtyOutputOptions;
pub use tty_viewport::{TtyViewport, ViewportInput};

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_hooks {
    pub use super::tty::test_hooks::{
        UNKNOWN_ROW, clear_output, connect_output, current_attributes, cursor_column, cursor_row,
        deadline_orders, input, input_mut, invalidate_attributes, key_expired, last_column, last_mouse,
        last_requests, last_row, lifecycle, new, queue_output, region_upper, set_cursor_row, set_cursor_x,
        set_pending_requests, set_region, set_width,
    };
}
