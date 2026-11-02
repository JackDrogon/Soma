//! Character identities shared by keys and grid cells: the packed 32-bit character, the role's character table,
//! UTF-8 algorithms whose logging is chosen statically through a diagnostics hook, and tmux's object-name rules.

/// Validates object names and sanitizes untrusted ones (tmux `check_name`, `clean_name`).
pub mod name;
pub mod packed_char;
pub mod utf8;
