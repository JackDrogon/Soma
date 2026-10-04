use super::*;

/// CSI command execution over the parser's collected parameters and current cell.
pub(in crate::terminal::input) struct CsiDispatch<'a> {
    parser: &'a mut InputParser,
}

impl<'a> CsiDispatch<'a> {
    pub(in crate::terminal::input) fn new(parser: &'a mut InputParser) -> Self {
        Self {
            parser,
        }
    }

    pub(in crate::terminal::input) fn csi_dispatch(&mut self, writer: &mut ScreenWriter<'_>) {
        if self
            .parser
            .flags
            .contains(InputFlags::DISCARD)
        {
            return;
        }
        crate::log_debug!(
            "input_csi_dispatch: '{}' \"{}\" \"{}\"",
            self.parser
                .current_byte_for_log(),
            LogBytes(
                self.parser
                    .params
                    .intermediates()
            ),
            LogBytes(
                self.parser
                    .params
                    .bytes()
            ),
        );
        if !self
            .parser
            .params
            .split()
        {
            return;
        }
        let Some(command) = dispatch_lookup(
            &CSI_TABLE,
            self.parser
                .current_byte,
            self.parser
                .params
                .intermediates(),
        ) else {
            self.parser
                .log_unknown("input_csi_dispatch");
            return;
        };

        let background = self
            .parser
            .cell
            .cell
            .background;
        // Most sequences move or edit by the count in their first parameter.
        let count = self
            .parser
            .params
            .count();
        match command {
            CsiCommand::Cbt => self.backward_tab(writer),
            CsiCommand::Cub => {
                if let Some(count) = count {
                    writer.cursor_left(count);
                }
            }
            CsiCommand::Cud => {
                if let Some(count) = count {
                    writer.cursor_down(count);
                }
            }
            CsiCommand::Cuf => {
                if let Some(count) = count {
                    writer.cursor_right(count);
                }
            }
            CsiCommand::Cuu => {
                if let Some(count) = count {
                    writer.cursor_up(count);
                }
            }
            CsiCommand::Cnl => {
                if let Some(count) = count {
                    writer.carriage_return();
                    writer.cursor_down(count);
                }
            }
            CsiCommand::Cpl => {
                if let Some(count) = count {
                    writer.carriage_return();
                    writer.cursor_up(count);
                }
            }
            CsiCommand::Cup => {
                let row = self
                    .parser
                    .params
                    .get(0, 1, Some(1));
                let column = self
                    .parser
                    .params
                    .get(1, 1, Some(1));
                if let (Some(row), Some(column)) = (row, column) {
                    writer.cursor_move(Some(column - 1), Some(row - 1), true);
                }
            }
            CsiCommand::Hpa => {
                if let Some(column) = self
                    .parser
                    .params
                    .get(0, 1, Some(1))
                {
                    writer.cursor_move(Some(column - 1), None, true);
                }
            }
            CsiCommand::Vpa => {
                if let Some(row) = self
                    .parser
                    .params
                    .get(0, 1, Some(1))
                {
                    writer.cursor_move(None, Some(row - 1), true);
                }
            }
            CsiCommand::ModSet => InputModes::new(self.parser).csi_dispatch_modset(writer),
            CsiCommand::ModOff => {
                if self
                    .parser
                    .params
                    .get(0, 0, Some(0))
                    == Some(4)
                {
                    writer.mode_clear(ScreenMode::EXTENDED_KEY_MODES);
                    if writer
                        .core()
                        .options(OptionOwner::Global)
                        .number(b"extended-keys")
                        == 2
                    {
                        writer.mode_set(ScreenMode::EXTENDED_KEYS);
                    }
                }
            }
            CsiCommand::Winops => self.csi_dispatch_winops(writer),
            CsiCommand::Da => match self
                .parser
                .params
                .get(0, 0, Some(0))
            {
                None => {}
                Some(0) => ReplyDispatch::new(writer.core(), self.parser)
                    .reply(true, |reply| reply.bytes(b"\x1B[?1;2c")),
                _ => self
                    .parser
                    .log_unknown("input_csi_dispatch"),
            },
            CsiCommand::DaTwo => match self
                .parser
                .params
                .get(0, 0, Some(0))
            {
                None => {}
                Some(0) => ReplyDispatch::new(writer.core(), self.parser)
                    .reply(true, |reply| reply.bytes(b"\x1B[>84;0;0c")),
                _ => self
                    .parser
                    .log_unknown("input_csi_dispatch"),
            },
            CsiCommand::Ech => {
                if let Some(count) = count {
                    writer.clear_character(count, background);
                }
            }
            CsiCommand::Dch => {
                if let Some(count) = count {
                    writer.delete_character(count, background);
                }
            }
            CsiCommand::Ich => {
                if let Some(count) = count {
                    writer.insert_character(count, background);
                }
            }
            CsiCommand::Dl => {
                if let Some(count) = count {
                    writer.delete_line(count, background);
                }
            }
            CsiCommand::Il => {
                if let Some(count) = count {
                    writer.insert_line(count, background);
                }
            }
            CsiCommand::Su => {
                if let Some(count) = count {
                    writer.scroll_up(count, background);
                }
            }
            CsiCommand::Sd => {
                if let Some(count) = count {
                    writer.scroll_down(count, background);
                }
            }
            CsiCommand::Decstbm => {
                let top = self
                    .parser
                    .params
                    .get(0, 1, Some(1));
                let grid = writer
                    .screen()
                    .grid();
                let bottom = self
                    .parser
                    .params
                    .get(1, 1, Some(grid.height()));
                if let (Some(top), Some(bottom)) = (top, bottom) {
                    writer.scroll_region(top - 1, bottom - 1);
                }
            }
            CsiCommand::DsrPrivate => {
                if self
                    .parser
                    .params
                    .get(0, 0, Some(0))
                    == Some(996)
                {
                    ReplyDispatch::new(writer.core(), self.parser).report_current_theme(writer);
                }
            }
            query @ (CsiCommand::Query | CsiCommand::QueryPrivate) => {
                if let Some(mode) = self
                    .parser
                    .params
                    .get(0, 0, Some(0))
                    .filter(|&mode| mode > 0)
                {
                    let private = matches!(query, CsiCommand::QueryPrivate);
                    let state = if private {
                        InputModes::new(self.parser).private_mode_state(writer, DecMode::from(mode))
                    } else if mode == 4 {
                        ModeState::from(
                            writer
                                .screen()
                                .mode()
                                .contains(ScreenMode::INSERT),
                        )
                    } else {
                        ModeState::Unknown
                    };
                    let prefix = if private { "?" } else { "" };
                    ReplyDispatch::new(writer.core(), self.parser)
                        .reply(true, |reply| write!(reply, "\x1B[{prefix}{mode};{}$y", state as u8));
                }
            }
            CsiCommand::Dsr => match self
                .parser
                .params
                .get(0, 0, Some(0))
            {
                None => {}
                Some(5) => {
                    ReplyDispatch::new(writer.core(), self.parser).reply(true, |reply| reply.bytes(b"\x1B[0n"))
                }
                Some(6) => {
                    let cursor = writer
                        .screen()
                        .cursor();
                    let row = cursor.y + 1;
                    let column = cursor.x + 1;
                    ReplyDispatch::new(writer.core(), self.parser)
                        .reply(true, |reply| write!(reply, "\x1B[{row};{column}R"));
                }
                _ => self
                    .parser
                    .log_unknown("input_csi_dispatch"),
            },
            CsiCommand::Ed => match self
                .parser
                .params
                .get(0, 0, Some(0))
            {
                None => {}
                Some(0) => writer.clear_end_of_screen(background),
                Some(1) => writer.clear_start_of_screen(background),
                Some(2) => writer.clear_screen(background),
                Some(3) => {
                    if self
                        .parser
                        .params
                        .get(1, 0, Some(0))
                        == Some(0)
                    {
                        writer.clear_history();
                    }
                }
                _ => self
                    .parser
                    .log_unknown("input_csi_dispatch"),
            },
            CsiCommand::El => match self
                .parser
                .params
                .get(0, 0, Some(0))
            {
                None => {}
                Some(0) => writer.clear_end_of_line(background),
                Some(1) => writer.clear_start_of_line(background),
                Some(2) => writer.clear_line(background),
                _ => self
                    .parser
                    .log_unknown("input_csi_dispatch"),
            },
            CsiCommand::Rep => self.repeat(writer),
            CsiCommand::Rcp => self
                .parser
                .restore_state(writer),
            CsiCommand::Scp => self
                .parser
                .save_state(writer),
            CsiCommand::Sgr => super::super::sgr::apply_sgr(
                &mut self
                    .parser
                    .cell
                    .cell,
                self.parser
                    .params
                    .as_slice(),
                GRID_DEFAULT_CELL,
            ),
            CsiCommand::Rm => InputModes::new(self.parser).set_ansi_modes(writer, false),
            CsiCommand::RmPrivate => InputModes::new(self.parser).set_private_modes(writer, false),
            CsiCommand::Sm => InputModes::new(self.parser).set_ansi_modes(writer, true),
            CsiCommand::SmPrivate => InputModes::new(self.parser).set_private_modes(writer, true),
            // XTSMGRAPHICS: tmux has no graphics to report on.
            CsiCommand::SmGraphics => {}
            CsiCommand::Tbc => match self
                .parser
                .params
                .get(0, 0, Some(0))
            {
                None => {}
                Some(0) => {
                    let screen = writer.screen_mut();
                    let column = screen.cursor_x();
                    screen
                        .tab_stops_mut()
                        .clear(column);
                }
                Some(3) => writer
                    .screen_mut()
                    .tab_stops_mut()
                    .clear_all(),
                _ => self
                    .parser
                    .log_unknown("input_csi_dispatch"),
            },
            CsiCommand::Decscusr => {
                if let Some(style) = self
                    .parser
                    .params
                    .get(0, 0, Some(0))
                {
                    let screen = writer.screen_mut();
                    let mut cursor_style = screen.cursor_style();
                    let mut mode = screen.mode();
                    screen_set_cursor_style(style, &mut cursor_style, &mut mode);
                    screen.set_cursor_style(cursor_style);
                    if mode.contains(ScreenMode::CURSOR_BLINKING) {
                        screen.insert_mode(ScreenMode::CURSOR_BLINKING);
                    } else {
                        screen.remove_mode(ScreenMode::CURSOR_BLINKING);
                    }
                    if style == 0 {
                        writer.mode_clear(ScreenMode::CURSOR_BLINKING_SET);
                    }
                }
            }
            CsiCommand::Xda => {
                if self
                    .parser
                    .params
                    .get(0, 0, Some(0))
                    == Some(0)
                {
                    ReplyDispatch::new(writer.core(), self.parser).reply(true, |reply| {
                        reply.bytes(b"\x1BP>|tmux ");
                        reply.bytes(getversion());
                        reply.bytes(b"\x1B\\");
                    });
                }
            }
        }
        self.parser
            .flags
            .remove(InputFlags::LAST);
    }

    /// CBT: back to the previous tab stop, `count` times.
    pub(in crate::terminal::input) fn backward_tab(&mut self, writer: &mut ScreenWriter<'_>) {
        let screen = writer.screen_mut();
        let grid = screen.grid();
        let last_column = grid.width() - 1;
        let mut column = screen
            .cursor_x()
            .min(last_column);
        let Some(count) = self
            .parser
            .params
            .count()
        else {
            return;
        };
        for _ in 0..count {
            if column == 0 {
                break;
            }
            column -= 1;
            while column > 0
                && !screen
                    .tab_stops()
                    .contains(column)
            {
                column -= 1;
            }
        }
        screen.set_cursor_x(column);
    }

    /// REP: prints the last printed character again, no further than the
    /// right edge.
    pub(in crate::terminal::input) fn repeat(&mut self, writer: &mut ScreenWriter<'_>) {
        let Some(count) = self
            .parser
            .params
            .count()
        else {
            return;
        };
        let screen = writer.screen();
        // A pane narrowed in the alternate screen keeps its old cursor column; C's
        // int remainder is then negative and nothing is repeated.
        let grid = screen.grid();
        let count = count.min(
            grid.width()
                .saturating_sub(screen.cursor_x()),
        );
        if !self
            .parser
            .flags
            .contains(InputFlags::LAST)
        {
            return;
        }
        let line_drawing = self
            .parser
            .cell
            .line_drawing();
        self.parser
            .cell
            .cell
            .attributes
            .set(CellAttributes::CHARSET, line_drawing);
        let last = self
            .parser
            .text
            .last();
        self.parser
            .cell
            .cell
            .character
            .copy_from(&last);
        for _ in 0..count {
            writer.collect_add(
                &self
                    .parser
                    .cell
                    .cell,
            );
        }
    }

    /// XTWINOPS: each operation in the list, skipping the arguments of those
    /// tmux ignores. A missing argument ends the list.
    pub(in crate::terminal::input) fn csi_dispatch_winops(&mut self, writer: &mut ScreenWriter<'_>) {
        let core = writer.core();
        let window = match self
            .parser
            .pane_key()
        {
            Some(pane) => core.with_registry(|registry| {
                let pane = registry.pane(pane)?;
                let key = pane.window_key()?;
                let window = registry.window(key)?;
                Some((key, window.pixels()))
            }),
            None => None,
        };
        let grid = writer
            .screen()
            .grid();
        let width = grid.width();
        let height = grid.height();
        // Cells and pixels per cell both come from 16-bit terminal sizes, so
        // their products fit a u32.

        let mut index = 0;
        while let Some(operation) = self
            .parser
            .params
            .get(index, 0, None)
        {
            match operation {
                1 | 2 | 5 | 6 | 7 | 11 | 13 | 20 | 21 | 24 => {}
                3 | 4 | 8 | 9 | 10 => {
                    // Moves and resizes take two arguments, maximizing one.
                    let arguments = if matches!(operation, 9 | 10) { 1 } else { 2 };
                    for _ in 0..arguments {
                        index += 1;
                        if self
                            .parser
                            .params
                            .get(index, 0, None)
                            .is_none()
                        {
                            return;
                        }
                    }
                }
                14 if window.is_some() => {
                    let (_, pixels) = window.expect("window query has a window");
                    let (pixel_height, pixel_width) = (height * pixels.height, width * pixels.width);
                    ReplyDispatch::new(core, self.parser).reply(true, |reply| {
                        write!(reply, "\x1B[4;{pixel_height};{pixel_width}t");
                    });
                }
                15 if window.is_some() => {
                    let (_, pixels) = window.expect("window query has a window");
                    let (pixel_height, pixel_width) = (height * pixels.height, width * pixels.width);
                    ReplyDispatch::new(core, self.parser).reply(true, |reply| {
                        write!(reply, "\x1B[5;{pixel_height};{pixel_width}t");
                    });
                }
                16 if window.is_some() => {
                    let (_, pixels) = window.expect("window query has a window");
                    let (xpixel, ypixel) = (pixels.width, pixels.height);
                    ReplyDispatch::new(core, self.parser).reply(true, |reply| {
                        write!(reply, "\x1B[6;{ypixel};{xpixel}t");
                    });
                }
                14..=16 => {}
                18 => ReplyDispatch::new(core, self.parser)
                    .reply(true, |reply| write!(reply, "\x1B[8;{height};{width}t")),
                19 => ReplyDispatch::new(core, self.parser)
                    .reply(true, |reply| write!(reply, "\x1B[9;{height};{width}t")),
                22 => {
                    index += 1;
                    match self
                        .parser
                        .params
                        .get(index, 0, None)
                    {
                        None => return,
                        Some(0 | 2) => writer
                            .screen_mut()
                            .push_title(),
                        _ => {}
                    }
                }
                23 => {
                    index += 1;
                    match self
                        .parser
                        .params
                        .get(index, 0, None)
                    {
                        None => return,
                        Some(0 | 2) => {
                            writer
                                .screen_mut()
                                .pop_title();
                            if let Some((window, _)) = window {
                                let title = writer
                                    .screen()
                                    .title()
                                    .to_vec();
                                let pane = self
                                    .parser
                                    .pane_key()
                                    .expect("title stack pane is registered");
                                writer.released(|| {
                                    input_fire_pane_title_changed(core, pane, &title);
                                    let actions = crate::app::server_actions::ServerActions::new(core);
                                    actions.refresh_window(
                                        window,
                                        crate::app::server_client::ClientFlags::REDRAW_BORDERS,
                                    );
                                    actions.status_window(window);
                                });
                            }
                        }
                        _ => {}
                    }
                }
                _ => self
                    .parser
                    .log_unknown("input_csi_dispatch_winops"),
            }
            index += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    mod parameters {
        use crate::geometry::Point;
        use crate::terminal::input::test_support::ReplyFixture;

        /// Given a moved cursor, when CUP receives missing, zero, large or colon fields, then tmux's defaults apply.
        #[test]
        fn cursor_parameters_keep_defaults_limits_and_invalid_fields() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            for (sequence, point) in [
                (
                    b"\x1b[H".as_slice(),
                    Point {
                        x: 0,
                        y: 0,
                    },
                ),
                (
                    b"\x1b[0;0H",
                    Point {
                        x: 0,
                        y: 0,
                    },
                ),
                (
                    b"\x1b[;7H",
                    Point {
                        x: 6,
                        y: 0,
                    },
                ),
                (
                    b"\x1b[2147483647;2147483647H",
                    Point {
                        x: 79,
                        y: 23,
                    },
                ),
                (
                    b"\x1b[2147483648;1H",
                    Point {
                        x: 8,
                        y: 3,
                    },
                ),
                (
                    b"\x1b[1:2;1H",
                    Point {
                        x: 8,
                        y: 3,
                    },
                ),
                (
                    b"\x1b[1;2:3H",
                    Point {
                        x: 8,
                        y: 3,
                    },
                ),
                (
                    b"\x1b[0G",
                    Point {
                        x: 0,
                        y: 3,
                    },
                ),
                (
                    b"\x1b[0d",
                    Point {
                        x: 8,
                        y: 0,
                    },
                ),
                (
                    b"\x1b[0C",
                    Point {
                        x: 9,
                        y: 3,
                    },
                ),
                (
                    b"\x1b[1:2C",
                    Point {
                        x: 8,
                        y: 3,
                    },
                ),
            ] {
                fixture.parse(b"\x1b[4;9H");
                // When
                fixture.parse(sequence);
                // Then
                assert_eq!(
                    fixture
                        .screen
                        .cursor(),
                    point,
                    "{sequence:?}"
                );
            }
            fixture.free();
        }

        /// Given a scroll region, when bounds are missing, zero or invalid, then defaults reset and invalid fields do not.
        #[test]
        fn scroll_region_parameters_keep_defaults_and_reject_sub_parameters() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            for (sequence, region) in [
                (b"\x1b[r".as_slice(), (0, 23)),
                (b"\x1b[0;r", (0, 23)),
                (b"\x1b[3;0r", (2, 9)),
                (b"\x1b[3;2147483647r", (2, 23)),
                (b"\x1b[3:4;10r", (2, 9)),
                (b"\x1b[3;4:5r", (2, 9)),
            ] {
                fixture.parse(b"\x1b[3;10r");
                // When
                fixture.parse(sequence);
                // Then
                assert_eq!(
                    fixture
                        .screen
                        .scroll_region(),
                    region,
                    "{sequence:?}"
                );
            }
            fixture.free();
        }

        /// Given window and device queries, when an argument is invalid or missing, then only complete queries reply.
        #[test]
        fn query_parameters_keep_reply_bytes_and_stop_at_missing_arguments() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            for (sequence, reply) in [
                (b"\x1b[c".as_slice(), b"\x1b[?1;2c".as_slice()),
                (b"\x1b[0c", b"\x1b[?1;2c"),
                (b"\x1b[1:2c", b""),
                (b"\x1b[>c", b"\x1b[>84;0;0c"),
                (b"\x1b[6n", b"\x1b[1;1R"),
                (b"\x1b[5:6n", b""),
                (b"\x1b[18t", b"\x1b[8;24;80t"),
                (b"\x1b[3;;18t", b""),
                (b"\x1b[3;0;0;18t", b"\x1b[8;24;80t"),
                (b"\x1b[22;0;18t", b"\x1b[8;24;80t"),
                (b"\x1b[23;2;18t", b"\x1b[8;24;80t"),
                (b"\x1b[22;1:2;18t", b""),
            ] {
                // When
                fixture.parse(sequence);
                // Then
                assert_eq!(fixture.replies(), reply, "{sequence:?}");
            }
            fixture.free();
        }
    }
}
