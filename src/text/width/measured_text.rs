use crate::text::utf8::{TextPiece, Utf8Char, is_printable_ascii};
use crate::text::vis::{VisFlags, vis_into};

/// Compatibility failure when sanitization encounters a zero-width character before producing bytes.
/// The caller decides whether to preserve tmux's fatal zero-size allocation diagnostic.
#[derive(Debug, PartialEq, Eq)]
pub struct ZeroSize;

/// Accumulates validity from complete multibyte characters or printable ASCII fallback bytes.
/// Input boundaries belong to the producer; the first invalid piece ends iteration early.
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
pub fn sanitize(
    length: usize,
    pieces: impl Iterator<Item = TextPiece>,
) -> std::result::Result<Vec<u8>, ZeroSize> {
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
pub fn characters(length: usize, pieces: impl Iterator<Item = TextPiece>) -> Vec<Utf8Char> {
    let mut characters = Vec::with_capacity(length + 1);
    characters.extend(pieces.map(Utf8Char::from));
    characters.push(Utf8Char::EMPTY);
    characters
}

/// Accumulates measured multibyte columns and one column per printable ASCII fallback byte.
/// Unsigned accumulation wraps; input boundaries and character measurement belong to the producer.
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
pub fn contains(mut pieces: impl Iterator<Item = TextPiece>, character: &Utf8Char) -> bool {
    let wanted = character.as_bytes();
    pieces.any(|piece| Utf8Char::from(piece).as_bytes() == wanted)
}

/// Allocating form of `utf8_strvis()`, preserving valid UTF-8 and escaping fallback bytes.
/// `length` is the source byte-length allocation hint; the output has no added terminator.
pub fn strvis(length: usize, pieces: impl Iterator<Item = TextPiece>, flags: VisFlags) -> Vec<u8> {
    let mut out = Vec::with_capacity((length + 1) * 4);
    strvis_into(&mut out, length, pieces, flags);
    out
}

/// Iterator form of `utf8_strvis()`, appending to existing bytes without adding a terminator.
/// Valid characters pass through; fallback bytes use vis lookahead, with `$` escaped before variable
/// names under `DQ`. The producer supplies widths and boundaries; `length` only reserves capacity.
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
    use crate::text::test_support::pieces;
    use crate::text::width::WidthTable;

    #[test]
    fn leading_zero_width_sanitization_reports_the_compatibility_failure() {
        let table = WidthTable::default();
        let mark = "\u{301}".as_bytes();
        assert_eq!(sanitize(mark.len(), pieces(&table, mark)), Err(ZeroSize));
        let after_byte = "a\u{301}".as_bytes();
        assert_eq!(sanitize(after_byte.len(), pieces(&table, after_byte)), Ok(b"a".to_vec()));
    }
}
