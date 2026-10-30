//! `emulator` context crate. Paths keep the single-crate form `crate::<context>::…`: this context's tree is the
//! `emulator` module below, and each context it depends on is imported at this root.

use soma_buffer::buffer;
use soma_deadline::deadline;
use soma_kernel::kernel;
use soma_platform::platform;
use soma_platform::{fatalx, log_debug};
use soma_process::process;
use soma_runtime as runtime;
use soma_text as text;

#[path = "mod.rs"]
pub mod emulator;

#[cfg(test)]
mod test_allocator {
    #[global_allocator]
    static ALLOCATOR: soma_test_harness::ForkAwareTestAllocator = soma_test_harness::ForkAwareTestAllocator;
}
