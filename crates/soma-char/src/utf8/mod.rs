//! Shared text algorithms with statically selected diagnostics.

/// Character assembly and decoding with statically selected text diagnostics.
pub mod character;
/// Logging and fatal-error hooks for shared character and width algorithms.
pub mod diagnostics;
/// Text measurement, padding and escaping using the role's width overrides.
pub mod width;
