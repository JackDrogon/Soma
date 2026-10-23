//! `deadline` context crate. Paths keep the single-crate form `crate::<context>::…`: this context's tree is the
//! `deadline` module below, and each context it depends on is imported at this root.

use soma_kernel::kernel;
use soma_runtime as runtime;

#[path = "mod.rs"]
pub mod deadline;
