//! `process` context crate. Paths keep the single-crate form `crate::<context>::…`: this context's tree is the
//! `process` module below, and each context it depends on is imported at this root.

use soma_kernel::kernel;
use soma_platform::platform;
use soma_platform::{fatal, log_debug};
use soma_resource_probe::resource_probe;
use soma_runtime as runtime;
use soma_text as text;

#[path = "mod.rs"]
pub mod process;

// The fork and exec tests arm the allocation trap, which needs the fork-aware allocator as this test binary's.
#[cfg(test)]
mod test_allocator {
    #[global_allocator]
    static ALLOCATOR: soma_test_harness::ForkAwareTestAllocator = soma_test_harness::ForkAwareTestAllocator;
}
