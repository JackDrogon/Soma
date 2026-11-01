//! Decoding terminal keys, mouse reports and query replies.

/// Builds and matches each terminal's raw, terminfo and user-defined key sequences.
pub mod key_trie;
mod parse_result;
mod tables;
pub mod tty_keys;
