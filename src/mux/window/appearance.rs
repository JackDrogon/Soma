use super::*;
use crate::mux::model::ModelRegistry;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneStatus {
    Off,
    Top,
    Bottom,
}

impl PaneStatus {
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

impl WinLink {
    pub(crate) fn printable_flags(
        &self,
        registry: &ModelRegistry,
        escape: bool,
        marked: Option<WinLinkKey>,
    ) -> BString {
        let key = self
            .key()
            .expect("registered link has no key");
        let session = registry
            .session(
                self.session_key()
                    .expect("link owner key"),
            )
            .expect("link session disappeared");
        let window = registry
            .window_storage(
                self.window_key()
                    .expect("link has no window"),
            )
            .expect("link window disappeared");
        let mut flags = Vec::with_capacity(9);
        if self
            .flags()
            .contains(WinLinkFlags::ACTIVITY)
        {
            flags.push(b'#');
            if escape {
                flags.push(b'#');
            }
        }
        if self
            .flags()
            .contains(WinLinkFlags::BELL)
        {
            flags.push(b'!');
        }
        if self
            .flags()
            .contains(WinLinkFlags::SILENCE)
        {
            flags.push(b'~');
        }
        if session.current_key() == Some(key) {
            flags.push(b'*');
        }
        if session.last_link_key() == Some(key) {
            flags.push(b'-');
        }
        if marked == Some(key) {
            flags.push(b'M');
        }
        if window
            .modal_key()
            .is_some()
        {
            flags.push(b'O');
        }
        if window
            .flags()
            .contains(WindowFlags::ZOOMED)
        {
            flags.push(b'Z');
        }
        flags.into()
    }
}

impl CoreState {
    pub(crate) fn window_pane_status(&self, key: WindowKey) -> PaneStatus {
        PaneStatus::from_option(
            self.options(OptionOwner::Window(key))
                .number(b"pane-border-status"),
            false,
        )
    }
}

/// Copies the matching border range so a later redraw cannot invalidate it.
pub fn window_pane_status_get_range(
    core: &CoreState,
    key: Option<PaneKey>,
    column: u32,
    row: u32,
) -> Option<StyleRange> {
    let key = key?;
    let status = core
        .panes()
        .pane_status(key);
    core.with_registry(|registry| {
        registry
            .pane(key)?
            .status_range(column, row, status)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::options::OptionDef;
    use crate::mux::window::test_support::install_mode_screen;
    use crate::terminal::colour::AnsiColour;
    use crate::terminal::input::test_support::PaneFixture;
    use crate::terminal::screen::CursorStyle;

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
        let base_cursor = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(key)
                .unwrap();
            for name in [b"cursor-style".as_slice(), b"cursor-colour"] {
                pane.options_mut()
                    .set_default(core, OptionDef::find(name).unwrap());
            }
            pane.options_mut()
                .set_number(b"cursor-style", 5);
            pane.options_mut()
                .set_string(b"cursor-colour", b"red", false);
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
        core.panes()
            .default_cursor(key);

        // Then
        core.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .unwrap();
            pane.with_screen(|screen| {
                assert_eq!(screen.default_cursor_style(), CursorStyle::Bar);
                assert!(
                    screen
                        .default_mode()
                        .contains(ScreenMode::CURSOR_BLINKING)
                );
                assert_eq!(screen.default_cursor_colour(), Colour::Basic(AnsiColour::Red));
            });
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

    mod border_status {
        use super::*;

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
    }
}
