//! Client terminal ownership and synchronous output.

mod colour_writer;
mod colours;
mod tty;
mod tty_client;
mod tty_clip;
mod tty_command;
mod tty_command_context;
mod tty_cursor;
pub(in crate::tty) mod tty_driver;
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
