use super::*;
use crate::app::core::CoreState;
use crate::format::{FormatFlags, FormatTag};
use crate::mux::window::PaneFlags;

/// Default pane colours and style refresh over a borrowed root, with no borrow across format expansion.
pub(crate) struct TtyPaneStyle<'a> {
    core: &'a CoreState,
    pane: PaneKey,
}

impl<'a> TtyPaneStyle<'a> {
    pub(crate) fn new(core: &'a CoreState, pane: PaneKey) -> Self {
        Self {
            core,
            pane,
        }
    }

    fn refresh(&self) {
        let changed = self
            .core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(self.pane)
                    .expect("style pane is not registered");
                if !pane
                    .flags()
                    .contains(PaneFlags::STYLECHANGED)
                {
                    return None;
                }
                pane.remove_flags(PaneFlags::STYLECHANGED);
                Some((pane.id(), pane_default_cell(pane)))
            });
        let Some((id, mut active_cell)) = changed else { return };
        crate::log_debug!("%{}: style changed", id.get());
        let options = self
            .core
            .options(OptionOwner::Pane(self.pane));
        let mut formats =
            FormatTree::new_no_jobs(self.core, None, None, FormatTag::Pane(id), FormatFlags::NO_JOBS);
        formats.defaults(None, None, None, Some(self.pane));

        // Recursive colour formats must see the same base cell the old in-place style expansion exposed.
        self.core
            .with_registry_mut(|registry| {
                registry
                    .pane_mut(self.pane)
                    .expect("style pane disappeared")
                    .set_cached_window_cell(true, active_cell);
            });
        let active_style = style_add(&mut active_cell, options, b"window-active-style", Some(&mut formats));
        let mut cell = self
            .core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(self.pane)
                    .expect("style pane disappeared");
                pane.set_cached_window_cell(true, active_cell);
                pane.set_cached_window_dim(true, active_style.dim);
                let cell = pane_default_cell(pane);
                pane.set_cached_window_cell(false, cell);
                cell
            });
        let style = style_add(&mut cell, options, b"window-style", Some(&mut formats));
        self.core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(self.pane)
                    .expect("style pane disappeared");
                pane.set_cached_window_cell(false, cell);
                pane.set_cached_window_dim(false, style.dim);
            });
    }

    /// The active style overrides each colour independently; dim follows the pane's active state.
    pub(crate) fn colours(&self) -> (Cell, u32) {
        self.refresh();
        self.core
            .with_registry(|registry| {
                let pane = registry
                    .pane(self.pane)
                    .expect("style pane is not registered");
                let window = registry
                    .window_storage(
                        pane.window_key()
                            .expect("style pane has no window"),
                    )
                    .expect("style window is not registered");
                let active = window.active_key() == Some(self.pane);
                let (active_cell, active_dim) = pane.cached_window_cell(true);
                let (normal_cell, normal_dim) = pane.cached_window_cell(false);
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
            })
    }
}

/// The default cell with the pane palette's default colours.
fn pane_default_cell(pane: &Pane) -> Cell {
    Cell {
        foreground: pane
            .colour_palette()
            .foreground(),
        background: pane
            .colour_palette()
            .background(),
        ..GRID_DEFAULT_CELL
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::test_support::test_core;
    use crate::app::core::{CoreOwner, CoreState};
    use crate::config::options::OptionDef;
    use crate::mux::window::PaneFlags;

    mod refresh {
        use super::*;

        /// An inactive pane whose window options may read its default colour recursively.
        fn pane(style: &[u8]) -> (CoreOwner, PaneKey) {
            let core = test_core();
            for name in [
                b"pane-scrollbars".as_slice(),
                b"pane-scrollbars-position",
                b"window-style",
                b"window-active-style",
            ] {
                core.global_window_options()
                    .borrow_mut()
                    .set_default(&core, OptionDef::find(name).unwrap());
            }
            core.global_window_options()
                .borrow_mut()
                .set_string(b"window-style", style, false);
            let key = crate::mux::window::test_support::pane(&core, crate::geometry::Size::default());
            core.with_registry_mut(|registry| {
                // An inactive pane, so `window-style` (not `window-active-style`) applies.
                let window = registry
                    .pane(key)
                    .unwrap()
                    .window_key()
                    .unwrap();
                registry
                    .window_mut(window)
                    .unwrap()
                    .set_active_key(None);
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.colour_palette_mut()
                    .set_foreground(Colour::Basic(AnsiColour::Red));
                pane.colour_palette_mut()
                    .set_background(Colour::Basic(AnsiColour::Blue));
                pane.insert_flags(PaneFlags::STYLECHANGED);
            });
            (core, key)
        }

        /// Adapts the current default-colour entry point to an owned result for assertions.
        fn colours(core: &CoreState, key: PaneKey) -> (Cell, u32) {
            TtyPaneStyle::new(core, key).colours()
        }

        /// Given palette defaults and a normal style, when refreshed, then only style overrides replace the palette.
        #[test]
        fn normal_style_preserves_unoverridden_palette_colours() {
            // Given
            let (core, key) = pane(b"fg=green,dim=25");
            // When
            let (cell, dim) = colours(&core, key);
            // Then
            assert_eq!(cell.foreground, Colour::Basic(AnsiColour::Green), "style foreground");
            assert_eq!(cell.background, Colour::Basic(AnsiColour::Blue), "palette background");
            assert_eq!(dim, 25, "normal style dim");
            assert!(
                core.with_registry(|registry| !registry
                    .pane(key)
                    .unwrap()
                    .flags()
                    .contains(PaneFlags::STYLECHANGED)),
                "refresh flag"
            );
        }

        /// Given a style reading pane_bg, when it re-enters colour lookup, then the committed palette base is visible.
        #[test]
        fn recursive_format_reads_the_committed_default_base() {
            // Given
            let (core, key) = pane(b"fg=#{pane_bg}");
            // When
            let (cell, dim) = colours(&core, key);
            // Then
            assert_eq!(cell.foreground, Colour::Basic(AnsiColour::Blue), "recursive foreground");
            assert_eq!(cell.background, Colour::Basic(AnsiColour::Blue), "recursive background");
            assert_eq!(dim, 0, "recursive style dim");
        }

        /// Given an active pane, when its active style reads pane_bg, then the palette base is already cached.
        #[test]
        fn recursive_active_style_reads_the_committed_palette() {
            // Given
            let (core, key) = pane(b"fg=yellow,dim=12");
            core.global_window_options()
                .borrow_mut()
                .set_string(b"window-active-style", b"fg=#{pane_bg},dim=37", false);
            core.with_registry_mut(|registry| {
                let window = registry
                    .pane(key)
                    .unwrap()
                    .window_key()
                    .unwrap();
                registry
                    .window_mut(window)
                    .unwrap()
                    .set_active_key(Some(key));
            });

            // When
            let (cell, dim) = colours(&core, key);

            // Then
            assert_eq!(cell.foreground, Colour::Basic(AnsiColour::Blue), "active recursive foreground");
            assert_eq!(cell.background, Colour::Basic(AnsiColour::Blue), "active palette background");
            assert_eq!(dim, 37, "active dim");
        }
    }
}
