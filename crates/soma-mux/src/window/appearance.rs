use soma_config::config_globals::ConfigGlobals;
use soma_config::cursor_colour::{CURSOR_COLOUR, CURSOR_STYLE, default_cursor_values};
use soma_config::options::option_owner::OptionOwner;
use soma_emulator::screen::default_cursor::DefaultCursor;
use soma_kernel::border::PaneBorderLines;
use soma_kernel::model_key::{PaneKey, WindowKey};
use soma_kernel::pane_mode_facts::PaneModeFacts;

use super::flags::PaneFlags;
use crate::mux_state::MuxState;
use crate::options::option_views::OptionViews;

/// Port of `window_pane_default_cursor()`: resolves inherited defaults without choosing or mutating a screen.
pub fn default_cursor_value(options: OptionViews<'_>, pane: PaneKey) -> DefaultCursor {
    let options = options.at(OptionOwner::Pane(pane));
    let colour = options.string(CURSOR_COLOUR);
    let (colour, style) = default_cursor_values(&colour, options.number(CURSOR_STYLE));
    DefaultCursor::new(colour, style)
}

/// Effective border-status row for a pane, after floating-only option choices are resolved.
/// Mirrors tmux's `PANE_STATUS_*` values; it describes drawing geometry, not session status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneStatus {
    /// Draws no pane-border status row (`PANE_STATUS_OFF`).
    Off,
    /// Places the pane-border status row above the pane (`PANE_STATUS_TOP`).
    Top,
    /// Places the pane-border status row below the pane (`PANE_STATUS_BOTTOM`).
    Bottom,
}

impl PaneStatus {
    /// Resolves tiled status at the option read point, without retaining model storage.
    pub fn for_window(options: OptionViews<'_>, key: WindowKey) -> Self {
        Self::from_option(
            options
                .at(OptionOwner::Window(key))
                .number(b"pane-border-status"),
            false,
        )
    }

    /// Resolves mode suppression, floating borders and inherited status in their original order.
    /// Port of `window_pane_get_pane_status()`; mode facts are supplied at the caller's read point.
    pub fn for_pane(mux: &MuxState, options: OptionViews<'_>, key: PaneKey, mode: PaneModeFacts) -> Self {
        // Step 1: resolve mux-owned geometry before reading inherited options.
        let (window, floating, zoomed) = {
            let registry = mux.borrow_registry();
            let pane = registry
                .pane(key)
                .expect("pane disappeared");
            let window_key = pane
                .window_key()
                .expect("pane has no window");
            let window = registry
                .window_storage(window_key)
                .expect("pane window disappeared");
            (
                window_key,
                pane.is_floating(window.layout()),
                pane.flags()
                    .contains(PaneFlags::ZOOMED),
            )
        };
        // Step 2: mode suppression precedes tiled policy and floating border/status choices.
        if zoomed && mode.hide_status {
            return Self::Off;
        }
        if !floating {
            return Self::for_window(options, window);
        }
        // This branch already established a floating pane, whose options inherit from its window.
        let lines = options
            .at(OptionOwner::Pane(key))
            .number(b"pane-border-lines");
        if PaneBorderLines::from_option(lines) == PaneBorderLines::PANE_LINES_NONE {
            return Self::Off;
        }
        Self::from_option(
            options
                .at(OptionOwner::Pane(key))
                .number(b"pane-border-status"),
            true,
        )
    }

    /// Resolves `pane-border-status`; floating-only choices become `Off` for tiled panes.
    /// Ports the choice handling in `window_get_pane_status()` and `window_pane_get_pane_status()`.
    pub(super) fn from_option(value: i64, floating: bool) -> Self {
        match value {
            1 => Self::Top,
            2 => Self::Bottom,
            3 if floating => Self::Top,
            4 if floating => Self::Bottom,
            _ => Self::Off,
        }
    }
}

/// Resolves floating/tiled ownership and the live pane/window/global option chain from concrete data.
pub(crate) fn pane_border_lines(mux: &MuxState, globals: &ConfigGlobals, key: PaneKey) -> PaneBorderLines {
    let value = {
        let registry = mux.borrow_registry();
        let pane = registry
            .pane(key)
            .expect("pane disappeared");
        let window_key = pane
            .window_key()
            .expect("pane has no window");
        let window = registry
            .window_storage(window_key)
            .expect("pane window disappeared");
        let local = pane
            .is_floating(window.layout())
            .then(|| {
                pane.options()
                    .get_only(b"pane-border-lines")
            })
            .flatten();
        local
            .or_else(|| {
                window
                    .options()
                    .get_only(b"pane-border-lines")
            })
            .map(|entry| entry.required_number(b"pane-border-lines"))
    };
    let value = value.unwrap_or_else(|| {
        globals
            .global_window_options()
            .borrow()
            .get_only(b"pane-border-lines")
            .expect("global pane-border-lines option exists")
            .required_number(b"pane-border-lines")
    });
    PaneBorderLines::from_option(value)
}

/// Window scrollbar policy matching tmux's `PANE_SCROLLBARS_*` option choices.
/// `On` reserves layout space; `Modal` and `AutoHide` use timed overlays when eligible.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollbarMode {
    /// Disables pane scrollbars, matching `PANE_SCROLLBARS_OFF`.
    #[default]
    Off,
    /// Allows an auto-hiding overlay only in copy or view mode (`PANE_SCROLLBARS_MODAL`).
    Modal,
    /// Reserves layout columns for an eligible scrollbar (`PANE_SCROLLBARS_ALWAYS`).
    On,
    /// Allows a timed overlay without requiring copy or view mode (`PANE_SCROLLBARS_AUTOHIDE`).
    AutoHide,
}

impl ScrollbarMode {
    /// Decodes a validated `pane-scrollbars` choice; values outside 0 through 3 are invalid.
    pub fn from_option(value: i64) -> Self {
        match value {
            0 => Self::Off,
            1 => Self::Modal,
            2 => Self::On,
            3 => Self::AutoHide,
            _ => unreachable!("validated pane-scrollbars choice"),
        }
    }
}

/// Side used for reserved or overlay scrollbar geometry, matching tmux's `PANE_SCROLLBARS_*` sides.
/// Stored on the window and shared by its panes; this value carries no layout ownership.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollbarPosition {
    /// Places scrollbar columns on the pane's right edge (`PANE_SCROLLBARS_RIGHT`).
    #[default]
    Right,
    /// Places scrollbar columns on the pane's left edge (`PANE_SCROLLBARS_LEFT`).
    Left,
}

impl ScrollbarPosition {
    /// Decodes a validated `pane-scrollbars-position` choice; only right (0) and left (1) are valid.
    pub fn from_option(value: i64) -> Self {
        match value {
            0 => Self::Right,
            1 => Self::Left,
            _ => unreachable!("validated pane-scrollbars-position choice"),
        }
    }
}

#[cfg(test)]
mod tests {
    use soma_config::options::option_def::OptionDef;
    use soma_emulator::screen::default_cursor::CursorStyle;
    use soma_emulator::screen::screen::{Screen, ScreenMode};
    use soma_emulator::screen_write::border::BorderCellType;
    use soma_kernel::attributes::CellAttributes;
    use soma_kernel::border::PaneBorderLines;
    use soma_kernel::cell::GRID_DEFAULT_CELL;
    use soma_kernel::colour::colour::{AnsiColour, Colour};

    use super::*;
    use crate::test_fixtures::MuxFixture;
    use crate::window::panes::Panes;

    mod border_status {
        use super::*;
        use crate::window::flags::PaneFlags;

        /// Given every option choice, when resolved, then floating-only choices affect only floating panes.
        #[test]
        fn status_options_distinguish_floating_only_borders() {
            // Given
            for (value, tiled, floating) in [
                (0, PaneStatus::Off, PaneStatus::Off),
                (1, PaneStatus::Top, PaneStatus::Top),
                (2, PaneStatus::Bottom, PaneStatus::Bottom),
                (3, PaneStatus::Off, PaneStatus::Top),
                (4, PaneStatus::Off, PaneStatus::Bottom),
            ] {
                // When / Then
                assert_eq!(PaneStatus::from_option(value, false), tiled, "tiled choice {value}");
                assert_eq!(PaneStatus::from_option(value, true), floating, "floating choice {value}");
            }
        }

        /// Only a zoomed pane suppresses status for the current hiding mode; floats use local choices.
        #[test]
        fn mode_suppression_and_floating_status_keep_their_precedence() {
            let fixture = MuxFixture::new();
            let key = fixture.linked_pane();
            let mux = fixture.mux();
            let globals = mux.globals();
            let mode = PaneModeFacts {
                active: true,
                hide_status: true,
            };
            globals
                .global_window_options()
                .borrow_mut()
                .set_number(b"pane-border-status", 1);
            assert_eq!(Panes::new(mux).pane_status(key, mode), PaneStatus::Top);
            mux.with_registry_mut(|registry| {
                registry
                    .pane_mut(key)
                    .unwrap()
                    .insert_flags(PaneFlags::ZOOMED)
            });
            assert_eq!(Panes::new(mux).pane_status(key, mode), PaneStatus::Off);
            mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.remove_flags(PaneFlags::ZOOMED);
                let cell = pane
                    .layout_cell()
                    .unwrap();
                let window = pane
                    .window_key()
                    .unwrap();
                registry
                    .window_mut(window)
                    .unwrap()
                    .layout_mut()
                    .set_floating(cell, true);
            });
            for (lines, choice, expected) in [
                (6, 1, PaneStatus::Off),
                (0, 0, PaneStatus::Off),
                (0, 1, PaneStatus::Top),
                (0, 2, PaneStatus::Bottom),
                (0, 3, PaneStatus::Top),
                (0, 4, PaneStatus::Bottom),
            ] {
                mux.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    pane.options_mut()
                        .set_number(b"pane-border-lines", lines);
                    pane.options_mut()
                        .set_number(b"pane-border-status", choice);
                });
                assert_eq!(Panes::new(mux).pane_status(key, mode), expected, "lines={lines} choice={choice}");
            }
        }
    }
    #[test]
    fn unknown_styles_keep_the_single_line_fallback() {
        let mut cell = GRID_DEFAULT_CELL;
        BorderCellType::DownRight.set_pane_cell(PaneBorderLines::from_option(99), None, &mut cell);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"l"
        );
        assert!(
            cell.attributes
                .contains(CellAttributes::CHARSET)
        );
    }

    mod default_cursor {
        use soma_emulator::screen_output::ScreenAppearance;

        use super::*;

        #[test]
        fn default_cursor_comes_from_the_options() {
            let fixture = MuxFixture::bare();
            let mut screen = Screen::default();
            screen.init(
                fixture
                    .emulator()
                    .screen_resources(),
                20,
                4,
                0,
            );
            {
                let globals = fixture
                    .mux()
                    .globals();
                let mut options = globals
                    .global_window_options()
                    .borrow_mut();
                for name in ["cursor-colour", "cursor-style"] {
                    let definition = OptionDef::find(name.as_bytes()).expect("cursor option is in the schema");
                    options.set_default(definition, None);
                }
                options.set_string(b"cursor-colour", b"red", false);
                options.set_number(b"cursor-style", 5);
            }
            let options = fixture.options(OptionOwner::GlobalWindow);
            let colour = options.string(CURSOR_COLOUR);
            let (colour, style) = default_cursor_values(&colour, options.number(CURSOR_STYLE));
            screen.apply_default_cursor(DefaultCursor::new(colour, style));

            let s = ScreenAppearance::from(&screen);
            assert_eq!(s.default_cursor_colour, Colour::Basic(AnsiColour::Red));
            assert_eq!(s.default_cursor_style, CursorStyle::Bar);
            assert_eq!(s.default_mode, ScreenMode::CURSOR_BLINKING);
            screen.free();
        }
    }
}
