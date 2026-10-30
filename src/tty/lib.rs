//! `tty` context crate. Paths keep the single-crate form `crate::<context>::…`: this context's tree is the `tty`
//! module below, and each context it depends on is imported at this root.

use soma_config::config;
use soma_deadline::deadline;
use soma_emulator::emulator;
use soma_kernel::kernel;
use soma_mux::mux;
use soma_platform::platform;
use soma_platform::{fatalx, log_debug};
use soma_runtime as runtime;
use soma_terminfo as terminfo;
use soma_text as text;

#[path = "mod.rs"]
pub mod tty;

#[cfg(test)]
mod test_allocator {
    #[global_allocator]
    static ALLOCATOR: soma_test_harness::ForkAwareTestAllocator = soma_test_harness::ForkAwareTestAllocator;
}
