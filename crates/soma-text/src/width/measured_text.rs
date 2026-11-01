use crate::utf8::bytes::is_printable_ascii;
use crate::utf8::text_pieces::TextPiece;
use crate::utf8::utf8_char::Utf8Char;
use crate::vis::{VisFlags, vis_into};

/// Compatibility failure when sanitization encounters a zero-width character before producing bytes.
/// The caller decides whether to preserve tmux's fatal zero-size allocation diagnostic.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::text_pieces::TextPiece;
/// use soma_text::utf8::utf8_char::Utf8Char;
/// use soma_text::width::measured_text::sanitize;
///
/// let mark = Utf8Char::from_parts("\u{301}".as_bytes(), 0);
/// let pieces = [TextPiece::Character(mark, 0x301)];
/// let error = sanitize(mark.len(), pieces.into_iter()).unwrap_err();
/// assert_eq!(format!("{error:?}"), "ZeroSize");
/// ```
#[derive(Debug, PartialEq, Eq)]
pub struct ZeroSize;

/// Accumulates validity from complete multibyte characters or printable ASCII fallback bytes.
/// Input boundaries belong to the producer; the first invalid piece ends iteration early.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::text_pieces::TextPieces;
/// use soma_text::width::measured_text::is_valid;
///
/// assert!(is_valid(TextPieces::new("Aé".as_bytes())));
/// assert!(is_valid(TextPieces::new(b"")));
/// assert!(!is_valid(TextPieces::new(b"A\n")));
/// assert!(!is_valid(TextPieces::new(b"\xff")));
/// ```
pub fn is_valid(pieces: impl Iterator<Item = TextPiece>) -> bool {
    pieces
        .into_iter()
        .all(|piece| match piece {
            TextPiece::Character(_, _) => true,
            TextPiece::Byte(byte, _) => is_printable_ascii(byte),
        })
}

/// Iterator form of `utf8_sanitize()`, preserving printable ASCII and replacing other bytes by underscores.
/// Multibyte characters contribute one underscore per column; zero width before any output is `ZeroSize`.
/// `length` is an allocation hint, not a limit on iteration.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::text_pieces::TextPiece;
/// use soma_text::utf8::utf8_char::Utf8Char;
/// use soma_text::width::measured_text::sanitize;
///
/// let wide = Utf8Char::from_parts("界".as_bytes(), 2);
/// let pieces = [
///     TextPiece::Byte(b'A', 0xe7),
///     TextPiece::Character(wide, 0x754c),
///     TextPiece::Byte(b'\n', 0),
/// ];
/// assert_eq!(sanitize(0, pieces.into_iter()).unwrap(), b"A___");
///
/// let mark = Utf8Char::from_parts("\u{301}".as_bytes(), 0);
/// assert!(sanitize(2, [TextPiece::Character(mark, 0x301)].into_iter()).is_err());
/// ```
pub fn sanitize(length: usize, pieces: impl Iterator<Item = TextPiece>) -> Result<Vec<u8>, ZeroSize> {
    let mut sanitized = Vec::with_capacity(length);
    for piece in pieces {
        match piece {
            TextPiece::Character(character, _) => {
                // The compatibility caller must preserve the original zero-size allocation failure.
                if sanitized.is_empty() && character.width() == 0 {
                    return Err(ZeroSize);
                }
                sanitized.resize(sanitized.len() + usize::from(character.width()), b'_');
            }
            TextPiece::Byte(byte, _) => sanitized.push(if is_printable_ascii(byte) { byte } else { b'_' }),
        }
    }
    Ok(sanitized)
}

/// Iterator form of `utf8_fromcstr()`: owns each measured character or one-column fallback byte.
/// Appends an empty terminator; `length` sizes the initial allocation rather than limiting iteration.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::text_pieces::TextPieces;
/// use soma_text::width::measured_text::characters;
///
/// let stored = characters(0, TextPieces::new(b"A\0\xff"));
/// assert_eq!(stored.len(), 4);
/// assert_eq!(stored[0].as_bytes(), b"A");
/// assert_eq!(stored[1].as_bytes(), b"\0");
/// assert_eq!(stored[2].as_bytes(), b"\xff");
/// assert!(stored[3].is_empty());
/// ```
pub fn characters(length: usize, pieces: impl Iterator<Item = TextPiece>) -> Vec<Utf8Char> {
    let mut characters = Vec::with_capacity(length + 1);
    characters.extend(pieces.map(Utf8Char::from));
    characters.push(Utf8Char::EMPTY);
    characters
}

/// Accumulates measured multibyte columns and one column per printable ASCII fallback byte.
/// Unsigned accumulation wraps; input boundaries and character measurement belong to the producer.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::text_pieces::TextPiece;
/// use soma_text::utf8::utf8_char::Utf8Char;
/// use soma_text::width::measured_text::width;
///
/// let wide = Utf8Char::from_parts("界".as_bytes(), 2);
/// let pieces = [
///     TextPiece::Character(wide, 0x754c),
///     TextPiece::Byte(b'A', b'\n'),
///     TextPiece::Byte(b'\n', 0),
/// ];
/// assert_eq!(width(pieces.into_iter()), 3);
/// assert_eq!(width(std::iter::empty()), 0);
/// ```
pub fn width(pieces: impl Iterator<Item = TextPiece>) -> u32 {
    pieces.fold(0, |width: u32, piece| {
        let columns = match piece {
            TextPiece::Character(character, _) => u32::from(character.width()),
            TextPiece::Byte(byte, _) => is_printable_ascii(byte).into(),
        };
        // An external string's column total is a wrapping u32 sum.
        width.wrapping_add(columns)
    })
}

/// Padding shared by `utf8_padcstr()` and `utf8_rpadcstr()`, with already measured pieces of `text`.
/// Leading spaces are selected by `left`; text at or beyond the requested width is copied untruncated.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::text_pieces::TextPieces;
/// use soma_text::width::measured_text::pad;
///
/// assert_eq!(pad(b"ab", 4, TextPieces::new(b"ab"), true), b"  ab");
/// assert_eq!(pad(b"ab", 4, TextPieces::new(b"ab"), false), b"ab  ");
/// assert_eq!(pad(b"ab", 1, TextPieces::new(b"ab"), false), b"ab");
/// ```
pub fn pad(text: &[u8], columns: u32, pieces: impl Iterator<Item = TextPiece>, left: bool) -> Vec<u8> {
    let padding = columns.saturating_sub(width(pieces)) as usize;
    let mut padded = Vec::with_capacity(text.len() + padding);
    if left {
        padded.resize(padding, b' ');
    }
    padded.extend_from_slice(text);
    if !left {
        padded.resize(text.len() + padding, b' ');
    }
    padded
}

/// Character comparison from `utf8_cstrhas()`, ignoring width and stopping at the first byte match.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::text_pieces::TextPieces;
/// use soma_text::utf8::utf8_char::Utf8Char;
/// use soma_text::width::measured_text::contains;
///
/// let wanted = Utf8Char::from_parts("é".as_bytes(), 2);
/// assert!(contains(TextPieces::new("café".as_bytes()), &wanted));
/// assert!(!contains(TextPieces::new(b"cafe"), &wanted));
/// ```
pub fn contains(mut pieces: impl Iterator<Item = TextPiece>, character: &Utf8Char) -> bool {
    let wanted = character.as_bytes();
    pieces.any(|piece| Utf8Char::from(piece).as_bytes() == wanted)
}

/// Allocating form of `utf8_strvis()`, preserving valid UTF-8 and escaping fallback bytes.
/// `length` is the source byte-length allocation hint; the output has no added terminator.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::text_pieces::TextPieces;
/// use soma_text::vis::VisFlags;
/// use soma_text::width::measured_text::strvis;
///
/// let text = b"\xc3\xa9\0\xff";
/// let escaped = strvis(text.len(), TextPieces::new(text), VisFlags::OCTAL);
/// assert_eq!(escaped, b"\xc3\xa9\\000\\377");
/// ```
pub fn strvis(length: usize, pieces: impl Iterator<Item = TextPiece>, flags: VisFlags) -> Vec<u8> {
    let mut out = Vec::with_capacity((length + 1) * 4);
    strvis_into(&mut out, length, pieces, flags);
    out
}

/// Iterator form of `utf8_strvis()`, appending to existing bytes without adding a terminator.
/// Valid characters pass through; fallback bytes use vis lookahead, with `$` escaped before variable
/// names under `DQ`. The producer supplies widths and boundaries; `length` only reserves capacity.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::text_pieces::TextPieces;
/// use soma_text::vis::VisFlags;
/// use soma_text::width::measured_text::strvis_into;
///
/// let mut out = b"value: ".to_vec();
/// let text = b"$HOME $1\0";
/// strvis_into(&mut out, text.len(), TextPieces::new(text), VisFlags::DQ | VisFlags::CSTYLE);
/// assert_eq!(out, b"value: \\$HOME $1\\0");
/// ```
pub fn strvis_into(out: &mut Vec<u8>, length: usize, pieces: impl Iterator<Item = TextPiece>, flags: VisFlags) {
    out.reserve(length);
    for piece in pieces {
        match piece {
            TextPiece::Character(character, _) => out.extend_from_slice(character.as_bytes()),
            TextPiece::Byte(b'$', next) if flags.contains(VisFlags::DQ) => {
                // A double-quoted variable name would expand when the escaped text is read back.
                if next.is_ascii_alphabetic() || matches!(next, b'_' | b'{') {
                    out.push(b'\\');
                }
                out.push(b'$');
            }
            TextPiece::Byte(byte, next) => vis_into(out, byte, flags, next),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ZeroSize, sanitize};
    use crate::test_fixtures::pieces;
    use crate::width::width_table::WidthTable;

    #[test]
    fn leading_zero_width_sanitization_reports_the_compatibility_failure() {
        let table = WidthTable::default();
        let mark = "\u{301}".as_bytes();
        assert_eq!(sanitize(mark.len(), pieces(&table, mark)), Err(ZeroSize));
        let after_byte = "a\u{301}".as_bytes();
        assert_eq!(sanitize(after_byte.len(), pieces(&table, after_byte)), Ok(b"a".to_vec()));
    }
}
