use super::*;

/// DCS cursor-style requests and terminal passthrough.
pub(in crate::terminal::input) struct DcsDispatch<'a> {
    parser: &'a mut InputParser,
}

impl<'a> DcsDispatch<'a> {
    pub(in crate::terminal::input) fn new(parser: &'a mut InputParser) -> Self {
        Self {
            parser,
        }
    }

    /// DECRQSS: only the cursor style (`$q q`) is answered; anything else is
    /// reported as invalid.
    pub(in crate::terminal::input) fn handle_decrqss(&mut self, writer: &mut ScreenWriter<'_>) {
        let request = self
            .parser
            .string_buffer
            .as_bytes();
        if request.len() < 3 || request[1] != b' ' || request[2] != b'q' {
            ReplyDispatch::new(writer.core(), self.parser).reply(true, |reply| reply.bytes(b"\x1BP0$r\x1B\\"));
            return;
        }

        // The DECSCUSR number: the screen's style if an application set one,
        // otherwise the `cursor-style` option.
        let screen = writer.screen();
        let blinking = screen
            .mode()
            .contains(ScreenMode::CURSOR_BLINKING);
        let style = match screen.cursor_style() {
            CursorStyle::Block => {
                if blinking {
                    1
                } else {
                    2
                }
            }
            CursorStyle::Underline => {
                if blinking {
                    3
                } else {
                    4
                }
            }
            CursorStyle::Bar => {
                if blinking {
                    5
                } else {
                    6
                }
            }
            CursorStyle::Default => {
                // C keeps the option number in an int (low 32 bits).
                let option = self
                    .parser
                    .option_number(writer.core(), b"cursor-style") as i32;
                if (0..=6).contains(&option) { option } else { 0 }
            }
        };
        let mode = screen
            .mode()
            .bits();
        // C's `%#x` prints zero without the prefix.
        let mode_prefix = if mode == 0 { "" } else { "0x" };
        crate::log_debug!(
            "input_handle_decrqss: DECRQSS cursor -> Ps={style} (cstyle={} mode={mode_prefix}{mode:x})",
            screen.cursor_style() as i32,
        );
        ReplyDispatch::new(writer.core(), self.parser)
            .reply(true, |reply| write!(reply, "\x1BP1$r q{style} q\x1B\\"));
    }

    /// The end of a DCS string: DECRQSS, or passthrough to the outer terminal
    /// when `allow-passthrough` permits.
    pub(in crate::terminal::input) fn dcs_dispatch(&mut self, writer: &mut ScreenWriter<'_>) {
        if self
            .parser
            .flags
            .contains(InputFlags::DISCARD)
        {
            crate::log_debug!(
                "input_dcs_dispatch: {} bytes (discard)",
                self.parser
                    .string_buffer
                    .len()
            );
            return;
        }
        if self
            .parser
            .params
            .intermediates()
            == b"$"
            && self
                .parser
                .string_buffer
                .as_bytes()
                .first()
                == Some(&b'q')
        {
            self.handle_decrqss(writer);
            return;
        }
        let allow_passthrough = self
            .parser
            .option_number(writer.core(), b"allow-passthrough");
        if allow_passthrough == 0 {
            return;
        }
        let payload = self
            .parser
            .string_buffer
            .as_bytes();
        crate::log_debug!("input_dcs_dispatch: \"{}\"", LogBytes(c_string_bytes(payload)));
        if let Some(passthrough) = payload.strip_prefix(b"tmux;") {
            // C narrows the passthrough length to u32 before sending it to the terminals.
            let length = passthrough.len() as u32 as usize;
            writer.raw_string(&passthrough[..length], allow_passthrough == 2);
        }
    }
}
