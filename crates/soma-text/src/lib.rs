//! Byte-preserving text codecs, C-style number parsing, UTF-8 storage, display-width operations and pattern matching.

pub mod base64;
/// Borrowed byte views ending at the first NUL, matching C string boundaries.
pub mod c_string;
pub mod decoder;
pub mod float;
/// Shell-style wildcard matching with byte and UTF-8 character interpretations.
pub mod fnmatch;
pub mod number;
/// Byte-regex matching with tmux's case-folding, newline and capture-offset conventions.
pub mod posix_regex;
pub mod strtonum;
pub mod utf8;
pub mod vis;
pub mod width;

#[cfg(test)]
mod test_fixtures;
