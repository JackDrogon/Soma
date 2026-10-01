#![allow(unsafe_code)]

use super::*;

/// ANSI and DEC mode operations on the screen; the screen remains the flag owner.
pub(in crate::terminal::input) struct InputModes<'a> {
    parser: &'a mut InputParser,
}

impl<'a> InputModes<'a> {
    pub(in crate::terminal::input) fn new(parser: &'a mut InputParser) -> Self {
        Self {
            parser,
        }
    }

    /// CSI > 4 ; Pv m: the extended key mode, if `extended-keys` allows one.
    pub(in crate::terminal::input) fn csi_dispatch_modset(&mut self, writer: &mut ScreenWriter<'_>) {
        if self
            .parser
            .params
            .get(0, 0, 0)
            != 4
        {
            return;
        }
        let requested = self
            .parser
            .params
            .get(1, 0, 0);
        let extended_keys = self
            .parser
            .core()
            .options(OptionOwner::Global)
            .number(b"extended-keys");
        if extended_keys == 0 {
            return;
        }
        writer.mode_clear(ScreenMode::EXTENDED_KEY_MODES);
        if requested == 2 {
            writer.mode_set(ScreenMode::EXTENDED_KEYS_2);
        } else if requested == 1 || extended_keys == 2 {
            writer.mode_set(ScreenMode::EXTENDED_KEYS);
        }
    }

    /// The DECRQM answer for private mode `mode`; 4 is permanently reset and 0
    /// an unknown mode.
    pub(in crate::terminal::input) fn private_mode_state(
        &mut self,
        writer: &mut ScreenWriter<'_>,
        mode: i32,
    ) -> i32 {
        let screen = &mut *writer.screen;
        let flag = match mode {
            1 => ScreenMode::CURSOR_KEYS,
            3 => return 4,
            6 => ScreenMode::ORIGIN,
            7 => ScreenMode::WRAP,
            12 => return self.cursor_blinking_state(writer),
            25 => ScreenMode::CURSOR,
            47 | 1047 | 1049 => {
                return decrqm_state(
                    screen
                        .saved_grid
                        .is_some(),
                );
            }
            1000 => ScreenMode::MOUSE_STANDARD,
            1002 => ScreenMode::MOUSE_BUTTON,
            1003 => ScreenMode::MOUSE_ALL,
            1004 => ScreenMode::FOCUS_EVENTS,
            1005 => ScreenMode::MOUSE_UTF8,
            1006 => ScreenMode::MOUSE_SGR,
            2004 => ScreenMode::BRACKET_PASTE,
            2026 => ScreenMode::SYNC,
            2031 => ScreenMode::THEME_UPDATES,
            _ => return 0,
        };
        decrqm_state(
            screen
                .mode
                .contains(flag),
        )
    }

    /// DECRQM for mode 12: the screen's own blinking once an application chose
    /// a cursor, otherwise what the `cursor-style` option says.
    pub(in crate::terminal::input) fn cursor_blinking_state(&mut self, writer: &mut ScreenWriter<'_>) -> i32 {
        let screen = &mut *writer.screen;
        if screen.cursor_style != CursorStyle::Default
            || screen
                .mode
                .contains(ScreenMode::CURSOR_BLINKING_SET)
        {
            return decrqm_state(
                screen
                    .mode
                    .contains(ScreenMode::CURSOR_BLINKING),
            );
        }
        let style = self
            .parser
            .option_number(b"cursor-style");
        // The blinking block, underline and bar styles.
        decrqm_state(matches!(style, 1 | 3 | 5))
    }

    /// RM: resets each ANSI mode listed.
    pub(in crate::terminal::input) fn csi_dispatch_rm(&mut self, writer: &mut ScreenWriter<'_>) {
        for index in 0..self
            .parser
            .params
            .as_slice()
            .len()
        {
            match self
                .parser
                .params
                .get(index, 0, -1)
            {
                -1 => {}
                4 => writer.mode_clear(ScreenMode::INSERT),
                34 => writer.mode_set(ScreenMode::CURSOR_VERY_VISIBLE),
                _ => self
                    .parser
                    .log_unknown("input_csi_dispatch_rm"),
            }
        }
    }

    /// DECRST: resets each private mode listed.
    pub(in crate::terminal::input) fn csi_dispatch_rm_private(&mut self, writer: &mut ScreenWriter<'_>) {
        for index in 0..self
            .parser
            .params
            .as_slice()
            .len()
        {
            match self
                .parser
                .params
                .get(index, 0, -1)
            {
                -1 => {}
                1 => writer.mode_clear(ScreenMode::CURSOR_KEYS),
                3 => {
                    writer.cursor_move(Some(0), Some(0), true);
                    writer.clear_screen(
                        self.parser
                            .cell
                            .cell
                            .background,
                    );
                }
                6 => {
                    writer.mode_clear(ScreenMode::ORIGIN);
                    writer.cursor_move(Some(0), Some(0), true);
                }
                7 => writer.mode_clear(ScreenMode::WRAP),
                12 => {
                    writer.mode_clear(ScreenMode::CURSOR_BLINKING);
                    writer.mode_set(ScreenMode::CURSOR_BLINKING_SET);
                }
                25 => writer.mode_clear(ScreenMode::CURSOR),
                1000..=1003 => writer.mode_clear(ScreenMode::ALL_MOUSE_MODES),
                1004 => writer.mode_clear(ScreenMode::FOCUS_EVENTS),
                1005 => writer.mode_clear(ScreenMode::MOUSE_UTF8),
                1006 => writer.mode_clear(ScreenMode::MOUSE_SGR),
                mode @ (47 | 1047 | 1049) => {
                    let cell = &mut self
                        .parser
                        .cell
                        .cell;
                    writer.alternate_off(Some(cell), mode == 1049);
                }
                2004 => writer.mode_clear(ScreenMode::BRACKET_PASTE),
                2026 => writer.end_sync(),
                2031 => {
                    writer.mode_clear(ScreenMode::THEME_UPDATES);
                    if let Some(pane) = self
                        .parser
                        .pane_key()
                    {
                        self.parser
                            .core()
                            .with_registry_mut(|registry| {
                                if let Some(pane) = registry.pane_mut(pane) {
                                    pane.flags
                                        .remove(PaneFlags::THEMECHANGED);
                                }
                            });
                    }
                }
                _ => self
                    .parser
                    .log_unknown("input_csi_dispatch_rm_private"),
            }
        }
    }

    /// SM: sets each ANSI mode listed.
    pub(in crate::terminal::input) fn csi_dispatch_sm(&mut self, writer: &mut ScreenWriter<'_>) {
        for index in 0..self
            .parser
            .params
            .as_slice()
            .len()
        {
            match self
                .parser
                .params
                .get(index, 0, -1)
            {
                -1 => {}
                4 => writer.mode_set(ScreenMode::INSERT),
                34 => writer.mode_clear(ScreenMode::CURSOR_VERY_VISIBLE),
                _ => self
                    .parser
                    .log_unknown("input_csi_dispatch_sm"),
            }
        }
    }

    /// DECSET: sets each private mode listed.
    pub(in crate::terminal::input) fn csi_dispatch_sm_private(&mut self, writer: &mut ScreenWriter<'_>) {
        for index in 0..self
            .parser
            .params
            .as_slice()
            .len()
        {
            match self
                .parser
                .params
                .get(index, 0, -1)
            {
                -1 => {}
                1 => writer.mode_set(ScreenMode::CURSOR_KEYS),
                3 => {
                    writer.cursor_move(Some(0), Some(0), true);
                    writer.clear_screen(
                        self.parser
                            .cell
                            .cell
                            .background,
                    );
                }
                6 => {
                    writer.mode_set(ScreenMode::ORIGIN);
                    writer.cursor_move(Some(0), Some(0), true);
                }
                7 => writer.mode_set(ScreenMode::WRAP),
                12 => {
                    writer.mode_set(ScreenMode::CURSOR_BLINKING);
                    writer.mode_set(ScreenMode::CURSOR_BLINKING_SET);
                }
                25 => writer.mode_set(ScreenMode::CURSOR),
                // Each mouse mode replaces the others.
                1000 => {
                    writer.mode_clear(ScreenMode::ALL_MOUSE_MODES);
                    writer.mode_set(ScreenMode::MOUSE_STANDARD);
                }
                1002 => {
                    writer.mode_clear(ScreenMode::ALL_MOUSE_MODES);
                    writer.mode_set(ScreenMode::MOUSE_BUTTON);
                }
                1003 => {
                    writer.mode_clear(ScreenMode::ALL_MOUSE_MODES);
                    writer.mode_set(ScreenMode::MOUSE_ALL);
                }
                1004 => writer.mode_set(ScreenMode::FOCUS_EVENTS),
                1005 => writer.mode_set(ScreenMode::MOUSE_UTF8),
                1006 => writer.mode_set(ScreenMode::MOUSE_SGR),
                mode @ (47 | 1047 | 1049) => {
                    let cell = &self
                        .parser
                        .cell
                        .cell;
                    writer.alternate_on(cell, mode == 1049);
                }
                2004 => writer.mode_set(ScreenMode::BRACKET_PASTE),
                2031 => {
                    writer.mode_set(ScreenMode::THEME_UPDATES);
                    let pane = self
                        .parser
                        .pane();
                    if !pane.is_null() {
                        // SAFETY: the parser resolves a live pane; the legacy theme query borrows it
                        // only for the query, before the short state update below.
                        unsafe {
                            let theme_pane = &*pane;
                            let theme = window_pane_get_theme(
                                self.parser
                                    .core(),
                                Some(theme_pane.model_key()),
                            );
                            let pane = &mut *pane;
                            pane.last_theme = theme;
                            pane.flags
                                .remove(PaneFlags::THEMECHANGED);
                        }
                    }
                }
                2026 => screen_write_start_sync(
                    self.parser
                        .core(),
                    self.parser
                        .pane_key(),
                ),
                _ => self
                    .parser
                    .log_unknown("input_csi_dispatch_sm_private"),
            }
        }
    }
}

/// The DECRQM answer: 1 for a mode that is set, 2 for one that is reset.
#[inline]
pub(in crate::terminal::input) fn decrqm_state(set: bool) -> i32 {
    if set { 1 } else { 2 }
}
