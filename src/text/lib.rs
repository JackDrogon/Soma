//! `text` context crate. Paths keep the single-crate form `crate::<context>::…`: this context's tree is the `text`
//! module below, and each context it depends on is imported at this root.

#[path = "mod.rs"]
pub mod text;
