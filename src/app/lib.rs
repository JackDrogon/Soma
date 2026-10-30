//! `app` context crate: the composition root and role drivers. Paths keep the single-crate form
//! `crate::<context>::…`: this context's tree is the `app` module below, and every context is imported at this root.

use soma_buffer::buffer;
use soma_client::client;
use soma_command::command;
use soma_config::config;
use soma_connection::connection;
use soma_control::control;
use soma_deadline::deadline;
use soma_emulator::emulator;
use soma_events::events;
use soma_format::format;
use soma_kernel::kernel;
use soma_language::language;
use soma_mux::mux;
use soma_platform::platform;
use soma_platform::{fatal, fatalx, log_debug};
use soma_process::process;
use soma_queue::queue;
use soma_resource_probe::resource_probe;
use soma_runtime as runtime;
use soma_server::server;
use soma_text as text;
use soma_tmux_transport as tmux_transport;
use soma_tty::tty;
use soma_ui::ui;

#[path = "mod.rs"]
pub mod app;

// The fork tests' allocation trap and the allocation counters need the fork-aware allocator as this binary's allocator.
#[cfg(test)]
mod test_allocator {
    #[global_allocator]
    static ALLOCATOR: soma_test_harness::ForkAwareTestAllocator = soma_test_harness::ForkAwareTestAllocator;
}
