use super::colour::Colour;

/// A pane's colour overrides: default foreground and background, plus the
/// palette entries set by OSC 4 and by the `pane-colours` option.
///
/// An absent table means "nothing set", which differs from a table of `None`
/// only in that clearing an entry of an absent table reports no change.
/// Mirrors `struct colour_palette`; owns the optional tables, and clones own
/// independent copies rather than sharing application overrides.
#[derive(Clone, Default)]
pub struct ColourPalette {
    foreground: Colour,
    background: Colour,
    /// Entries set by the application (OSC 4); these win over the option.
    overrides: Option<Box<PaletteTable>>,
    /// Entries from the `pane-colours` option.
    option_entries: Option<Box<PaletteTable>>,
}

/// An owned table's 256 indexed replacements; `None` leaves that entry unresolved.
/// Basic colours use indices 0-7 and bright colours 8-15, as in tmux's palette arrays.
type PaletteTable = [Option<Colour>; 256];

impl ColourPalette {
    /// The pane's default foreground, before indexed palette substitution.
    pub fn foreground(&self) -> Colour {
        self.foreground
    }

    /// The pane's default background, before indexed palette substitution.
    pub fn background(&self) -> Colour {
        self.background
    }

    /// Applies a default foreground from options or OSC 10/110.
    pub fn set_foreground(&mut self, colour: Colour) {
        self.foreground = colour;
    }

    /// Applies a default background from options or OSC 11/111.
    pub fn set_background(&mut self, colour: Colour) {
        self.background = colour;
    }

    /// The replacement for `colour` if the palette overrides it
    /// (`colour_palette_get`). Only the sixteen basic colours and palette
    /// entries can be overridden; the bright ones map to entries 8-15.
    /// [`Unset`](Colour::Unset) never is: tmux finds no entry for -1 in a pane
    /// without palette tables, and with them indexes out of bounds.
    #[must_use]
    pub fn get(&self, colour: Colour) -> Option<Colour> {
        let index = match colour {
            Colour::Basic(ansi) => ansi.index(),
            Colour::Bright(ansi) => 8 + ansi.index(),
            Colour::Palette(index) => index,
            _ => return None,
        };
        [&self.overrides, &self.option_entries]
            .into_iter()
            .find_map(|table| table.as_ref()?[usize::from(index)])
    }

    /// Sets or clears (`None`) an application override (`colour_palette_set`);
    /// returns whether anything may have changed.
    pub fn set(&mut self, index: u8, colour: Option<Colour>) -> bool {
        if colour.is_none()
            && self
                .overrides
                .is_none()
        {
            return false;
        }
        self.overrides
            .get_or_insert_with(|| Box::new([None; 256]))[usize::from(index)] = colour;
        true
    }

    /// Drops the application's changes (`colour_palette_clear`); the
    /// `pane-colours` entries stay.
    pub fn reset(&mut self) {
        self.foreground = Colour::Default;
        self.background = Colour::Default;
        self.overrides = None;
    }

    /// Installs the parsed `pane-colours` table (`colour_palette_from_option`).
    /// Replaces only the owned option table, dropping it for an empty array;
    /// application overrides and foreground/background defaults remain unchanged.
    pub fn set_option_entries(&mut self, entries: Option<Box<PaletteTable>>) {
        self.option_entries = entries;
    }
}

#[cfg(test)]
mod tests {
    use super::super::colour::AnsiColour;
    use super::{Colour, ColourPalette};
    use crate::test_fixtures::sample_colours;

    /// Given an owned option table, when cleared, then its allocation is released.
    #[test]
    fn empty_option_table_is_released() {
        let mut palette = ColourPalette::default();
        let table = Box::new([None; 256]);
        let allocation = table.as_ptr();
        palette.set_option_entries(Some(table));
        assert_eq!(
            palette
                .option_entries
                .as_ref()
                .unwrap()
                .as_ptr(),
            allocation
        );
        palette.set_option_entries(None);
        assert!(
            palette
                .option_entries
                .is_none()
        );
    }

    /// Given cloned application colours, when one palette resets, then the clone keeps its overrides.
    #[test]
    fn resetting_does_not_change_a_cloned_palette() {
        // Given
        let mut palette = ColourPalette {
            foreground: Colour::Palette(1),
            background: Colour::Rgb(2, 3, 4),
            ..ColourPalette::default()
        };
        palette.set(9, Some(Colour::Palette(42)));
        let copy = palette.clone();

        // When
        palette.reset();

        // Then
        assert_eq!((palette.foreground, palette.background), (Colour::Default, Colour::Default));
        assert_eq!((copy.foreground, copy.background), (Colour::Palette(1), Colour::Rgb(2, 3, 4)));
        assert_eq!(palette.get(Colour::Palette(9)), None);
        assert_eq!(copy.get(Colour::Palette(9)), Some(Colour::Palette(42)));
    }

    #[test]
    fn starts_empty_with_default_colours() {
        let palette = ColourPalette::default();
        assert_eq!(palette.foreground, Colour::Default);
        assert_eq!(palette.background, Colour::Default);
        for colour in sample_colours()
            .into_iter()
            .chain([Colour::Unset])
        {
            assert_eq!(palette.get(colour), None);
        }
    }

    #[test]
    fn overrides_the_sixteen_colours_and_palette_entries() {
        let mut palette = ColourPalette::default();
        let pink = Colour::Rgb(0xff, 0, 0x80);
        assert!(palette.set(1, Some(pink)));
        assert!(palette.set(9, Some(pink)));
        assert!(palette.set(200, Some(pink)));
        assert_eq!(palette.get(Colour::Basic(AnsiColour::Red)), Some(pink));
        assert_eq!(palette.get(Colour::Palette(1)), Some(pink));
        assert_eq!(palette.get(Colour::Bright(AnsiColour::Red)), Some(pink));
        assert_eq!(palette.get(Colour::Palette(200)), Some(pink));
        assert_eq!(palette.get(Colour::Palette(2)), None);
        for colour in [Colour::Default, Colour::Terminal, Colour::Unset, pink] {
            assert_eq!(palette.get(colour), None);
        }
    }

    #[test]
    fn clearing_reports_a_change_only_once_something_was_set() {
        let mut palette = ColourPalette::default();
        assert!(!palette.set(3, None));
        assert!(palette.set(3, Some(Colour::Palette(4))));
        assert!(palette.set(3, None));
        assert_eq!(palette.get(Colour::Palette(3)), None);
    }

    #[test]
    fn application_entries_win_over_the_option_and_reset_keeps_it() {
        let mut palette = ColourPalette::default();
        let mut option_entries = Box::new([None; 256]);
        option_entries[5] = Some(Colour::Palette(100));
        option_entries[6] = Some(Colour::Palette(101));
        palette.set_option_entries(Some(option_entries));
        palette.foreground = Colour::Palette(1);
        assert!(palette.set(5, Some(Colour::Palette(50))));
        assert_eq!(palette.get(Colour::Palette(5)), Some(Colour::Palette(50)));
        assert_eq!(palette.get(Colour::Palette(6)), Some(Colour::Palette(101)));

        palette.reset();
        assert_eq!(palette.foreground, Colour::Default);
        assert_eq!(palette.get(Colour::Palette(5)), Some(Colour::Palette(100)));
    }
}
