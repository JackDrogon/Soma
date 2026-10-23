//! `resource_probe` context crate. Paths keep the single-crate form `crate::<context>::…`: this context's tree is
//! the `resource_probe` module below, and each context it depends on is imported at this root.

// Only the recording build reads the census; the ordinary twin needs nothing from the runtime.
#[cfg(soma_internal_resource_probe)]
use soma_runtime as runtime;

#[path = "mod.rs"]
pub mod resource_probe;
