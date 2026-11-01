use soma_kernel::colour::colour::Colour;

use super::screen::ScreenMode;

/// Cursor defaults captured from options before borrowing a pane or mode screen.
/// Carries the colour and bounded style value used by tmux's `screen_set_default_cursor()`.
pub struct DefaultCursor {
    /// Resolved cursor colour inherited from options when the application has no override.
    pub colour: Colour,
    /// The `cursor-style` option's bounded DECSCUSR choice in 0..=6.
    pub style: u32,
}

impl DefaultCursor {
    /// Carries a resolved colour and bounded style choice without reading options or mutating a screen.
    pub fn new(colour: Colour, style: u32) -> Self {
        Self {
            colour,
            style,
        }
    }
}

/// A cursor shape (tmux `enum screen_cursor_style`); whether it blinks is the
/// separate [`ScreenMode::CURSOR_BLINKING`] bit.
///
/// `repr(u8)` keeps all-zero memory [`Default`](CursorStyle::Default), as in C:
/// the tty and prompt structs that hold one are still allocated zeroed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum CursorStyle {
    /// Whatever the outer terminal (or, on a screen, the option) uses.
    #[default]
    Default,
    /// A full-cell block, with blinking controlled separately by the screen mode.
    Block,
    /// A horizontal line at the bottom of the cell.
    Underline,
    /// A vertical line at the left edge of the cell.
    Bar,
}

/// Applies cursor style `style` (DECSCUSR's 0 to 6) to a cursor shape and its
/// blinking bit in `mode`; any other value changes neither.
/// Style zero keeps the blinking bit unchanged. Port of `screen_set_cursor_style()`.
pub fn screen_set_cursor_style(style: u32, cursor_style: &mut CursorStyle, mode: &mut ScreenMode) {
    let shape = match style {
        0 => {
            // The default shape leaves blinking as it was.
            *cursor_style = CursorStyle::Default;
            return;
        }
        1 | 2 => CursorStyle::Block,
        3 | 4 => CursorStyle::Underline,
        5 | 6 => CursorStyle::Bar,
        _ => return,
    };
    *cursor_style = shape;
    // Odd styles blink, even ones are steady.
    mode.set(ScreenMode::CURSOR_BLINKING, style % 2 == 1);
}

#[cfg(test)]
mod tests {
    use super::{CursorStyle, ScreenMode, screen_set_cursor_style};

    #[test]
    fn cursor_style_values_set_the_shape_and_blinking() {
        let expected = [
            (0, CursorStyle::Default, None),
            (1, CursorStyle::Block, Some(true)),
            (2, CursorStyle::Block, Some(false)),
            (3, CursorStyle::Underline, Some(true)),
            (4, CursorStyle::Underline, Some(false)),
            (5, CursorStyle::Bar, Some(true)),
            (6, CursorStyle::Bar, Some(false)),
        ];
        for (value, style, blinking) in expected {
            for start in [ScreenMode::empty(), ScreenMode::CURSOR_BLINKING] {
                let mut shape = CursorStyle::Underline;
                let mut mode = start;
                screen_set_cursor_style(value, &mut shape, &mut mode);
                assert_eq!(shape, style, "style {value}");
                let blinks = match blinking {
                    Some(blinks) => blinks,
                    None => !start.is_empty(),
                };
                assert_eq!(mode.contains(ScreenMode::CURSOR_BLINKING), blinks, "style {value}");
            }
        }
        let mut shape = CursorStyle::Bar;
        let mut mode = ScreenMode::CURSOR_BLINKING;
        screen_set_cursor_style(7, &mut shape, &mut mode);
        assert_eq!((shape, mode), (CursorStyle::Bar, ScreenMode::CURSOR_BLINKING));
    }

    #[test]
    fn cursor_style_default_is_the_c_zero() {
        assert_eq!(CursorStyle::default(), CursorStyle::Default);
        assert_eq!(CursorStyle::default() as u8, 0);
    }
}
