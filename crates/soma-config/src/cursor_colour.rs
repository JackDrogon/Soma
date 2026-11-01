use soma_kernel::cell::GRID_DEFAULT_CELL;
use soma_kernel::colour::colour::Colour;
use soma_kernel::style::Style;

/// Option name for the default pane cursor colour.
pub const CURSOR_COLOUR: &[u8] = b"cursor-colour";
/// Option name for the default pane cursor shape and blink policy.
pub const CURSOR_STYLE: &[u8] = b"cursor-style";
/// Option name for the cursor colour while editing prompt text.
pub const PROMPT_CURSOR_COLOUR: &[u8] = b"prompt-cursor-colour";
/// Option name for the cursor colour while a prompt is in vi command mode.
pub const PROMPT_COMMAND_CURSOR_COLOUR: &[u8] = b"prompt-command-cursor-colour";

/// Interprets cursor colour bytes and the bounded cursor-style choice.
/// Callers read colour before style and finish both reads before borrowing their screen.
pub fn default_cursor_values(colour: &[u8], style: i64) -> (Colour, u32) {
    (style_cursor_colour_bytes(colour), style as u32)
}

/// Interprets cursor colour option bytes (`cursor-colour`, `prompt-cursor-colour`, ...);
/// an empty value leaves the colour [`Colour::Unset`].
/// Invalid colour text leaves the reset base's foreground; parsing errors are
/// intentionally ignored, matching this option adapter's existing fallback.
pub fn style_cursor_colour_bytes(value: &[u8]) -> Colour {
    let mut style = Style::from(GRID_DEFAULT_CELL);
    let _ = style.parse_colour(GRID_DEFAULT_CELL, value);
    style
        .cell
        .foreground
}
