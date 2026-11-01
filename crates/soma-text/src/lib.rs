//! Byte-preserving text codecs, C-style number parsing, UTF-8 storage and display-width operations.

pub mod base64;
/// Borrowed byte views ending at the first NUL, matching C string boundaries.
pub mod c_string;
pub mod decoder;
pub mod float;
pub mod number;
pub mod strtonum;
pub mod utf8;
pub mod vis;
pub mod width;

#[cfg(test)]
mod test_fixtures;
