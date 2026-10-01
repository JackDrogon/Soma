use super::*;

/// C0 control bytes over the parser's character-set state and target screen.
pub(in crate::terminal::input) struct C0Dispatch<'a> {
    parser: &'a mut InputParser,
}

impl<'a> C0Dispatch<'a> {
    pub(in crate::terminal::input) fn new(parser: &'a mut InputParser) -> Self {
        Self {
            parser,
        }
    }

    pub(in crate::terminal::input) fn c0_dispatch(&mut self, writer: &mut ScreenWriter<'_>) {
        self.parser
            .text
            .stop_utf8(
                &mut self
                    .parser
                    .cell
                    .cell,
                writer,
            );
        crate::log_debug!(
            "input_c0_dispatch: '{}'",
            self.parser
                .current_byte_for_log()
        );
        match self
            .parser
            .current_byte
        {
            // NUL
            0x00 => {}
            // BEL
            0x07 => {
                if let Some(key) = self
                    .parser
                    .pane_key()
                {
                    let payload = NotificationData::for_pane_key(
                        self.parser
                            .core(),
                        key,
                    );
                    self.parser
                        .core()
                        .events()
                        .fire(Notification::PaneBell(payload));
                    let window = self
                        .parser
                        .core()
                        .with_registry(|registry| {
                            registry
                                .pane(key)
                                .expect("bell pane is registered")
                                .window_key()
                                .expect("bell pane has a window")
                        });
                    crate::mux::alerts::Alerts::new(
                        self.parser
                            .core(),
                    )
                    .queue(window, crate::mux::alerts::AlertFlags::BELL);
                }
            }
            // BS
            0x08 => writer.backspace(),
            // HT
            0x09 => input_horizontal_tab(writer),
            // LF, VT, FF
            0x0a..=0x0c => {
                writer.linefeed(
                    false,
                    self.parser
                        .cell
                        .cell
                        .background,
                );
                if writer
                    .screen
                    .mode
                    .contains(ScreenMode::CRLF)
                {
                    writer.carriage_return();
                }
            }
            // CR
            0x0d => writer.carriage_return(),
            // SO
            0x0e => {
                self.parser
                    .cell
                    .shifted_out = true
            }
            // SI
            0x0f => {
                self.parser
                    .cell
                    .shifted_out = false
            }
            _ => self
                .parser
                .log_unknown("input_c0_dispatch"),
        }
        self.parser
            .flags
            .remove(InputFlags::LAST);
    }
}

/// Moves to the next tab stop. Over blank cells that all look alike, the
/// run becomes one tab cell instead, so it is copied as a tab.
fn input_horizontal_tab(writer: &mut ScreenWriter<'_>) {
    let screen = &mut *writer.screen;
    let last_column = screen
        .grid()
        .width
        - 1;
    let start = screen.cursor_x;
    if start >= last_column {
        return;
    }
    let line = screen.cursor_y
        + screen
            .grid()
            .history_size;
    let (column, has_content, mut cell) = {
        let grid = screen.grid();
        let first = grid.cell(start, line);
        let mut column = start;
        let mut has_content = false;
        loop {
            if !has_content {
                let cell = grid.cell(column, line);
                has_content = cell
                    .character
                    .len()
                    != 1
                    || cell
                        .character
                        .first_byte()
                        != b' '
                    || !cell.looks_like(&first);
            }
            column += 1;
            if screen
                .tab_stops
                .contains(column)
                || column >= last_column
            {
                break;
            }
        }
        (column, has_content, first)
    };

    // tmux compares against the size of a cell's character bytes.
    let width = column - start;
    if has_content || width as usize > Utf8Char::CAPACITY {
        screen.cursor_x = column;
    } else {
        cell.set_tab(width);
        writer.collect_add(&cell);
    }
}
