pub mod acs;
pub mod client_terminal;
pub mod dispatch;
pub mod driver;
pub mod features;
pub mod keys;
pub mod term;
mod term_id;
pub mod terminal_key_input;
pub mod tty_state;

use std::time::Duration;

mod client_tty;
pub use client_tty::{
    DragAction, PreparedTtyDispatch, TtyDriveOutcome, TtyDriver, TtyNativeLifecycle, TtyOutputCommand,
    TtyOutputContext, TtyOutputOptions, TtyTransport, TtyViewport, ViewportInput, client_ready, request_time,
    tty_create_log,
};
pub use client_tty::{Tty, TtyFlags};
pub use term::TtyCode;
pub use term_id::TermId;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

const TTY_BLOCK_INTERVAL: Duration = Duration::from_micros(100_000);
pub const TTY_QUERY_TIMEOUT: Duration = Duration::from_secs(5);
