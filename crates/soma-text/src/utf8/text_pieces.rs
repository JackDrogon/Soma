use super::utf8_char::{Utf8Char, Utf8DecodeStatus, decode_codepoint};

/// A complete multibyte character or one fallback byte, with the next raw byte for vis lookahead.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::text_pieces::{TextPiece, TextPieces};
///
/// let mut pieces = TextPieces::new(b"\xff\xc3\xa9");
/// assert!(matches!(pieces.next(), Some(TextPiece::Byte(0xff, 0xc3))));
/// let Some(TextPiece::Character(character, codepoint)) = pieces.next() else {
///     panic!("expected a complete character");
/// };
/// assert_eq!(character.as_bytes(), "é".as_bytes());
/// assert_eq!(codepoint, 0xe9);
/// ```
pub enum TextPiece {
    /// A complete multibyte character with its original bytes and decoded code point.
    Character(Utf8Char, u32),
    /// An ASCII or undecodable byte followed by the next raw byte, or zero at end of input.
    Byte(u8, u8),
}

/// Complete UTF-8 pieces before display-width measurement.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::text_pieces::{TextPiece, TextPieces};
///
/// let mut pieces = TextPieces::new(b"\xe4A");
/// assert!(matches!(pieces.next(), Some(TextPiece::Byte(0xe4, b'A'))));
/// assert!(matches!(pieces.next(), Some(TextPiece::Byte(b'A', 0))));
/// assert!(
///     pieces
///         .next()
///         .is_none()
/// );
/// ```
pub struct TextPieces<'a> {
    rest: &'a [u8],
}

impl<'a> TextPieces<'a> {
    /// Borrows raw text for incremental decoding with one-byte fallback, retaining embedded NUL bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::text_pieces::{TextPiece, TextPieces};
    ///
    /// let mut pieces = TextPieces::new(b"A\0B");
    /// assert!(matches!(pieces.next(), Some(TextPiece::Byte(b'A', 0))));
    /// assert!(matches!(pieces.next(), Some(TextPiece::Byte(0, b'B'))));
    /// assert!(matches!(pieces.next(), Some(TextPiece::Byte(b'B', 0))));
    /// assert!(
    ///     pieces
    ///         .next()
    ///         .is_none()
    /// );
    /// ```
    pub fn new(text: &'a [u8]) -> Self {
        Self {
            rest: text,
        }
    }
}

impl Iterator for TextPieces<'_> {
    type Item = TextPiece;

    /// Consumes one valid multibyte character or exactly one fallback byte with raw-byte lookahead.
    /// Malformed and truncated sequences advance only one byte so following bytes can be decoded again.
    fn next(&mut self) -> Option<TextPiece> {
        let (&first, after) = self
            .rest
            .split_first()?;
        let mut character = Utf8Char::EMPTY;
        if character.open(first) == Utf8DecodeStatus::UTF8_MORE {
            let length = character.len();
            if let Some(tail) = after.get(..length - 1) {
                // The slice has exactly the decoder's remaining capacity.
                for &byte in tail {
                    let decoded = character.decoded();
                    character.bytes_mut()[usize::from(decoded)] = byte;
                    character.set_decoded(decoded + 1);
                }
                if let Some(codepoint) = decode_codepoint(character.as_bytes()) {
                    self.rest = &self.rest[length..];
                    return Some(TextPiece::Character(character, codepoint));
                }
            }
        }
        self.rest = after;
        Some(TextPiece::Byte(
            first,
            after
                .first()
                .copied()
                .unwrap_or(0),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{TextPiece, TextPieces, Utf8Char, decode_codepoint};

    #[test]
    fn text_pieces_recover_after_invalid_or_truncated_sequences() {
        for bytes in [b"\xe4A".as_slice(), b"\xed\xa0\x80", b"\xe0\x80\x80", b"\xf0\x9f\x98"] {
            let pieces: Vec<_> = TextPieces::new(bytes)
                .map(Utf8Char::from)
                .collect();
            assert_eq!(pieces.len(), bytes.len());
            assert!(
                pieces
                    .iter()
                    .all(|piece| piece.len() == 1)
            );
        }
        let Some(TextPiece::Character(character, _)) = TextPieces::new("😀".as_bytes()).next() else {
            panic!("complete character");
        };
        assert_eq!(decode_codepoint(character.as_bytes()), Some(0x1f600));
    }
}
