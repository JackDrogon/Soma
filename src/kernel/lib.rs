//! `kernel` context crate. Paths keep the single-crate form `crate::<context>::…`: this context's tree is the
//! `kernel` module below, and each context it depends on is imported at this root.

use soma_text as text;

#[path = "mod.rs"]
pub mod kernel;
