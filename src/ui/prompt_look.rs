use crate::app::core::CoreState;
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
use crate::format::{FormatContext, FormatFlags, FormatTag, FormatTree};
use crate::terminal::colour::{AnsiColour, Colour};
use crate::terminal::grid::Cell;
use crate::terminal::screen::{CursorStyle, ScreenMode, screen_set_cursor_style};
use crate::terminal::style::style_cursor_colour_bytes;
use crate::ui::prompt_options::prompt_option_bytes;
use bstr::BString;

/// The normal or command-mode look of one prompt line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptLook {
    style: Cell,
    style_text: BString,
    cursor: CursorStyle,
    cursor_colour: Colour,
    cursor_mode: ScreenMode,
}

impl PromptLook {
    /// Reads paired normal and command looks, preserving option-read and format-expansion order.
    pub(crate) fn from_options(core: &CoreState, owner: OptionOwner) -> (Self, Self) {
        let mut normal = Self {
            style_text: prompt_option_bytes(option_string(core, owner, b"message-style")),
            ..Self::default()
        };
        let mut command = Self {
            style_text: prompt_option_bytes(option_string(core, owner, b"message-command-style")),
            ..Self::default()
        };
        screen_set_cursor_style(
            option_number(core, owner, b"prompt-cursor-style") as u32,
            &mut normal.cursor,
            &mut normal.cursor_mode,
        );
        screen_set_cursor_style(
            option_number(core, owner, b"prompt-command-cursor-style") as u32,
            &mut command.cursor,
            &mut command.cursor_mode,
        );
        let options = core.options(owner);
        for (look, name) in
            [(&mut normal, b"message-style".as_slice()), (&mut command, b"message-command-style".as_slice())]
        {
            let mut tree = FormatTree::new_for_keys(
                core,
                FormatContext::NoJobs,
                None,
                None,
                FormatTag::None,
                FormatFlags::empty(),
            );
            look.style = options
                .style(name, Some(&mut tree))
                .unwrap_or_default()
                .cell;
        }
        normal.cursor_colour = style_cursor_colour_bytes(options, b"prompt-cursor-colour");
        command.cursor_colour = style_cursor_colour_bytes(options, b"prompt-command-cursor-colour");
        (normal, command)
    }

    /// Transfers the paired cell, raw style text and cursor settings into a prompt.
    pub(crate) fn into_parts(self) -> (Cell, BString, CursorStyle, Colour, ScreenMode) {
        (self.style, self.style_text, self.cursor, self.cursor_colour, self.cursor_mode)
    }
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
