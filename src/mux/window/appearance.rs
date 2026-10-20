use super::PaneFlags;
use crate::config::config_globals::ConfigGlobals;
use crate::config::cursor_colour::{CURSOR_COLOUR, CURSOR_STYLE, default_cursor_values};
use crate::config::options::OptionOwner;
use crate::emulator::screen::DefaultCursor;
use crate::kernel::PaneModeFacts;
use crate::kernel::border::PaneBorderLines;
use crate::kernel::model_key::{PaneKey, WindowKey};
use crate::mux::mux_state::MuxState;
use crate::mux::options::OptionViews;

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
    Off,
    Top,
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
    #[default]
    Off,
    Modal,
    On,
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
    #[default]
    Right,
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
    use super::*;
    use crate::config::options::OptionDef;
    use crate::emulator::screen::CursorStyle;
    use crate::emulator::screen::{Screen, ScreenMode};
    use crate::emulator::screen_write::BorderCellType;
    use crate::emulator::test_support::input::PaneFixture;
    use crate::kernel::attributes::CellAttributes;
    use crate::kernel::border::PaneBorderLines;
    use crate::kernel::cell::GRID_DEFAULT_CELL;
    use crate::kernel::colour::AnsiColour;
    use crate::kernel::colour::Colour;
    use crate::mux::window::Panes;
    use crate::mux::window::test_support::install_mode_screen;

    /// Given pane cursor options and a visible mode, applying the defaults changes only the mode screen.
    #[test]
    fn default_cursor_reaches_the_visible_screen() {
        // Given
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(0);
        let core = fixture.core();
        let key = fixture.pane();
        let base_cursor = core
            .mux_borrow()
            .with_registry_and_screens_mut(|registry, screens| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                for name in [b"cursor-style".as_slice(), b"cursor-colour"] {
                    pane.options_mut()
                        .set_default(OptionDef::find(name).unwrap(), None);
                }
                pane.options_mut()
                    .set_number(b"cursor-style", 5);
                pane.options_mut()
                    .set_string(b"cursor-colour", b"red", false);
                let pane = screens
                    .get(key)
                    .unwrap();
                (
                    pane.base()
                        .default_cursor_style(),
                    pane.base()
                        .default_mode(),
                    pane.base()
                        .default_cursor_colour(),
                )
            });
        install_mode_screen(core, key, Screen::default());

        // When
        crate::server::pane_presentation::apply_default_cursor(core.server_borrow(), key);

        // Then
        let server = core.server_borrow();
        server
            .visible_screens()
            .read(key, |screen| {
                assert_eq!(screen.default_cursor_style(), CursorStyle::Bar);
                assert!(
                    screen
                        .default_mode()
                        .contains(ScreenMode::CURSOR_BLINKING)
                );
                assert_eq!(screen.default_cursor_colour(), Colour::Basic(AnsiColour::Red));
            })
            .unwrap();
        core.mux_borrow()
            .with_registry_and_screens(|_, screens| {
                let pane = screens
                    .get(key)
                    .unwrap();
                assert_eq!(
                    (
                        pane.base()
                            .default_cursor_style(),
                        pane.base()
                            .default_mode(),
                        pane.base()
                            .default_cursor_colour(),
                    ),
                    base_cursor,
                    "the base screen keeps its defaults while a mode is visible"
                );
            });
    }

    /// Creation initializes base defaults; each cursor option change updates only the visible mode screen.
    #[test]
    fn cursor_defaults_follow_creation_and_option_changes() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(0);
        let core = fixture.core();
        let mux = core.mux_borrow();
        let globals = mux.globals();
        let server = core.server_borrow();
        globals
            .global_window_options()
            .borrow_mut()
            .set_number(b"cursor-style", 5);
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"cursor-colour", b"red", false);
        let window = mux.with_registry(|registry| {
            registry
                .pane(fixture.pane())
                .unwrap()
                .window_key()
                .unwrap()
        });
        let key =
            crate::server::pane_create::add_pane(server, window, Some(fixture.pane()), 0, Default::default());
        mux.screens()
            .with_pane(key, |screens| {
                assert_eq!(
                    screens
                        .base()
                        .default_cursor_style(),
                    CursorStyle::Bar
                );
                assert_eq!(
                    screens
                        .base()
                        .default_cursor_colour(),
                    Colour::Basic(AnsiColour::Red)
                );
                assert!(
                    screens
                        .base()
                        .default_mode()
                        .contains(ScreenMode::CURSOR_BLINKING)
                );
            })
            .unwrap();
        let mut arguments = crate::language::Args::default();
        assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
            key,
            Some(key),
            &crate::ui::mode::copy::WINDOW_COPY_MODE,
            None,
            None,
            Some(&mut arguments),
        ));
        globals
            .global_window_options()
            .borrow_mut()
            .set_number(b"cursor-style", 3);
        crate::server::option_changes::OptionChanges::new(server).push(b"cursor-style");
        server
            .visible_screens()
            .read(key, |screen| assert_eq!(screen.default_cursor_style(), CursorStyle::Underline))
            .unwrap();
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"cursor-colour", b"blue", false);
        crate::server::option_changes::OptionChanges::new(server).push(b"cursor-colour");
        server
            .visible_screens()
            .read(key, |screen| assert_eq!(screen.default_cursor_colour(), Colour::Basic(AnsiColour::Blue)))
            .unwrap();
        mux.screens()
            .with_pane(key, |screens| {
                assert_eq!(
                    screens
                        .base()
                        .default_cursor_style(),
                    CursorStyle::Bar
                );
                assert_eq!(
                    screens
                        .base()
                        .default_cursor_colour(),
                    Colour::Basic(AnsiColour::Red)
                );
            })
            .unwrap();
    }

    mod border_status {
        use super::*;
        use crate::mux::window::PaneFlags;
        use crate::ui::mode::WindowModeEntry;
        use crate::ui::mode::descriptor::probe::ModeFixture;
        use crate::ui::mode::panes::WindowPanesFlags;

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
            static MODE: ModeFixture =
                ModeFixture::new(&MODE, c"hidden-status", WindowPanesFlags::HIDE_PANE_STATUS, |_, ()| {});
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let globals = mux.globals();
            let formats = core.format_borrow();
            let key = fixture.pane();
            globals
                .global_window_options()
                .borrow_mut()
                .set_number(b"pane-border-status", 1);
            let entry = mux.with_registry(|registry| {
                WindowModeEntry::new(
                    registry
                        .pane(key)
                        .unwrap(),
                    None,
                    MODE.descriptor(),
                    core.ui_borrow()
                        .new_mode_instance(),
                )
            });
            core.ui_borrow()
                .with_pane_ui_mut(key, |ui| ui.insert_mode_entry(0, entry))
                .unwrap();
            assert_eq!(
                Panes::new(mux).pane_status(
                    key,
                    formats
                        .pane_mode_facts(key)
                        .unwrap()
                ),
                PaneStatus::Top
            );
            mux.with_registry_mut(|registry| {
                registry
                    .pane_mut(key)
                    .unwrap()
                    .insert_flags(PaneFlags::ZOOMED)
            });
            assert_eq!(
                Panes::new(mux).pane_status(
                    key,
                    formats
                        .pane_mode_facts(key)
                        .unwrap()
                ),
                PaneStatus::Off
            );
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
                assert_eq!(
                    Panes::new(mux).pane_status(
                        key,
                        formats
                            .pane_mode_facts(key)
                            .unwrap()
                    ),
                    expected,
                    "lines={lines} choice={choice}"
                );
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
}
