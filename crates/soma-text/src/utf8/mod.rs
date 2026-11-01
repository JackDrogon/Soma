//! Byte-preserving UTF-8 character storage and decoding.

/// C-locale whitespace and printable ASCII classification over raw bytes.
pub mod bytes;
/// Iteration over decoded code points, stopping at malformed or incomplete input.
pub mod codepoints;
/// Iteration over multibyte characters with one-byte fallback and raw lookahead.
pub mod text_pieces;
pub mod utf8_char;

// glibc accepts extended UTF-8 beyond Unicode scalars, up to signed 32-bit wchar's limit.
/// Upper bound of the extended UTF-8 code-point encoding range.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::MAX_CODEPOINT;
/// use soma_text::utf8::utf8_char::{Utf8Char, decode_codepoint};
///
/// let last = Utf8Char::from_codepoint(MAX_CODEPOINT).unwrap();
/// assert_eq!(last.len(), 6);
/// assert_eq!(decode_codepoint(last.as_bytes()), Some(MAX_CODEPOINT));
/// assert!(Utf8Char::from_codepoint(MAX_CODEPOINT + 1).is_none());
/// ```
pub const MAX_CODEPOINT: u32 = 0x7fff_ffff;
