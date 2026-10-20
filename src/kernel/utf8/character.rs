use super::TextDiagnostics;
use super::width::wide_width;
use crate::text::utf8::{Codepoints, Utf8Char, Utf8DecodeStatus, decode_codepoint, is_whitespace};
use crate::text::width::WidthTable;

/// Appends before measuring; diagnostics occur only when a character is complete.
#[inline]
pub fn append<D: TextDiagnostics>(character: &mut Utf8Char, widths: &WidthTable, byte: u8) -> Utf8DecodeStatus {
    let state = match character.append_byte(byte) {
        Ok(state) => state,
        Err(_) => D::character_overflow(),
    };
    if state != Utf8DecodeStatus::UTF8_DONE {
        return state;
    }
    let Some(width) = character_width::<D>(widths, character) else {
        return Utf8DecodeStatus::UTF8_ERROR;
    };
    character.set_width(width);
    Utf8DecodeStatus::UTF8_DONE
}

/// Encodes first, then logs and measures; NUL or invalid code points yield `None`.
#[inline]
pub fn from_wide<D: TextDiagnostics>(widths: &WidthTable, codepoint: u32) -> Option<Utf8Char> {
    let mut character = Utf8Char::from_codepoint(codepoint)?;
    character.set_width(character_width::<D>(widths, &character)?);
    Some(character)
}

/// Width-measurement portion of `utf8_width()`; undecodable first code points yield `None`.
fn character_width<D: TextDiagnostics>(widths: &WidthTable, character: &Utf8Char) -> Option<u8> {
    character_to_wide::<D>(character).map(|codepoint| wide_width::<D>(widths, codepoint))
}

/// The first code point of `character`, including glibc's extended UTF-8 range.
pub fn character_to_wide<D: TextDiagnostics>(character: &Utf8Char) -> Option<u32> {
    let bytes = character.as_bytes();
    let codepoint = decode_codepoint(bytes)?;
    D::log_character(bytes, codepoint);
    Some(codepoint)
}

/// Logs multibyte points while searching; undecodable input ends the search with no.
#[inline]
pub fn has_whitespace<D: TextDiagnostics>(character: &Utf8Char) -> bool {
    for (bytes, codepoint) in Codepoints::new(character.as_bytes()) {
        if bytes.len() > 1 {
            D::log_character(bytes, codepoint);
        }
        if is_whitespace(codepoint) {
            return true;
        }
    }
    false
}
