use crate::terminal::colour::{AnsiColour, Colour};
use crate::terminal::grid::Cell;
use crate::terminal::screen::{CursorStyle, ScreenMode};
use bstr::BString;

/// The normal or command-mode look of one prompt line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptLook {
    pub(crate) style: Cell,
    pub(crate) style_text: BString,
    pub(crate) cursor: CursorStyle,
    pub(crate) cursor_colour: Colour,
    pub(crate) cursor_mode: ScreenMode,
}

impl Default for PromptLook {
    fn default() -> Self {
        // C zero means black here, not Colour::default() (SGR 39).
        Self {
            style: Cell::ZEROED,
            style_text: BString::default(),
            cursor: CursorStyle::Default,
            cursor_colour: Colour::Basic(AnsiColour::Black),
            cursor_mode: ScreenMode::empty(),
        }
    }
}
