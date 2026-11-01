use soma_config::options::option_owner::OptionOwner;
use soma_emulator::pane_screen_store::PaneScreenStore;
use soma_emulator::pane_screens::ScreenFlags;
use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};
use soma_kernel::colour::colour::Colour;
use soma_kernel::colour::colour_palette::ColourPalette;
use soma_kernel::model_key::PaneKey;
use soma_kernel::style::style_add;
use soma_mux::model_registry::ModelRegistry;
use soma_mux::window::pane::Pane;

use crate::format_borrow::FormatBorrow;
use crate::format_tree::{FormatFlags, FormatTree};
use crate::jobs::cache_identity::FormatTag;
use crate::style_options::OptionStyleReader;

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
        soma_platform::log_debug!("%{}: style changed", id.get());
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
    use soma_config::options::option_def::OptionDef;
    use soma_emulator::pane_screens::ScreenFlags;
    use soma_kernel::colour::colour::AnsiColour;
    use soma_kernel::geometry::Size;

    use super::*;
    use crate::test_fixtures::FormatFixture;

    mod refresh {
        use super::*;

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
            let key = fixture.model_pane(Size::default());
            mux.with_registry_and_screens_mut(|registry, screens| {
                // An inactive pane, so `window-style` (not `window-active-style`) applies.
                let window = registry
                    .pane(key)
                    .unwrap()
                    .window_key()
                    .unwrap();
                registry
                    .window_mut(window)
                    .unwrap()
                    .set_active(None);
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
                registry
                    .window_mut(window)
                    .unwrap()
                    .set_active(Some(key));
            });

            // When
            let (cell, dim) = colours(fixture.borrow(), key);

            // Then
            assert_eq!(cell.foreground, Colour::Basic(AnsiColour::Blue), "active recursive foreground");
            assert_eq!(cell.background, Colour::Basic(AnsiColour::Blue), "active palette background");
            assert_eq!(dim, 37, "active dim");
        }

        mod refresh_order {
            use std::cmp::Ordering;

            use bstr::{BStr, BString};
            use soma_emulator::pane_screens::PaneScreens;
            use soma_emulator::screen::screen::Screen;
            use soma_kernel::pane_mode_facts::PaneModeFacts;
            use soma_mux::mux_state::MuxState;
            use soma_mux::options::option_view::OptionView;
            use soma_slots::companion_slots::CompanionSlots;

            use super::*;
            use crate::pane_presentation_access::{PaneModeSummary, PaneModeValue, PanePresentationAccess};
            use crate::test_fixtures::ModelessPresentation;

            /// A pane in a mode whose defaults add the two stage observers; every other answer is modeless.
            struct StageObservers;

            impl PanePresentationAccess for StageObservers {
                fn pane_mode_facts(&self, models: &ModelRegistry, pane: PaneKey) -> Option<PaneModeFacts> {
                    models.pane(pane)?;
                    Some(PaneModeFacts {
                        active: true,
                        hide_status: false,
                    })
                }

                fn visit_visible_pane_screen(
                    &self,
                    mux: &MuxState,
                    screens: &PaneScreenStore,
                    pane: PaneKey,
                    read: &mut dyn FnMut(&Screen),
                ) {
                    ModelessPresentation.visit_visible_pane_screen(mux, screens, pane, read);
                }

                fn with_pane_search(&self, pane: PaneKey, read: &mut dyn FnMut(Option<&BStr>, bool)) {
                    ModelessPresentation.with_pane_search(pane, read);
                }

                fn pane_mode_summary(&self, models: &ModelRegistry, pane: PaneKey) -> Option<PaneModeSummary> {
                    ModelessPresentation.pane_mode_summary(models, pane)
                }

                fn pane_mode_value(
                    &self,
                    pane: PaneKey,
                    value: PaneModeValue,
                    options: OptionView<'_>,
                ) -> Option<BString> {
                    ModelessPresentation.pane_mode_value(pane, value, options)
                }

                fn copy_word(&self, pane: PaneKey, separators: &[u8], x: u32, y: u32) -> Option<BString> {
                    ModelessPresentation.copy_word(pane, separators, x, y)
                }

                fn copy_line(&self, pane: PaneKey, y: u32) -> Option<BString> {
                    ModelessPresentation.copy_line(pane, y)
                }

                fn copy_hyperlink(&self, pane: PaneKey, x: u32, y: u32) -> Option<BString> {
                    ModelessPresentation.copy_hyperlink(pane, x, y)
                }

                fn add_pane_mode_defaults(
                    &self,
                    _: PaneKey,
                    _: OptionView<'_>,
                    _: i64,
                    tree: &mut FormatTree<'_>,
                ) {
                    tree.add_callback(b"active_observation", active_observation);
                    tree.add_callback(b"normal_observation", normal_observation);
                }

                fn compare_pane_titles(
                    &self,
                    screens: &CompanionSlots<PaneKey, PaneScreens>,
                    left: PaneKey,
                    right: PaneKey,
                ) -> Ordering {
                    ModelessPresentation.compare_pane_titles(screens, left, right)
                }
            }

            fn active_observation(tree: &mut FormatTree<'_>) -> Option<BString> {
                let key = tree
                    .with_pane(Pane::model_key)
                    .unwrap();
                let input = tree.borrow();
                assert!(
                    !input
                        .pane_screens()
                        .flags(key)
                        .contains(ScreenFlags::STYLECHANGED)
                );
                let [(normal, normal_dim), (active, active_dim)] = input
                    .pane_screens()
                    .window_styles(key);
                assert_eq!(
                    (normal.foreground, normal.background, normal_dim),
                    (Colour::Basic(AnsiColour::White), Colour::Basic(AnsiColour::Black), 17)
                );
                assert_eq!(
                    (active.foreground, active.background, active_dim),
                    (Colour::Basic(AnsiColour::Red), Colour::Basic(AnsiColour::Blue), 23)
                );
                let recursive = PaneStyles::new(input, key)
                    .colours()
                    .0;
                assert_eq!((recursive.foreground, recursive.background), (active.foreground, active.background));
                assert_eq!(
                    input
                        .pane_screens()
                        .window_styles(key)[1]
                        .1,
                    23,
                    "recursive read retains old active dim"
                );
                // The normal base must sample the palette again after active expansion has returned.
                input
                    .pane_screens()
                    .with_pane_mut(key, |screens| {
                        let palette = screens.colour_palette_mut();
                        palette.set_foreground(Colour::Basic(AnsiColour::Yellow));
                        palette.set_background(Colour::Basic(AnsiColour::Cyan));
                    })
                    .unwrap();
                Some(BString::from("fg=green,dim=37"))
            }

            fn normal_observation(tree: &mut FormatTree<'_>) -> Option<BString> {
                assert_eq!(
                    tree.expand(b"#{active_observation}"),
                    BString::from("fg=green,dim=37"),
                    "both styles use the same reader/tree"
                );
                let key = tree
                    .with_pane(Pane::model_key)
                    .unwrap();
                let input = tree.borrow();
                let [(normal, normal_dim), (active, active_dim)] = input
                    .pane_screens()
                    .window_styles(key);
                assert_eq!(
                    (active.foreground, active.background, active_dim),
                    (Colour::Basic(AnsiColour::Green), Colour::Basic(AnsiColour::Blue), 37)
                );
                assert_eq!(
                    (normal.foreground, normal.background, normal_dim),
                    (Colour::Basic(AnsiColour::Yellow), Colour::Basic(AnsiColour::Cyan), 17)
                );
                let window = tree
                    .with_pane(|pane| {
                        pane.window_key()
                            .unwrap()
                    })
                    .unwrap();
                input
                    .mux()
                    .with_registry_mut(|models| {
                        models
                            .window_mut(window)
                            .unwrap()
                            .set_active(None);
                    });
                let recursive = PaneStyles::new(input, key)
                    .colours()
                    .0;
                assert_eq!((recursive.foreground, recursive.background), (normal.foreground, normal.background));
                assert_eq!(
                    input
                        .pane_screens()
                        .window_styles(key)[0]
                        .1,
                    17,
                    "recursive read retains old normal dim"
                );
                Some(BString::from("fg=magenta,dim=12"))
            }

            /// C tty.c:2986–3023: publish active/normal bases before expansion, keep old dim on recursion, then
            /// resample active.
            #[test]
            fn recursive_callbacks_observe_each_cache_stage_and_final_active_selection() {
                let (fixture, key) = pane(b"#{normal_observation}");
                let mux = fixture.mux();
                mux.globals()
                    .global_window_options()
                    .borrow_mut()
                    .set_string(b"window-active-style", b"#{active_observation}", false);
                mux.with_registry_mut(|registry| {
                    let window = registry
                        .pane(key)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(key));
                });
                let normal = Cell {
                    foreground: Colour::Basic(AnsiColour::White),
                    background: Colour::Basic(AnsiColour::Black),
                    ..GRID_DEFAULT_CELL
                };
                mux.screens()
                    .set_window_style(key, false, normal, 17);
                let active = Cell {
                    foreground: Colour::Basic(AnsiColour::Yellow),
                    background: Colour::Basic(AnsiColour::White),
                    ..GRID_DEFAULT_CELL
                };
                mux.screens()
                    .set_window_style(key, true, active, 23);
                let presentation = StageObservers;

                let (cell, dim) = colours(fixture.borrow_presenting(&presentation), key);

                assert_eq!(
                    (cell.foreground, cell.background, dim),
                    (Colour::Basic(AnsiColour::Magenta), Colour::Basic(AnsiColour::Cyan), 12)
                );
                let [(_, normal_dim), (_, active_dim)] = mux
                    .screens()
                    .window_styles(key);
                assert_eq!((normal_dim, active_dim), (12, 37));
                // A clean cache hit must not construct another reader or invoke the stage observers again.
                assert_eq!(colours(fixture.borrow_presenting(&presentation), key), (cell, dim));
            }
        }
    }
}
