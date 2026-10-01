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
                    .get(0, 1, 1);
                let column = self
                    .parser
                    .params
                    .get(1, 1, 1);
                if row != -1 && column != -1 {
                    writer.cursor_move(Some((column - 1) as u32), Some((row - 1) as u32), true);
                }
            }
            CsiCommand::Hpa => {
                let column = self
                    .parser
                    .params
                    .get(0, 1, 1);
                if column != -1 {
                    writer.cursor_move(Some((column - 1) as u32), None, true);
                }
            }
            CsiCommand::Vpa => {
                let row = self
                    .parser
                    .params
                    .get(0, 1, 1);
                if row != -1 {
                    writer.cursor_move(None, Some((row - 1) as u32), true);
                }
            }
            CsiCommand::ModSet => InputModes::new(self.parser).csi_dispatch_modset(writer),
            CsiCommand::ModOff => {
                if self
                    .parser
                    .params
                    .get(0, 0, 0)
                    == 4
                {
                    writer.mode_clear(ScreenMode::EXTENDED_KEY_MODES);
                    if self
                        .parser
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
                .get(0, 0, 0)
            {
                -1 => {}
                0 => ReplyDispatch::new(self.parser).reply(true, |reply| reply.bytes(b"\x1B[?1;2c")),
                _ => self
                    .parser
                    .log_unknown("input_csi_dispatch"),
            },
            CsiCommand::DaTwo => match self
                .parser
                .params
                .get(0, 0, 0)
            {
                -1 => {}
                0 => ReplyDispatch::new(self.parser).reply(true, |reply| reply.bytes(b"\x1B[>84;0;0c")),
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
                    .get(0, 1, 1);
                let grid = writer
                    .screen
                    .grid();
                let bottom = self
                    .parser
                    .params
                    .get(1, 1, grid.height as i32);
                if top != -1 && bottom != -1 {
                    writer.scroll_region((top - 1) as u32, (bottom - 1) as u32);
                }
            }
            CsiCommand::DsrPrivate => {
                if self
                    .parser
                    .params
                    .get(0, 0, 0)
                    == 996
                {
                    ReplyDispatch::new(self.parser).report_current_theme();
                }
            }
            CsiCommand::Query => {
                let mode = self
                    .parser
                    .params
                    .get(0, 0, 0);
                let state = match mode {
                    4 => decrqm_state(
                        writer
                            .screen
                            .mode
                            .contains(ScreenMode::INSERT),
                    ),
                    _ => 0,
                };
                if mode > 0 {
                    ReplyDispatch::new(self.parser).reply(true, |reply| write!(reply, "\x1B[{mode};{state}$y"));
                }
            }
            CsiCommand::QueryPrivate => {
                let mode = self
                    .parser
                    .params
                    .get(0, 0, 0);
                let state = InputModes::new(self.parser).private_mode_state(writer, mode);
                if mode > 0 {
                    ReplyDispatch::new(self.parser).reply(true, |reply| write!(reply, "\x1B[?{mode};{state}$y"));
                }
            }
            CsiCommand::Dsr => match self
                .parser
                .params
                .get(0, 0, 0)
            {
                -1 => {}
                5 => ReplyDispatch::new(self.parser).reply(true, |reply| reply.bytes(b"\x1B[0n")),
                6 => {
                    let row = writer
                        .screen
                        .cursor_y
                        + 1;
                    let column = writer
                        .screen
                        .cursor_x
                        + 1;
                    ReplyDispatch::new(self.parser).reply(true, |reply| write!(reply, "\x1B[{row};{column}R"));
                }
                _ => self
                    .parser
                    .log_unknown("input_csi_dispatch"),
            },
            CsiCommand::Ed => match self
                .parser
                .params
                .get(0, 0, 0)
            {
                -1 => {}
                0 => writer.clear_end_of_screen(background),
                1 => writer.clear_start_of_screen(background),
                2 => writer.clear_screen(background),
                3 => {
                    if self
                        .parser
                        .params
                        .get(1, 0, 0)
                        == 0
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
                .get(0, 0, 0)
            {
                -1 => {}
                0 => writer.clear_end_of_line(background),
                1 => writer.clear_start_of_line(background),
                2 => writer.clear_line(background),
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
                grid_default_cell,
            ),
            CsiCommand::Rm => InputModes::new(self.parser).csi_dispatch_rm(writer),
            CsiCommand::RmPrivate => InputModes::new(self.parser).csi_dispatch_rm_private(writer),
            CsiCommand::Sm => InputModes::new(self.parser).csi_dispatch_sm(writer),
            CsiCommand::SmPrivate => InputModes::new(self.parser).csi_dispatch_sm_private(writer),
            // XTSMGRAPHICS: tmux has no graphics to report on.
            CsiCommand::SmGraphics => {}
            CsiCommand::Tbc => match self
                .parser
                .params
                .get(0, 0, 0)
            {
                -1 => {}
                0 => {
                    let grid = writer
                        .screen
                        .grid();
                    if writer
                        .screen
                        .cursor_x
                        < grid.width
                    {
                        writer
                            .screen
                            .tab_stops
                            .clear(
                                writer
                                    .screen
                                    .cursor_x,
                            );
                    }
                }
                3 => writer
                    .screen
                    .tab_stops
                    .clear_all(),
                _ => self
                    .parser
                    .log_unknown("input_csi_dispatch"),
            },
            CsiCommand::Decscusr => {
                let style = self
                    .parser
                    .params
                    .get(0, 0, 0);
                if style != -1 {
                    let style = style as u32;
                    screen_set_cursor_style(
                        style,
                        &mut writer
                            .screen
                            .cursor_style,
                        &mut writer
                            .screen
                            .mode,
                    );
                    if style == 0 {
                        writer.mode_clear(ScreenMode::CURSOR_BLINKING_SET);
                    }
                }
            }
            CsiCommand::Xda => {
                if self
                    .parser
                    .params
                    .get(0, 0, 0)
                    == 0
                {
                    ReplyDispatch::new(self.parser).reply(true, |reply| {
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
        let screen = &mut *writer.screen;
        let grid = screen.grid();
        let last_column = grid.width - 1;
        let mut column = screen
            .cursor_x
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
                    .tab_stops
                    .contains(column)
            {
                column -= 1;
            }
        }
        screen.cursor_x = column;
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
        let screen = &mut *writer.screen;
        // A pane narrowed in the alternate screen keeps its old cursor column; C's
        // int remainder is then negative and nothing is repeated.
        let grid = screen.grid();
        let count = count.min(
            grid.width
                .saturating_sub(screen.cursor_x),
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
        let screen = &mut *writer.screen;
        let window = match self
            .parser
            .pane_key()
        {
            Some(pane) => self
                .parser
                .core()
                .with_registry(|registry| {
                    let pane = registry.pane(pane)?;
                    let key = pane.window_key()?;
                    let window = registry.window(key)?;
                    Some((key, window.xpixel, window.ypixel))
                }),
            None => None,
        };
        let grid = screen.grid();
        let width = grid.width;
        let height = grid.height;
        // Cells and pixels per cell both come from 16-bit terminal sizes, so
        // their products fit a u32.

        let mut index = 0;
        loop {
            let operation = self
                .parser
                .params
                .get(index, 0, -1);
            if operation == -1 {
                break;
            }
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
                            .get(index, 0, -1)
                            == -1
                        {
                            return;
                        }
                    }
                }
                14 if window.is_some() => {
                    let (_, xpixel, ypixel) = window.expect("window query has a window");
                    let (pixel_height, pixel_width) = (height * ypixel, width * xpixel);
                    ReplyDispatch::new(self.parser).reply(true, |reply| {
                        write!(reply, "\x1B[4;{pixel_height};{pixel_width}t");
                    });
                }
                15 if window.is_some() => {
                    let (_, xpixel, ypixel) = window.expect("window query has a window");
                    let (pixel_height, pixel_width) = (height * ypixel, width * xpixel);
                    ReplyDispatch::new(self.parser).reply(true, |reply| {
                        write!(reply, "\x1B[5;{pixel_height};{pixel_width}t");
                    });
                }
                16 if window.is_some() => {
                    let (_, xpixel, ypixel) = window.expect("window query has a window");
                    ReplyDispatch::new(self.parser).reply(true, |reply| {
                        write!(reply, "\x1B[6;{ypixel};{xpixel}t");
                    });
                }
                14..=16 => {}
                18 => ReplyDispatch::new(self.parser)
                    .reply(true, |reply| write!(reply, "\x1B[8;{height};{width}t")),
                19 => ReplyDispatch::new(self.parser)
                    .reply(true, |reply| write!(reply, "\x1B[9;{height};{width}t")),
                22 => {
                    index += 1;
                    match self
                        .parser
                        .params
                        .get(index, 0, -1)
                    {
                        -1 => return,
                        0 | 2 => screen.push_title(),
                        _ => {}
                    }
                }
                23 => {
                    index += 1;
                    match self
                        .parser
                        .params
                        .get(index, 0, -1)
                    {
                        -1 => return,
                        0 | 2 => {
                            screen.pop_title();
                            if let Some((window, _, _)) = window {
                                let title = screen
                                    .title
                                    .clone();
                                let pane = self
                                    .parser
                                    .pane_key()
                                    .expect("title stack pane is registered");
                                input_fire_pane_title_changed(
                                    self.parser
                                        .core(),
                                    pane,
                                    &title,
                                );
                                let actions = crate::app::server_actions::ServerActions::new(
                                    self.parser
                                        .core(),
                                );
                                actions.refresh_window(
                                    window,
                                    crate::app::server_client::ClientFlags::REDRAW_BORDERS,
                                );
                                actions.status_window(window);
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
