use super::input_parser::Suspend;
use crate::emulator::input::InputParser;
use crate::emulator::input_borrow::InputBorrow;
use crate::emulator::screen::{CursorStyle, ScreenMode};
use crate::emulator::screen_write::ScreenWriter;
use crate::kernel::option_choices::{CursorStyleChoice, ExtendedKeys};

/// DEC mode numbers are decoded once; aliases share their screen operation.
pub(in crate::emulator::input) enum DecMode {
    Flag(ScreenMode),
    Columns132,
    Origin,
    CursorBlinking,
    AlternateScreen {
        save_cursor: bool,
    },
    Mouse(ScreenMode),
    MouseHighlight,
    Sync,
    ThemeUpdates,
    Unknown,
}

impl From<u32> for DecMode {
    fn from(number: u32) -> Self {
        match number {
            1 => Self::Flag(ScreenMode::CURSOR_KEYS),
            3 => Self::Columns132,
            6 => Self::Origin,
            7 => Self::Flag(ScreenMode::WRAP),
            12 => Self::CursorBlinking,
            25 => Self::Flag(ScreenMode::CURSOR),
            47 | 1047 | 1049 => Self::AlternateScreen {
                save_cursor: number == 1049,
            },
            1000 => Self::Mouse(ScreenMode::MOUSE_STANDARD),
            1001 => Self::MouseHighlight,
            1002 => Self::Mouse(ScreenMode::MOUSE_BUTTON),
            1003 => Self::Mouse(ScreenMode::MOUSE_ALL),
            1004 => Self::Flag(ScreenMode::FOCUS_EVENTS),
            1005 => Self::Flag(ScreenMode::MOUSE_UTF8),
            1006 => Self::Flag(ScreenMode::MOUSE_SGR),
            2004 => Self::Flag(ScreenMode::BRACKET_PASTE),
            2026 => Self::Sync,
            2031 => Self::ThemeUpdates,
            _ => Self::Unknown,
        }
    }
}

/// DECRQM wire states; this implementation has no permanently set mode.
pub(in crate::emulator::input) enum ModeState {
    Unknown = 0,
    Set = 1,
    Reset = 2,
    PermanentlyReset = 4,
}

impl From<bool> for ModeState {
    fn from(set: bool) -> Self {
        if set { Self::Set } else { Self::Reset }
    }
}

/// ANSI and DEC mode operations on the screen; the screen remains the flag owner.
pub(in crate::emulator::input) struct InputModes<'a> {
    input: InputBorrow<'a>,
    parser: &'a mut InputParser,
}

impl<'a> InputModes<'a> {
    /// Borrows parser mode parameters for synchronous updates on the parser's started writer.
    pub(in crate::emulator::input) fn new(input: InputBorrow<'a>, parser: &'a mut InputParser) -> Self {
        Self {
            input,
            parser,
        }
    }

    /// CSI > 4 ; Pv m: the extended key mode, if `extended-keys` allows one.
    pub(in crate::emulator::input) fn csi_dispatch_modset(&mut self, writer: &mut ScreenWriter<'_>) {
        if self
            .parser
            .params()
            .get(0, 0, Some(0))
            != Some(4)
        {
            return;
        }
        let requested = self
            .parser
            .params()
            .get(1, 0, Some(0));
        let extended_keys = self
            .input
            .emulator()
            .settings()
            .extended_keys;
        if extended_keys == ExtendedKeys::Off {
            return;
        }
        writer.mode_clear(ScreenMode::EXTENDED_KEY_MODES);
        if requested == Some(2) {
            writer.mode_set(ScreenMode::EXTENDED_KEYS_2);
        } else if requested == Some(1) || extended_keys == ExtendedKeys::Always {
            writer.mode_set(ScreenMode::EXTENDED_KEYS);
        }
    }

    /// The DECRQM answer for a decoded private mode.
    pub(in crate::emulator::input) fn private_mode_state(
        &mut self,
        writer: &mut ScreenWriter<'_>,
        mode: DecMode,
    ) -> ModeState {
        let screen = writer.screen();
        let flag = match mode {
            DecMode::Flag(flag) | DecMode::Mouse(flag) => flag,
            DecMode::Columns132 => return ModeState::PermanentlyReset,
            DecMode::Origin => ScreenMode::ORIGIN,
            DecMode::CursorBlinking => return self.cursor_blinking_state(writer),
            DecMode::AlternateScreen {
                ..
            } => {
                return ModeState::from(
                    screen
                        .saved_grid()
                        .is_some(),
                );
            }
            DecMode::Sync => ScreenMode::SYNC,
            DecMode::ThemeUpdates => ScreenMode::THEME_UPDATES,
            DecMode::MouseHighlight | DecMode::Unknown => return ModeState::Unknown,
        };
        ModeState::from(
            screen
                .mode()
                .contains(flag),
        )
    }

    /// DECRQM for mode 12: the screen's own blinking once an application chose
    /// a cursor, otherwise what the `cursor-style` option says.
    fn cursor_blinking_state(&mut self, writer: &mut ScreenWriter<'_>) -> ModeState {
        let screen = writer.screen();
        if screen.cursor_style() != CursorStyle::Default
            || screen
                .mode()
                .contains(ScreenMode::CURSOR_BLINKING_SET)
        {
            return ModeState::from(
                screen
                    .mode()
                    .contains(ScreenMode::CURSOR_BLINKING),
            );
        }
        let style = self
            .input
            .pane_settings(
                self.parser
                    .pane_key(),
            )
            .cursor_style;
        // The blinking block, underline and bar styles.
        ModeState::from(matches!(
            style,
            CursorStyleChoice::BlinkingBlock
                | CursorStyleChoice::BlinkingUnderline
                | CursorStyleChoice::BlinkingBar
        ))
    }

    /// SM/RM share their mode list; mode 34 reverses cursor visibility.
    pub(in crate::emulator::input) fn set_ansi_modes(&mut self, writer: &mut ScreenWriter<'_>, enabled: bool) {
        let count = self
            .parser
            .params()
            .as_slice()
            .len();
        let function = if enabled {
            "input_csi_dispatch_sm"
        } else {
            "input_csi_dispatch_rm"
        };
        for index in 0..count {
            match self
                .parser
                .params()
                .get(index, 0, None)
            {
                None => {}
                Some(4) => Self::set_mode(writer, ScreenMode::INSERT, enabled),
                Some(34) => Self::set_mode(writer, ScreenMode::CURSOR_VERY_VISIBLE, !enabled),
                _ => self
                    .parser
                    .log_unknown(function),
            }
        }
    }

    /// DECSET/DECRST use the same decoded operations, including reset-only mouse highlighting.
    /// Port of `input_csi_dispatch_sm_private()` and `input_csi_dispatch_rm_private()`;
    /// operations remain in parameter order, with writer release around reentrant theme lookup.
    pub(in crate::emulator::input) fn set_private_modes(
        &mut self,
        writer: &mut ScreenWriter<'_>,
        enabled: bool,
        start: usize,
    ) -> Option<Suspend> {
        // Step 1: fix the parameter count and diagnostic identity before applying mode effects.
        let count = self
            .parser
            .params()
            .as_slice()
            .len();
        let function = if enabled {
            "input_csi_dispatch_sm_private"
        } else {
            "input_csi_dispatch_rm_private"
        };
        // Step 2: decode each mode in order; later parameters observe earlier screen changes.
        for index in start..count {
            let Some(number) = self
                .parser
                .params()
                .get(index, 0, None)
            else {
                continue;
            };
            match DecMode::from(number) {
                DecMode::Flag(flag) => Self::set_mode(writer, flag, enabled),
                DecMode::Columns132 => {
                    writer.cursor_move(Some(0), Some(0), true);
                    writer.clear_screen(
                        self.parser
                            .cell()
                            .cell
                            .background,
                    );
                }
                DecMode::Origin => {
                    Self::set_mode(writer, ScreenMode::ORIGIN, enabled);
                    writer.cursor_move(Some(0), Some(0), true);
                }
                DecMode::CursorBlinking => {
                    Self::set_mode(writer, ScreenMode::CURSOR_BLINKING, enabled);
                    writer.mode_set(ScreenMode::CURSOR_BLINKING_SET);
                }
                // Enabling a mouse mode replaces the others; resetting any clears all.
                DecMode::Mouse(flag) => {
                    writer.mode_clear(ScreenMode::ALL_MOUSE_MODES);
                    if enabled {
                        writer.mode_set(flag);
                    }
                }
                DecMode::MouseHighlight if !enabled => writer.mode_clear(ScreenMode::ALL_MOUSE_MODES),
                DecMode::AlternateScreen {
                    save_cursor,
                } => {
                    let suspend = self.alternate_screen(writer, save_cursor, enabled, index + 1);
                    if suspend.is_some() {
                        return suspend;
                    }
                }
                DecMode::Sync => {
                    if enabled {
                        writer.start_sync(
                            self.parser
                                .pane_key(),
                        );
                    } else {
                        writer.end_sync();
                    }
                }
                DecMode::ThemeUpdates => self.set_theme_updates(writer, enabled),
                DecMode::MouseHighlight | DecMode::Unknown => self
                    .parser
                    .log_unknown(function),
            }
        }
        None
    }

    /// Publishes a pane-screen switch before retaining the exact mode continuation for layout repair.
    fn alternate_screen(
        &mut self,
        writer: &mut ScreenWriter<'_>,
        save_cursor: bool,
        on: bool,
        next: usize,
    ) -> Option<Suspend> {
        let cell = &mut self
            .parser
            .cell_mut()
            .cell;
        let needs_repair = if on {
            writer.alternate_on(cell, save_cursor)
        } else {
            writer.alternate_off(Some(cell), save_cursor)
        };
        if !needs_repair {
            return None;
        }
        self.parser
            .set_pending_modes(Some((next, on)));
        Some(Suspend::AlternateScreen {
            on,
        })
    }

    /// Updates mode 2031 and its pane baseline, clearing the pending change after theme sampling.
    /// Port of the theme cases in `input_csi_dispatch_sm_private()`/`input_csi_dispatch_rm_private()`.
    ///
    /// # Panics
    /// Panics if an enabled pane parser no longer has registered pane state.
    fn set_theme_updates(&mut self, writer: &mut ScreenWriter<'_>, enabled: bool) {
        // Step 1: change the screen mode even when this parser has no pane.
        Self::set_mode(writer, ScreenMode::THEME_UPDATES, enabled);
        let Some(key) = self
            .parser
            .pane_key()
        else {
            return;
        };
        let input = self.input;
        if !enabled {
            input
                .writer()
                .screens()
                .take_theme_changed(
                    key,
                    input
                        .writer()
                        .pane()
                        .expect("pane facts were supplied")
                        .id,
                );
            return;
        }
        // Step 2: release the writer before theme lookup, then commit the baseline and clear its dirty bit.
        let theme = writer.released(|| {
            input
                .presentation()
                .theme(key)
        });
        input
            .presentation()
            .set_pane_last_theme(key, theme);
        let screens = input
            .writer()
            .screens();
        screens
            .take_theme_changed(
                key,
                input
                    .writer()
                    .pane()
                    .expect("pane facts were supplied")
                    .id,
            )
            .expect("theme pane is registered");
    }

    /// Applies a decoded mode toggle through the writer so screen and output state change together.
    fn set_mode(writer: &mut ScreenWriter<'_>, flag: ScreenMode, enabled: bool) {
        if enabled {
            writer.mode_set(flag);
        } else {
            writer.mode_clear(flag);
        }
    }
}

#[cfg(test)]
mod tests {
    mod reports {
        use crate::config::options::OptionDef;
        use crate::emulator::test_support::input::ReplyFixture;

        /// Given ANSI and private modes, when set, reset and queried, then DECRQM keeps its wire state values.
        #[test]
        fn mode_reports_keep_set_reset_permanent_and_unknown_wire_values() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            for private in [false, true] {
                let prefix = if private { "?" } else { "" };
                let modes = if private {
                    &[1, 6, 7, 12, 25, 47, 1047, 1049, 1000, 1002, 1003, 1004, 1005, 1006, 2004, 2026, 2031][..]
                } else {
                    &[4][..]
                };
                for mode in modes {
                    for (operation, state) in [('h', 1), ('l', 2)] {
                        // When
                        fixture.parse(format!("\x1b[{prefix}{mode}{operation}\x1b[{prefix}{mode}$p").as_bytes());
                        // Then
                        // A detached screen has no pane synchronization lifecycle.
                        let state = if *mode == 2026 { 2 } else { state };
                        assert_eq!(
                            fixture.replies(),
                            format!("\x1b[{prefix}{mode};{state}$y").as_bytes(),
                            "{prefix}{mode}{operation}"
                        );
                    }
                }
            }
            // When / Then
            for (sequence, reply) in [
                (b"\x1b[?3$p".as_slice(), b"\x1b[?3;4$y".as_slice()),
                (b"\x1b[?1001$p", b"\x1b[?1001;0$y"),
                (b"\x1b[?2147483647$p", b"\x1b[?2147483647;0$y"),
                (b"\x1b[34$p", b"\x1b[34;0$y"),
                (b"\x1b[?$p", b""),
                (b"\x1b[?0$p", b""),
                (b"\x1b[?1:2$p", b""),
            ] {
                fixture.parse(sequence);
                assert_eq!(fixture.replies(), reply, "{sequence:?}");
            }
            fixture.free();
        }

        /// Given a cursor-style option, when no application override exists, then mode 12 follows the option.
        #[test]
        fn blinking_report_uses_option_until_application_overrides_it() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            let definition = OptionDef::find(b"cursor-style").unwrap();
            let globals = fixture
                .core()
                .mux_borrow()
                .globals();
            globals
                .global_window_options()
                .borrow_mut()
                .set_default(definition, None);
            for (style, state) in [(1, 1), (2, 2), (3, 1), (4, 2), (5, 1), (6, 2)] {
                let globals = fixture
                    .core()
                    .mux_borrow()
                    .globals();
                globals
                    .global_window_options()
                    .borrow_mut()
                    .set_number(b"cursor-style", style);
                crate::emulator::test_support::input::refresh_settings(fixture.core());
                // When
                fixture.parse(b"\x1b[?12$p");
                // Then
                assert_eq!(fixture.replies(), format!("\x1b[?12;{state}$y").as_bytes(), "style {style}");
            }
            fixture.parse(b"\x1b[?12h\x1b[?12$p");
            assert_eq!(fixture.replies(), b"\x1b[?12;1$y", "application override");
            fixture.free();
        }
    }
}
