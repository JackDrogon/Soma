//! Byte-preserving text codecs, C-style number parsing, UTF-8 storage and display-width operations.

pub mod base64;
mod c_string;
mod decoder;
mod float;
pub mod number;
mod strtonum;
pub mod utf8;
pub mod vis;
pub mod width;

pub use c_string::c_string_bytes;
pub use decoder::strunvis;
pub use float::{hex_float_magnitude, parse_c_float};
pub use strtonum::{StrtonumError, strtonum};
pub use utf8::is_c_space;

#[cfg(test)]
mod test_support;
