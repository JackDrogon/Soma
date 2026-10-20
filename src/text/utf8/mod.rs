//! Byte-preserving UTF-8 character storage and decoding.

mod bytes;
mod codepoints;
mod text_pieces;
mod utf8_char;

pub(crate) use bytes::is_printable_ascii;
pub use bytes::{is_c_space, until_nul};
pub use codepoints::{Codepoints, is_whitespace};
pub use text_pieces::{TextPiece, TextPieces};
pub use utf8_char::{Utf8Char, Utf8DecodeStatus, decode_codepoint, single_codepoint};

// glibc accepts extended UTF-8 beyond Unicode scalars, up to signed 32-bit wchar's limit.
pub const MAX_CODEPOINT: u32 = 0x7fff_ffff;
