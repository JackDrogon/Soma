use super::*;

/// ESC commands over the parser's current and saved character state.
pub(in crate::terminal::input) struct EscDispatch<'a> {
    parser: &'a mut InputParser,
}

impl<'a> EscDispatch<'a> {
    pub(in crate::terminal::input) fn new(parser: &'a mut InputParser) -> Self {
        Self {
            parser,
        }
    }

    pub(in crate::terminal::input) fn esc_dispatch(&mut self, writer: &mut ScreenWriter<'_>) {
        if self
            .parser
            .flags
            .contains(InputFlags::DISCARD)
        {
            return;
        }
        crate::log_debug!(
            "input_esc_dispatch: '{}', {}",
            self.parser
                .current_byte_for_log(),
            LogBytes(
                self.parser
                    .params
                    .intermediates()
            ),
        );
        let Some(command) = dispatch_lookup(
            &ESC_TABLE,
            self.parser
                .current_byte,
            self.parser
                .params
                .intermediates(),
        ) else {
            self.parser
                .log_unknown("input_esc_dispatch");
            return;
        };
        let background = self
            .parser
            .cell
            .cell
            .background;
        match command {
            EscCommand::Ris => {
                self.parser
                    .with_palette(|palette| {
                        if let Some(palette) = palette {
                            palette.reset();
                        }
                    });
                self.parser
                    .reset_cell();
                let extended_keys = self
                    .parser
                    .core()
                    .options(OptionOwner::Global)
                    .number(b"extended-keys")
                    == 2;
                writer.reset(extended_keys);
                writer.full_redraw();
            }
            EscCommand::Ind => writer.linefeed(false, background),
            EscCommand::Nel => {
                writer.carriage_return();
                writer.linefeed(false, background);
            }
            EscCommand::Hts => {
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
                        .set(
                            writer
                                .screen
                                .cursor_x,
                        );
                }
            }
            EscCommand::Ri => writer.reverse_index(background),
            EscCommand::Deckpam => writer.mode_set(ScreenMode::KEYPAD),
            EscCommand::Deckpnm => writer.mode_clear(ScreenMode::KEYPAD),
            EscCommand::Decsc => self
                .parser
                .save_state(writer),
            EscCommand::Decrc => self
                .parser
                .restore_state(writer),
            EscCommand::Decaln => writer.alignment_test(),
            EscCommand::Scsg0On => {
                self.parser
                    .cell
                    .g0_line_drawing = true
            }
            EscCommand::Scsg0Off => {
                self.parser
                    .cell
                    .g0_line_drawing = false
            }
            EscCommand::Scsg1On => {
                self.parser
                    .cell
                    .g1_line_drawing = true
            }
            EscCommand::Scsg1Off => {
                self.parser
                    .cell
                    .g1_line_drawing = false
            }
            EscCommand::St => {}
        }
        self.parser
            .flags
            .remove(InputFlags::LAST);
    }
}
