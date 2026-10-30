use crate::config::options::OptionOwner;
use crate::emulator::PaneScreenStore;
use crate::emulator::pane_screens::ScreenFlags;
use crate::format::style_options::OptionStyleReader;
use crate::format::{FormatBorrow, FormatFlags, FormatTag, FormatTree};
use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
use crate::kernel::colour::Colour;
use crate::kernel::colour::ColourPalette;
use crate::kernel::model_key::PaneKey;
use crate::kernel::style::style_add;
use crate::mux::ModelRegistry;
use crate::mux::window::Pane;

/// Port of `tty_default_colours()`: live pane style refresh with no store borrow across format expansion.
pub struct PaneStyles<'a> {
    borrow: FormatBorrow<'a>,
    pane: PaneKey,
}

impl<'a> PaneStyles<'a> {
    /// Prepares `tty_default_colours()` inputs for a pane that must remain registered during use.
    pub fn new(borrow: FormatBorrow<'a>, pane: PaneKey) -> Self {
        Self {
            borrow,
            pane,
        }
    }

    /// Consumes the pane's style-change flag and refreshes active then inactive style caches.
    /// Derived from `tty_default_colours()`; publishes each base cell before format expansion
    /// so recursive colour lookups observe it, with no store borrow across that expansion.
    /// Returns active selection with the flag check on cache hits, or resamples it after expansion.
    fn refresh(&self) -> bool {
        let borrow = self.borrow;
        let (active, changed) = {
            let mux = borrow.mux();
            mux.mux()
                .assert_registry_unborrowed();
            let registry = mux
                .mux()
                .registry()
                .borrow();
            let pane = registry
                .pane(self.pane)
                .expect("style pane is not registered");
            let active = pane_is_active(pane, &registry, self.pane);
            if !borrow
                .pane_screens()
                .flags(self.pane)
                .contains(ScreenFlags::STYLECHANGED)
            {
                (active, None)
            } else {
                borrow
                    .pane_screens()
                    .remove_flags(self.pane, ScreenFlags::STYLECHANGED);
                (active, Some((pane.id(), pane_default_cell(borrow.pane_screens(), self.pane))))
            }
        };
        let Some((id, mut active_cell)) = changed else {
            return active;
        };
        crate::log_debug!("%{}: style changed", id.get());
        let options = borrow.options(OptionOwner::Pane(self.pane));
        let mut formats = FormatTree::new_no_jobs(borrow, None, None, FormatTag::Pane(id), FormatFlags::NO_JOBS);
        formats.defaults(None, None, None, Some(self.pane));
        let mut reader = OptionStyleReader::with_owned(options, formats);

        // Recursive colour formats must see the same base cell the old in-place style expansion exposed.
        borrow
            .pane_screens()
            .set_window_cell(self.pane, true, active_cell);
        let active_style = style_add(&mut active_cell, &mut reader, b"window-active-style");
        borrow
            .pane_screens()
            .set_window_style(self.pane, true, active_cell, active_style.dim);
        let mut cell = {
            let registry = borrow
                .mux()
                .mux()
                .borrow_registry();
            registry
                .pane(self.pane)
                .expect("style pane disappeared");
            pane_default_cell(borrow.pane_screens(), self.pane)
        };
        borrow
            .pane_screens()
            .set_window_cell(self.pane, false, cell);
        let style = style_add(&mut cell, &mut reader, b"window-style");
        borrow
            .pane_screens()
            .set_window_style(self.pane, false, cell, style.dim);
        // Match format_free() before tty_default_colours() resamples the active pane.
        drop(reader);
        {
            let registry = borrow
                .mux()
                .mux()
                .borrow_registry();
            let pane = registry
                .pane(self.pane)
                .expect("style pane is not registered");
            pane_is_active(pane, &registry, self.pane)
        }
    }

    /// In `tty_default_colours()`, active style overrides each colour independently; dim follows active state.
    pub fn colours(&self) -> (Cell, u32) {
        let active = self.refresh();
        let [(normal_cell, normal_dim), (active_cell, active_dim)] = self
            .borrow
            .pane_screens()
            .window_styles(self.pane);
        let foreground = if active && active_cell.foreground != Colour::Default {
            active_cell.foreground
        } else {
            normal_cell.foreground
        };
        let background = if active && active_cell.background != Colour::Default {
            active_cell.background
        } else {
            normal_cell.background
        };
        (
            Cell {
                foreground,
                background,
                ..GRID_DEFAULT_CELL
            },
            if active { active_dim } else { normal_dim },
        )
    }
}

/// Reads `tty_default_colours()` selection from the style flag's model borrow, not presentation storage.
fn pane_is_active(pane: &Pane, registry: &ModelRegistry, key: PaneKey) -> bool {
    let window = registry
        .window_storage(
            pane.window_key()
                .expect("style pane has no window"),
        )
        .expect("style window is not registered");
    window.active_key() == Some(key)
}

/// Ports `tty_window_default_style()`, the palette base used by `tty_default_colours()`.
fn pane_default_cell(screens: &PaneScreenStore, key: PaneKey) -> Cell {
    let empty = ColourPalette::default();
    let records = screens.borrow();
    let palette = records
        .get(key)
        .map_or(&empty, |screens| screens.colour_palette());
    Cell {
        foreground: palette.foreground(),
        background: palette.background(),
        ..GRID_DEFAULT_CELL
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::options::OptionDef;
    use crate::emulator::pane_screens::ScreenFlags;
    use crate::format::test_support::FormatFixture;
    use crate::kernel::colour::AnsiColour;
    use crate::kernel::geometry::Size;

    mod refresh {
        use super::*;
        use crate::mux::test_support::window;

        /// An inactive pane whose window options may read its default colour recursively.
        fn pane(style: &[u8]) -> (FormatFixture, PaneKey) {
            let fixture = FormatFixture::new();
            let mux = fixture.mux();
            let globals = mux.globals();
            for name in [
                b"pane-scrollbars".as_slice(),
                b"pane-scrollbars-position",
                b"window-style",
                b"window-active-style",
            ] {
                globals
                    .global_window_options()
                    .borrow_mut()
                    .set_default(OptionDef::find(name).unwrap(), None);
            }
            globals
                .global_window_options()
                .borrow_mut()
                .set_string(b"window-style", style, false);
            let key = crate::mux::test_support::model_pane(mux, Size::default());
            mux.with_registry_and_screens_mut(|registry, screens| {
                // An inactive pane, so `window-style` (not `window-active-style`) applies.
                let window = registry
                    .pane(key)
                    .unwrap()
                    .window_key()
                    .unwrap();
                window::set_active_key(
                    registry
                        .window_mut(window)
                        .unwrap(),
                    None,
                );
                let palette = screens
                    .get_mut(key)
                    .unwrap()
                    .colour_palette_mut();
                palette.set_foreground(Colour::Basic(AnsiColour::Red));
                palette.set_background(Colour::Basic(AnsiColour::Blue));
                screens
                    .get_mut(key)
                    .unwrap()
                    .insert_flags(ScreenFlags::STYLECHANGED);
            });
            (fixture, key)
        }

        /// Adapts the current default-colour entry point to an owned result for assertions.
        fn colours(formats: FormatBorrow<'_>, key: PaneKey) -> (Cell, u32) {
            PaneStyles::new(formats, key).colours()
        }

        /// Given palette defaults and a normal style, when refreshed, then only style overrides replace the palette.
        #[test]
        fn normal_style_preserves_unoverridden_palette_colours() {
            // Given
            let (fixture, key) = pane(b"fg=green,dim=25");
            // When
            let (cell, dim) = colours(fixture.borrow(), key);
            // Then
            assert_eq!(cell.foreground, Colour::Basic(AnsiColour::Green), "style foreground");
            assert_eq!(cell.background, Colour::Basic(AnsiColour::Blue), "palette background");
            assert_eq!(dim, 25, "normal style dim");
            let mux = fixture.mux();
            assert!(
                !mux.screens()
                    .flags(key)
                    .contains(ScreenFlags::STYLECHANGED),
                "refresh flag"
            );
        }

        /// Given a style reading pane_bg, when it re-enters colour lookup, then the committed palette base is visible.
        #[test]
        fn recursive_format_reads_the_committed_default_base() {
            // Given
            let (fixture, key) = pane(b"fg=#{pane_bg}");
            // When
            let (cell, dim) = colours(fixture.borrow(), key);
            // Then
            assert_eq!(cell.foreground, Colour::Basic(AnsiColour::Blue), "recursive foreground");
            assert_eq!(cell.background, Colour::Basic(AnsiColour::Blue), "recursive background");
            assert_eq!(dim, 0, "recursive style dim");
        }

        /// Given an active pane, when its active style reads pane_bg, then the palette base is already cached.
        #[test]
        fn recursive_active_style_reads_the_committed_palette() {
            // Given
            let (fixture, key) = pane(b"fg=yellow,dim=12");
            let mux = fixture.mux();
            let globals = mux.globals();
            globals
                .global_window_options()
                .borrow_mut()
                .set_string(b"window-active-style", b"fg=#{pane_bg},dim=37", false);
            mux.with_registry_mut(|registry| {
                let window = registry
                    .pane(key)
                    .unwrap()
                    .window_key()
                    .unwrap();
                window::set_active_key(
                    registry
                        .window_mut(window)
                        .unwrap(),
                    Some(key),
                );
            });

            // When
            let (cell, dim) = colours(fixture.borrow(), key);

            // Then
            assert_eq!(cell.foreground, Colour::Basic(AnsiColour::Blue), "active recursive foreground");
            assert_eq!(cell.background, Colour::Basic(AnsiColour::Blue), "active palette background");
            assert_eq!(dim, 37, "active dim");
        }
    }
}
