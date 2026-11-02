use soma_text::c_string::c_string_bytes;
use soma_text::utf8::text_pieces::{TextPiece, TextPieces};
use soma_text::utf8::utf8_char::Utf8Char;
use soma_text::vis::VisFlags;
use soma_text::width;
use soma_text::width::width_table::WidthTable;

use super::diagnostics::TextDiagnostics;

/// Checks complete characters or printable ASCII before the first NUL.
pub fn is_valid<D: TextDiagnostics>(widths: &WidthTable, text: &[u8]) -> bool {
    width::measured_text::is_valid(text_pieces::<D>(widths, c_string_bytes(text)))
}

/// Replaces multibyte columns and invalid bytes with underscores, preserving zero-size rejection.
pub fn sanitize<D: TextDiagnostics>(widths: &WidthTable, text: &[u8]) -> Vec<u8> {
    let text = c_string_bytes(text);
    match width::measured_text::sanitize(text.len(), text_pieces::<D>(widths, text)) {
        Ok(sanitized) => sanitized,
        Err(_) => D::zero_size(),
    }
}

/// Splits the NUL prefix into measured characters followed by an empty terminator.
pub fn characters<D: TextDiagnostics>(widths: &WidthTable, text: &[u8]) -> Vec<Utf8Char> {
    let text = c_string_bytes(text);
    width::measured_text::characters(text.len(), text_pieces::<D>(widths, text))
}

/// Sums measured columns before NUL with unsigned accumulation.
pub fn width<D: TextDiagnostics>(widths: &WidthTable, text: &[u8]) -> u32 {
    width::measured_text::width(text_pieces::<D>(widths, c_string_bytes(text)))
}

/// Adds spaces up to `width` columns without truncating; `leading` selects the padding side.
pub fn pad<D: TextDiagnostics>(widths: &WidthTable, text: &[u8], width: u32, leading: bool) -> Vec<u8> {
    let text = c_string_bytes(text);
    width::measured_text::pad(text, width, text_pieces::<D>(widths, text), leading)
}

/// Compares character bytes before NUL without requiring equal widths.
pub fn contains<D: TextDiagnostics>(widths: &WidthTable, text: &[u8], character: &Utf8Char) -> bool {
    width::measured_text::contains(text_pieces::<D>(widths, c_string_bytes(text)), character)
}

/// Escapes bytes as `utf8_stravisx()` does, preserving valid UTF-8 and processing embedded NUL.
pub fn strvis<D: TextDiagnostics>(widths: &WidthTable, text: &[u8], flags: VisFlags) -> Vec<u8> {
    width::measured_text::strvis(text.len(), text_pieces::<D>(widths, text), flags)
}

/// Appends escaped text without a terminator, preserving existing output and valid UTF-8 bytes.
pub fn strvis_into<D: TextDiagnostics>(widths: &WidthTable, out: &mut Vec<u8>, text: &[u8], flags: VisFlags) {
    width::measured_text::strvis_into(out, text.len(), text_pieces::<D>(widths, text), flags);
}

/// Borrows both inputs and measures and diagnoses each complete character only when consumed.
fn text_pieces<'a, D: TextDiagnostics>(
    widths: &'a WidthTable,
    text: &'a [u8],
) -> impl Iterator<Item = TextPiece> + 'a {
    TextPieces::new(text).map(|piece| match piece {
        TextPiece::Character(mut character, codepoint) => {
            D::log_character(character.as_bytes(), codepoint);
            character.set_width(wide_width::<D>(widths, codepoint));
            TextPiece::Character(character, codepoint)
        }
        byte => byte,
    })
}

/// Uses the role's override before Unicode widths and tmux's control-character fallback.
pub(super) fn wide_width<D: TextDiagnostics>(widths: &WidthTable, codepoint: u32) -> u8 {
    let (width, cached) = widths.lookup(codepoint);
    if cached {
        D::log_cached_width(codepoint, width);
    }
    width
}
