//! Shared text algorithms with statically selected diagnostics.

mod character;
pub(super) mod diagnostics;
mod width;

pub use character::{append, character_to_wide, from_wide, has_whitespace};
pub use diagnostics::TextDiagnostics;
pub use width::{characters, contains, is_valid, pad, sanitize, strvis, strvis_into, width};
