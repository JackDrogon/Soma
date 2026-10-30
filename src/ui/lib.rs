//! `ui` context crate. Paths keep the single-crate form `crate::<context>::…`: this context's tree is the `ui`
//! module below, and each context it depends on is imported at this root.

use soma_buffer::buffer;
use soma_client::client;
use soma_config::config;
use soma_deadline::deadline;
use soma_emulator::emulator;
use soma_events::events;
use soma_format::format;
use soma_kernel::kernel;
use soma_language::language;
use soma_mux::mux;
use soma_platform::platform;
use soma_platform::{fatalx, log_debug};
use soma_queue::queue;
use soma_runtime as runtime;
use soma_text as text;
use soma_tty::tty;

#[path = "mod.rs"]
pub mod ui;
