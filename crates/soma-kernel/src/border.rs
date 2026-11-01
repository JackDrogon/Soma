/// `pane-border-lines` drawing choice matching tmux's `enum pane_lines`.
/// Known choices occupy 0 through 7; option conversion can retain an unknown value for
/// the renderer's single-line fallback. This value owns no drawing state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneBorderLines(u32);

impl PaneBorderLines {
    /// Draw single-line borders using the terminal's alternative character set.
    pub const PANE_LINES_SINGLE: Self = Self(0);
    /// Draw borders with Unicode double-line box characters.
    pub const PANE_LINES_DOUBLE: Self = Self(1);
    /// Draw borders with Unicode heavy-line box characters.
    pub const PANE_LINES_HEAVY: Self = Self(2);
    /// Draw borders using ASCII vertical bars, hyphens and plus signs.
    pub const PANE_LINES_SIMPLE: Self = Self(3);
    /// Draw the pane index in border cells when an index is available.
    pub const PANE_LINES_NUMBER: Self = Self(4);
    /// Fill the border area with spaces instead of line characters.
    pub const PANE_LINES_SPACES: Self = Self(5);
    /// Suppress floating-pane borders and use spaces for other border cells.
    pub const PANE_LINES_NONE: Self = Self(6);
    /// Draw single-line Unicode borders with rounded corners.
    pub const PANE_LINES_ROUNDED: Self = Self(7);

    /// The number stored by the `pane-border-lines` option.
    pub const fn choice(self) -> i64 {
        self.0 as i64
    }

    /// Unknown option values retain the single-line drawing fallback and the original narrowing.
    pub fn from_option(choice: i64) -> Self {
        Self::try_from(choice).unwrap_or_else(|choice| Self(choice as u32))
    }
}

impl TryFrom<i64> for PaneBorderLines {
    type Error = i64;

    /// Accepts the eight defined border styles; rejects other values unchanged as the error.
    fn try_from(choice: i64) -> Result<Self, Self::Error> {
        match choice {
            0..=7 => Ok(Self(choice as u32)),
            _ => Err(choice),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Menu/popup border choice mirroring `enum box_lines`.
/// `-1` means the configured default; unknown narrowed option values remain representable
/// so drawing can leave the destination cell unchanged instead of choosing another border.
pub struct BoxLines(i32);
impl BoxLines {
    /// Defer to the configured menu or popup border style.
    pub const BOX_LINES_DEFAULT: Self = Self(-1);
    /// Draw single-line borders using the terminal's alternative character set.
    pub const BOX_LINES_SINGLE: Self = Self(0);
    /// Draw borders with Unicode double-line box characters.
    pub const BOX_LINES_DOUBLE: Self = Self(1);
    /// Draw borders with Unicode heavy-line box characters.
    pub const BOX_LINES_HEAVY: Self = Self(2);
    /// Draw borders using ASCII vertical bars, hyphens and plus signs.
    pub const BOX_LINES_SIMPLE: Self = Self(3);
    /// Draw single-line Unicode borders with rounded corners.
    pub const BOX_LINES_ROUNDED: Self = Self(4);
    /// Reserve a border-sized margin filled with spaces.
    pub const BOX_LINES_PADDED: Self = Self(5);
    /// Omit the border and its reserved margin.
    pub const BOX_LINES_NONE: Self = Self(6);

    /// The number stored by the menu and popup border-line options.
    pub const fn choice(self) -> i64 {
        self.0 as i64
    }

    /// Unknown option values leave drawn cells unchanged, including after the original narrowing.
    pub fn from_option(choice: i64) -> Self {
        Self::try_from(choice).unwrap_or_else(|choice| Self(choice as i32))
    }
}

impl TryFrom<i64> for BoxLines {
    type Error = i64;

    /// Accepts the known `box_lines` option range, preserving an unknown value as the error.
    fn try_from(choice: i64) -> Result<Self, Self::Error> {
        match choice {
            -1..=6 => Ok(Self(choice as i32)),
            _ => Err(choice),
        }
    }
}

#[cfg(test)]
mod tests {
    mod pane_border_lines {
        use super::super::PaneBorderLines;

        #[test]
        fn each_style_keeps_its_option_choice() {
            let styles = [
                PaneBorderLines::PANE_LINES_SINGLE,
                PaneBorderLines::PANE_LINES_DOUBLE,
                PaneBorderLines::PANE_LINES_HEAVY,
                PaneBorderLines::PANE_LINES_SIMPLE,
                PaneBorderLines::PANE_LINES_NUMBER,
                PaneBorderLines::PANE_LINES_SPACES,
                PaneBorderLines::PANE_LINES_NONE,
                PaneBorderLines::PANE_LINES_ROUNDED,
            ];
            for (choice, style) in styles
                .into_iter()
                .enumerate()
            {
                assert_eq!(style.choice(), choice as i64);
                assert_eq!(PaneBorderLines::try_from(choice as i64), Ok(style));
                assert_eq!(PaneBorderLines::from_option(choice as i64), style);
            }
        }

        #[test]
        fn unknown_option_choices_are_rejected() {
            for choice in [-1, 8, 99, i64::MAX] {
                assert_eq!(PaneBorderLines::try_from(choice), Err(choice));
            }
        }
    }

    mod box_lines {
        use super::super::BoxLines;

        #[test]
        fn each_style_keeps_its_option_choice() {
            let styles = [
                BoxLines::BOX_LINES_DEFAULT,
                BoxLines::BOX_LINES_SINGLE,
                BoxLines::BOX_LINES_DOUBLE,
                BoxLines::BOX_LINES_HEAVY,
                BoxLines::BOX_LINES_SIMPLE,
                BoxLines::BOX_LINES_ROUNDED,
                BoxLines::BOX_LINES_PADDED,
                BoxLines::BOX_LINES_NONE,
            ];
            for (index, style) in styles
                .into_iter()
                .enumerate()
            {
                let choice = index as i64 - 1;
                assert_eq!(style.choice(), choice);
                assert_eq!(BoxLines::try_from(choice), Ok(style));
                assert_eq!(BoxLines::from_option(choice), style);
            }
        }

        #[test]
        fn unknown_option_choices_are_rejected() {
            for choice in [-2, 7, 99, i64::MAX] {
                assert_eq!(BoxLines::try_from(choice), Err(choice));
            }
        }
    }
}
