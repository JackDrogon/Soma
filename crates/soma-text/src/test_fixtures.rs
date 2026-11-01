use crate::utf8::text_pieces::{TextPiece, TextPieces};
use crate::width::width_table::WidthTable;

/// Measures character pieces without kernel diagnostics for pure-text tests.
pub(super) fn pieces<'a>(table: &'a WidthTable, text: &'a [u8]) -> impl Iterator<Item = TextPiece> + 'a {
    TextPieces::new(text).map(|piece| match piece {
        TextPiece::Character(mut character, codepoint) => {
            character.set_width(
                table
                    .lookup(codepoint)
                    .0,
            );
            TextPiece::Character(character, codepoint)
        }
        byte => byte,
    })
}
