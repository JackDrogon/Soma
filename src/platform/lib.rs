//! `platform` context crate. Paths keep the single-crate form `crate::<context>::…`: this context's tree is the
//! `platform` module below, and each context it depends on is imported at this root. The logging macros are
//! exported at this crate's root (`soma_platform::log_debug!`).

use soma_kernel::kernel;
use soma_text as text;

#[path = "mod.rs"]
pub mod platform;

// The `close_from` fork tests arm the allocation trap, which needs the fork-aware allocator as this test binary's.
#[cfg(test)]
mod test_allocator {
    #[global_allocator]
    static ALLOCATOR: soma_test_harness::ForkAwareTestAllocator = soma_test_harness::ForkAwareTestAllocator;
}
