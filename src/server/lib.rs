//! `server` context crate. Paths keep the single-crate form `crate::<context>::…`: this context's tree is the
//! `server` module below, and each context it depends on is imported at this root.

use soma_buffer::buffer;
use soma_client::client;
use soma_config::config;
use soma_control::control;
use soma_deadline::deadline;
use soma_emulator::emulator;
use soma_events::events;
use soma_format::format;
use soma_kernel::kernel;
use soma_language::language;
use soma_mux::mux;
use soma_platform::platform;
use soma_platform::{fatalx, log_debug};
use soma_process::process;
use soma_queue::queue;
use soma_resource_probe::resource_probe;
use soma_runtime as runtime;
use soma_text as text;
use soma_tmux_transport as tmux_transport;
use soma_tty::tty;
use soma_ui::ui;

#[path = "mod.rs"]
pub mod server;

#[cfg(test)]
mod test_allocator {
    #[global_allocator]
    static ALLOCATOR: soma_test_harness::ForkAwareTestAllocator = soma_test_harness::ForkAwareTestAllocator;
}
