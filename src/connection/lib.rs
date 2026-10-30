//! `connection` context crate. Paths keep the single-crate form `crate::<context>::…`: this context's tree is
//! the `connection` module below, and each context it depends on is imported at this root.

use soma_client::client;
use soma_command::command;
use soma_control::control;
use soma_events::events;
use soma_kernel::kernel;
use soma_platform::log_debug;
use soma_platform::platform;
use soma_process::process;
use soma_runtime as runtime;
use soma_server::server;
use soma_tmux_transport as tmux_transport;

#[path = "mod.rs"]
pub mod connection;

#[cfg(test)]
mod test_allocator {
    #[global_allocator]
    static ALLOCATOR: soma_test_harness::ForkAwareTestAllocator = soma_test_harness::ForkAwareTestAllocator;
}
