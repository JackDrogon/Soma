use super::*;
use crate::mux::model::ModelRegistry;
use crate::terminal::screen::DefaultCursor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneStatus {
    Off,
    Top,
    Bottom,
}

impl PaneStatus {
    pub(super) fn from_option(value: i64, floating: bool) -> Self {
        match value as i32 {
            PANE_STATUS_TOP => Self::Top,
            PANE_STATUS_BOTTOM => Self::Bottom,
            PANE_STATUS_TOP_FLOATING if floating => Self::Top,
            PANE_STATUS_BOTTOM_FLOATING if floating => Self::Bottom,
            _ => Self::Off,
        }
    }
}

impl From<PaneStatus> for i32 {
    fn from(status: PaneStatus) -> Self {
        match status {
            PaneStatus::Off => PANE_STATUS_OFF,
            PaneStatus::Top => PANE_STATUS_TOP,
            PaneStatus::Bottom => PANE_STATUS_BOTTOM,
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
            .key
            .expect("registered link has no key");
        let session = registry
            .session(self.session)
            .expect("link session disappeared");
        let window = registry
            .window_storage(
                self.window_key()
                    .expect("link has no window"),
            )
            .expect("link window disappeared");
        let mut flags = Vec::with_capacity(9);
        if self.flags & WINLINK_ACTIVITY != 0 {
            flags.push(b'#');
            if escape {
                flags.push(b'#');
            }
        }
        if self.flags & WINLINK_BELL != 0 {
            flags.push(b'!');
        }
        if self.flags & WINLINK_SILENCE != 0 {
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
        if window.flags & WINDOW_ZOOMED != 0 {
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

pub(crate) fn window_pane_default_cursor(core: &CoreState, key: PaneKey) {
    let cursor = DefaultCursor::read(core.options(OptionOwner::Pane(key)));
    core.with_registry_mut(|registry| {
        registry
            .pane_mut(key)
            .expect("cursor pane disappeared")
            .with_screen_mut(|screen| screen.apply_default_cursor(cursor));
    });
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

pub fn window_get_pane_lines(core: &CoreState, window: &Window) -> PaneBorderLines {
    PaneBorderLines(option_number(core, window.option_owner(), b"pane-border-lines") as u32)
}

pub fn window_pane_get_pane_lines(core: &CoreState, pane: &Pane, window: &Window) -> PaneBorderLines {
    let owner = if pane.is_floating(&window.layout) {
        OptionOwner::Pane(pane.model_key())
    } else {
        window.option_owner()
    };
    PaneBorderLines(option_number(core, owner, b"pane-border-lines") as u32)
}

pub fn window_pane_get_pane_status(core: &CoreState, key: PaneKey) -> i32 {
    core.panes()
        .pane_status(key)
        .into()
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
                pane.options
                    .set_default(core, OptionDef::find(name).unwrap());
            }
            pane.options
                .set_number(b"cursor-style", 5);
            pane.options
                .set_string(b"cursor-colour", b"red", false);
            (
                pane.base()
                    .default_cursor_style,
                pane.base()
                    .default_mode,
                pane.base()
                    .default_cursor_colour,
            )
        });
        install_mode_screen(core, key, Screen::default());

        // When
        window_pane_default_cursor(core, key);

        // Then
        core.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .unwrap();
            pane.with_screen(|screen| {
                assert_eq!(screen.default_cursor_style, CursorStyle::Bar);
                assert!(
                    screen
                        .default_mode
                        .contains(ScreenMode::CURSOR_BLINKING)
                );
                assert_eq!(screen.default_cursor_colour, Colour::Basic(AnsiColour::Red));
            });
            assert_eq!(
                (
                    pane.base()
                        .default_cursor_style,
                    pane.base()
                        .default_mode,
                    pane.base()
                        .default_cursor_colour,
                ),
                base_cursor,
                "the base screen keeps its defaults while a mode is visible"
            );
        });
    }

    #[test]
    fn status_options_distinguish_floating_only_borders() {
        assert_eq!(PaneStatus::from_option(PANE_STATUS_TOP.into(), false), PaneStatus::Top);
        assert_eq!(PaneStatus::from_option(PANE_STATUS_BOTTOM.into(), false), PaneStatus::Bottom);
        assert_eq!(PaneStatus::from_option(PANE_STATUS_TOP_FLOATING.into(), false), PaneStatus::Off);
        assert_eq!(PaneStatus::from_option(PANE_STATUS_TOP_FLOATING.into(), true), PaneStatus::Top);
        assert_eq!(PaneStatus::from_option(PANE_STATUS_BOTTOM_FLOATING.into(), true), PaneStatus::Bottom);
    }
}
