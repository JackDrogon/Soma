//! Byte-preserving UTF-8 character storage and decoding.

mod bytes;
mod codepoints;
mod text_pieces;
mod utf8_char;

pub use bytes::is_c_space;
pub(crate) use bytes::is_printable_ascii;
pub use codepoints::{Codepoints, is_whitespace};
pub use text_pieces::{TextPiece, TextPieces};
pub use utf8_char::{Utf8Char, Utf8DecodeStatus, decode_codepoint, single_codepoint};

// glibc accepts extended UTF-8 beyond Unicode scalars, up to signed 32-bit wchar's limit.
/// Upper bound of the extended UTF-8 code-point encoding range.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::{MAX_CODEPOINT, Utf8Char, decode_codepoint};
///
/// let last = Utf8Char::from_codepoint(MAX_CODEPOINT).unwrap();
/// assert_eq!(last.len(), 6);
/// assert_eq!(decode_codepoint(last.as_bytes()), Some(MAX_CODEPOINT));
/// assert!(Utf8Char::from_codepoint(MAX_CODEPOINT + 1).is_none());
/// ```
pub const MAX_CODEPOINT: u32 = 0x7fff_ffff;
