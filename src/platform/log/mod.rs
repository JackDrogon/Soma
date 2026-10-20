mod log_bytes;
mod log_message;
mod logger;

pub use log_bytes::LogBytes;
// Expansion targets of the exported `log_debug!`, `fatal!`, `fatalx!` and `log_message!` macros, which other crates use.
pub use log_message::{BindLogArgument, LogMessage, LogValue};
pub use logger::{fatal_write, fatalx_write, log_write};
pub use logger::{log_add_level, log_close, log_get_level, log_open, log_toggle};
pub use logger::{log_argv_bytes, log_enabled};
