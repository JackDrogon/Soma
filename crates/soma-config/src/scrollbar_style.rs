use bstr::BString;
use soma_kernel::style::Style;
use soma_platform::text_diagnostics::LoggedCharacterTable;
use soma_text::utf8::utf8_char::Utf8Char;

use crate::options::option_entry::OptionEntry;

const PANE_SCROLLBARS_DEFAULT_PADDING: u32 = 0;
const PANE_SCROLLBARS_DEFAULT_WIDTH: u32 = 1;
const PANE_SCROLLBARS_CHARACTER: u8 = b' ';
/// Option name for the pane scrollbar's format-expanded style and geometry.
pub const PANE_SCROLLBARS_STYLE: &[u8] = b"pane-scrollbars-style";

/// Unexpanded scrollbar text, retained without holding the option store across format evaluation.
pub struct ScrollbarStyleSource {
    /// Schema fallback text, parsed before applying the configured style.
    pub default_bytes: &'static [u8],
    /// Configured style text copied out of the option store for format expansion.
    pub value_bytes: BString,
}

/// Extracts the schema default and current value from one borrowed entry; a missing entry is fatal.
pub fn scrollbar_style_source(
    entry: Option<&OptionEntry>,
    characters: &LoggedCharacterTable,
) -> ScrollbarStyleSource {
    let Some(entry) = entry else {
        soma_platform::fatalx!("missing pane-scrollbars-style");
    };
    let definition = entry
        .definition()
        .expect("pane-scrollbars-style has a schema entry");
    let default_bytes = definition
        .default_text()
        .as_bytes();
    ScrollbarStyleSource {
        default_bytes,
        value_bytes: entry.to_bytes(characters, None, false),
    }
}

/// Completes a parsed scrollbar style with its required geometry and space character.
pub fn finish_scrollbar_style(mut style: Style) -> Style {
    if style
        .width
        .is_none_or(|width| width < 1)
    {
        style.width = Some(PANE_SCROLLBARS_DEFAULT_WIDTH);
    }
    if style
        .pad
        .is_none()
    {
        style.pad = Some(PANE_SCROLLBARS_DEFAULT_PADDING);
    }
    style
        .cell
        .character = Utf8Char::from_byte(PANE_SCROLLBARS_CHARACTER);
    style
}
