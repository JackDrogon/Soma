//! `client` context crate. Paths keep the single-crate form `crate::<context>::…`: this context's tree is the
//! `client` module below, and each context it depends on is imported at this root.

use soma_config::config;
use soma_emulator::emulator;
use soma_kernel::kernel;
use soma_mux::mux;
use soma_platform::platform;
use soma_platform::{fatal, fatalx, log_debug};
use soma_process::process;
use soma_queue::queue;
use soma_runtime::runtime;
use soma_text::text;
use soma_tmux_transport::tmux_transport;
use soma_tty::tty;

#[path = "mod.rs"]
pub mod client;
