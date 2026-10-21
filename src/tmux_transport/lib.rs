//! `tmux_transport` context crate. Paths keep the single-crate form `crate::<context>::…`: this context's tree is
//! the `tmux_transport` module below, and each context it depends on is imported at this root.

use soma_kernel::kernel;
use soma_platform::platform;
use soma_platform::{fatal, log_debug};
use soma_runtime::runtime;

#[path = "mod.rs"]
pub mod tmux_transport;
