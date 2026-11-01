//! Option interpretation for a pane's colour palette.

use soma_kernel::colour::colour::Colour;
use soma_kernel::colour::colour_palette::ColourPalette;

use crate::options::option_entry::OptionEntry;

/// Option name for the indexed colour overrides applied to a pane's palette.
pub const PANE_COLOURS: &[u8] = b"pane-colours";

/// Reloads `pane-colours` without changing application overrides or defaults.
/// The inherited option must exist and contain parsed colour numbers. An empty
/// array releases the table; a nonempty array retains the existing 256-slot shape.
pub fn update_palette(palette: &mut ColourPalette, option: Option<&OptionEntry>) {
    let option = option.expect("pane-colours has a global default");
    if option
        .array_items()
        .next()
        .is_none()
    {
        palette.set_option_entries(None);
        return;
    }
    let mut table = Box::new([None; 256]);
    for (index, entry) in (0..).zip(table.iter_mut()) {
        let item = option.array_item_at(index);
        *entry = item.and_then(|item| {
            // The option only accepts parsed colours, so the number decodes.
            Colour::try_from(item.number() as i32).ok()
        });
    }
    palette.set_option_entries(Some(table));
}

#[cfg(test)]
mod tests {
    use super::{Colour, ColourPalette, PANE_COLOURS, update_palette};
    use crate::config_globals::ConfigGlobals;

    /// Given an empty pane-colours option, when reloaded, then no option table is retained.
    #[test]
    fn empty_option_reload_discards_entries_but_keeps_application_overrides() {
        use crate::options;
        // Given
        let globals = ConfigGlobals::new();
        let mut palette = ColourPalette::default();
        palette.set(5, Some(Colour::Palette(50)));
        {
            let mut options = globals
                .global_window_options()
                .borrow_mut();
            let definition =
                options::option_def::OptionDef::find(b"pane-colours").expect("pane-colours definition");
            options.set_default(definition, None);
            let option = options
                .get_only_mut(b"pane-colours")
                .expect("pane-colours default");
            option
                .array_set(b"6", b"colour101", false)
                .expect("set option colour");
        }
        {
            let options = globals
                .global_window_options()
                .borrow();
            let entry = options.get_only(PANE_COLOURS);
            update_palette(&mut palette, entry);
        }
        assert_eq!(palette.get(Colour::Palette(6)), Some(Colour::Palette(101)));
        {
            let mut options = globals
                .global_window_options()
                .borrow_mut();
            let option = options
                .get_only_mut(b"pane-colours")
                .expect("pane-colours default");
            option.array_clear();
        }

        // When
        {
            let options = globals
                .global_window_options()
                .borrow();
            let entry = options.get_only(PANE_COLOURS);
            update_palette(&mut palette, entry);
        }

        // Then
        assert_eq!(palette.get(Colour::Palette(5)), Some(Colour::Palette(50)));
        assert_eq!(palette.get(Colour::Palette(6)), None);
    }

    #[test]
    fn sparse_option_reload_keeps_defaults_overrides_and_the_256_slot_boundary() {
        use crate::options;
        let globals = ConfigGlobals::new();
        globals
            .global_window_options()
            .borrow_mut()
            .set_default(options::option_def::OptionDef::find(b"pane-colours").unwrap(), None);
        let mut palette = ColourPalette::default();
        palette.set_foreground(Colour::Palette(1));
        palette.set_background(Colour::Rgb(2, 3, 4));
        palette.set(5, Some(Colour::Palette(50)));
        {
            let mut options = globals
                .global_window_options()
                .borrow_mut();
            let option = options.get_only_mut(b"pane-colours");
            let option = option.unwrap();
            for (index, colour) in [
                (b"5".as_slice(), b"colour100".as_slice()),
                (b"6", b"colour101"),
                (b"255", b"#010203"),
                (b"300", b"colour200"),
            ] {
                option
                    .array_set(index, colour, false)
                    .unwrap();
            }
        }
        {
            let options = globals
                .global_window_options()
                .borrow();
            let entry = options.get_only(PANE_COLOURS);
            update_palette(&mut palette, entry);
        }
        assert_eq!(palette.foreground(), Colour::Palette(1));
        assert_eq!(palette.background(), Colour::Rgb(2, 3, 4));
        assert_eq!(palette.get(Colour::Palette(5)), Some(Colour::Palette(50)));
        assert_eq!(palette.get(Colour::Palette(6)), Some(Colour::Palette(101)));
        assert_eq!(palette.get(Colour::Palette(255)), Some(Colour::Rgb(1, 2, 3)));
        assert_eq!(palette.get(Colour::Palette(44)), None);
        palette.reset();
        assert_eq!(palette.get(Colour::Palette(5)), Some(Colour::Palette(100)));
        assert_eq!(palette.get(Colour::Palette(6)), Some(Colour::Palette(101)));
    }
}
