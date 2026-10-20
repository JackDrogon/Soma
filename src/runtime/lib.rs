//! `runtime` context crate. Paths keep the single-crate form `crate::<context>::…`: this context's tree is the
//! `runtime` module below, and each context it depends on is imported at this root.

use soma_kernel::kernel;

#[path = "mod.rs"]
pub mod runtime;
