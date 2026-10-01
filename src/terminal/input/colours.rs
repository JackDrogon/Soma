use super::*;

/// Palette and default-colour operations, borrowing the parser's reply destination.
pub(in crate::terminal::input) struct ColourRequests<'a> {
    parser: &'a mut InputParser,
}

impl<'a> ColourRequests<'a> {
    pub(in crate::terminal::input) fn new(parser: &'a mut InputParser) -> Self {
        Self {
            parser,
        }
    }

    /// Answers a colour query for OSC `osc` (4 with palette `index`, 10, 11 or
    /// 12) in the terminator the query used. `colour` is tmux's integer colour;
    /// one without an RGB value gets no answer.
    pub(in crate::terminal::input) fn osc_colour_reply(
        &mut self,
        add: bool,
        osc: u32,
        index: i32,
        colour: i32,
        end: InputTerminator,
    ) {
        let Some((red, green, blue)) = Colour::try_from(colour)
            .ok()
            .and_then(Colour::to_rgb)
        else {
            return;
        };
        ReplyDispatch::new(self.parser).reply(add, |reply| {
            write!(reply, "\x1B]{osc};");
            // Only OSC 4 names which palette entry it is answering about.
            if osc == 4 {
                write!(reply, "{index};");
            }
            write!(reply, "rgb:{red:02x}{red:02x}/{green:02x}{green:02x}/{blue:02x}{blue:02x}");
            reply.bytes(end.terminator());
        });
    }

    /// OSC 4: sets or queries palette entries. A query the palette cannot
    /// answer is passed to the outer terminal.
    pub(in crate::terminal::input) fn osc_4(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        let list = parse_osc_4(payload);
        let mut redraw = false;
        for &(index, spec) in &list.items {
            if spec == b"?" {
                let colour = self
                    .parser
                    .with_palette(|palette| {
                        palette
                            .and_then(|palette| palette.get(Colour::Palette(index)))
                            .map_or(-1, i32::from)
                    });
                if colour == -1 {
                    ReplyDispatch::new(self.parser)
                        .add_request(InputRequestKind::INPUT_REQUEST_PALETTE, index.into());
                } else {
                    let end = self
                        .parser
                        .input_end;
                    self.osc_colour_reply(true, 4, index.into(), colour, end);
                }
            } else if let Ok(colour) = Colour::parse_x11(spec)
                && self
                    .parser
                    .with_palette(|palette| palette.is_some_and(|palette| palette.set(index, Some(colour))))
            {
                redraw = true;
            }
        }
        if list.malformed {
            crate::log_debug!("bad OSC 4: {}", LogBytes(payload));
        }
        if redraw {
            writer.full_redraw();
        }
    }

    /// OSC 10: sets or queries the pane's default foreground.
    pub(in crate::terminal::input) fn osc_10(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        if payload == b"?" {
            let Some(pane_key) = self
                .parser
                .pane_key()
            else {
                return;
            };
            let mut colour = window_pane_get_fg_control_client(
                self.parser
                    .core(),
                pane_key,
            );
            if colour == -1 {
                let defaults = TtyPaneStyle::new(
                    self.parser
                        .core(),
                    pane_key,
                )
                .colours()
                .0;
                colour = if defaults
                    .foreground
                    .is_default_or_terminal()
                {
                    window_pane_get_fg(
                        self.parser
                            .core(),
                        pane_key,
                    )
                } else {
                    defaults
                        .foreground
                        .into()
                };
            }
            let end = self
                .parser
                .input_end;
            self.osc_colour_reply(true, 10, 0, colour, end);
            return;
        }
        let Ok(colour) = Colour::parse_x11(payload) else {
            crate::log_debug!("bad OSC 10: {}", LogBytes(payload));
            return;
        };
        self.set_default_colour(writer, |palette| palette.foreground = colour, PaneFlags::STYLECHANGED);
    }

    /// OSC 110: resets the pane's default foreground.
    pub(in crate::terminal::input) fn osc_110(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        if payload.is_empty() {
            self.set_default_colour(
                writer,
                |palette| palette.foreground = Colour::Default,
                PaneFlags::STYLECHANGED,
            );
        }
    }

    /// OSC 11: sets or queries the pane's default background.
    pub(in crate::terminal::input) fn osc_11(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        if payload == b"?" {
            let Some(pane) = self
                .parser
                .pane_key()
            else {
                return;
            };
            let colour = window_pane_get_bg(
                self.parser
                    .core(),
                pane,
            );
            let end = self
                .parser
                .input_end;
            self.osc_colour_reply(true, 11, 0, colour, end);
            return;
        }
        let Ok(colour) = Colour::parse_x11(payload) else {
            crate::log_debug!("bad OSC 11: {}", LogBytes(payload));
            return;
        };
        self.set_default_colour(
            writer,
            |palette| palette.background = colour,
            PaneFlags::STYLECHANGED | PaneFlags::THEMECHANGED,
        );
    }

    /// OSC 111: resets the pane's default background.
    pub(in crate::terminal::input) fn osc_111(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        if payload.is_empty() {
            self.set_default_colour(
                writer,
                |palette| palette.background = Colour::Default,
                PaneFlags::STYLECHANGED | PaneFlags::THEMECHANGED,
            );
        }
    }

    /// Changes a default colour in the palette, marks the pane with
    /// `pane_flags` and redraws. Nothing happens without a palette.
    pub(in crate::terminal::input) fn set_default_colour(
        &mut self,
        writer: &mut ScreenWriter<'_>,
        change: impl FnOnce(&mut ColourPalette),
        pane_flags: PaneFlags,
    ) {
        let changed = self
            .parser
            .with_palette(|palette| {
                let Some(palette) = palette else { return false };
                change(palette);
                true
            });
        if !changed {
            return;
        }
        if let Some(pane) = self
            .parser
            .pane_key()
        {
            self.parser
                .core()
                .with_registry_mut(|registry| {
                    if let Some(pane) = registry.pane_mut(pane) {
                        pane.flags
                            .insert(pane_flags);
                    }
                });
        }
        writer.full_redraw();
    }

    /// OSC 12: sets or queries the cursor colour.
    pub(in crate::terminal::input) fn osc_12(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        let screen = &mut *writer.screen;
        if payload == b"?" {
            if self
                .parser
                .pane_key()
                .is_some()
            {
                let mut colour = screen.cursor_colour;
                if colour == Colour::Unset {
                    colour = screen.default_cursor_colour;
                }
                let end = self
                    .parser
                    .input_end;
                self.osc_colour_reply(true, 12, 0, colour.into(), end);
            }
            return;
        }
        let Ok(colour) = Colour::parse_x11(payload) else {
            crate::log_debug!("bad OSC 12: {}", LogBytes(payload));
            return;
        };
        screen.set_cursor_colour(colour);
    }

    /// OSC 104: resets the palette entries listed, or all of them.
    pub(in crate::terminal::input) fn osc_104(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        if payload.is_empty() {
            self.parser
                .with_palette(|palette| {
                    if let Some(palette) = palette {
                        palette.reset();
                    }
                });
            writer.full_redraw();
            return;
        }
        let list = parse_osc_104(payload);
        let redraw = self
            .parser
            .with_palette(|palette| {
                let Some(palette) = palette else { return false };
                let mut redraw = false;
                for &index in &list.items {
                    redraw |= palette.set(index, None);
                }
                redraw
            });
        if list.malformed {
            crate::log_debug!("bad OSC 104: {}", LogBytes(payload));
        }
        if redraw {
            writer.full_redraw();
        }
    }
}

/// Items read from an OSC 4 or 104 list, up to the first malformed one.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::terminal::input) struct PaletteList<Item> {
    pub(in crate::terminal::input) items: Vec<Item>,
    pub(in crate::terminal::input) malformed: bool,
}

/// `strtol(bytes, &end, 10)` as the OSC 4 and 104 lists use it: the number
/// as a palette index, none when it is negative or past 255 (overflow
/// included), and the bytes after it. Without digits `strtol` consumes
/// nothing, giving 0 and all of `bytes`.
pub(in crate::terminal::input) fn parse_palette_index(bytes: &[u8]) -> (Option<u8>, &[u8]) {
    let start = bytes
        .iter()
        .position(|&byte| !is_c_space(byte))
        .unwrap_or(bytes.len());
    let signed = &bytes[start..];
    let (negative, unsigned) = match signed.first() {
        Some(b'-') => (true, &signed[1..]),
        Some(b'+') => (false, &signed[1..]),
        _ => (false, signed),
    };
    let digits = unsigned
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digits == 0 {
        return (Some(0), bytes);
    }
    // Saturating keeps an overflowing number out of range, as strtol's
    // clamp to LONG_MAX does.
    let magnitude = unsigned[..digits]
        .iter()
        .fold(0u32, |value, &digit| {
            value
                .saturating_mul(10)
                .saturating_add(u32::from(digit - b'0'))
        });
    let index = if negative && magnitude != 0 {
        None
    } else {
        u8::try_from(magnitude).ok()
    };
    (index, &unsigned[digits..])
}

/// The `index;spec` pairs of an OSC 4 payload; a spec is `?` for a query or
/// a colour. The list stops at an index that is missing its `;` or out of
/// range.
pub(in crate::terminal::input) fn parse_osc_4(payload: &[u8]) -> PaletteList<(u8, &[u8])> {
    let mut items = Vec::new();
    let mut rest = payload;
    while !rest.is_empty() {
        let (index, after_index) = parse_palette_index(rest);
        let (Some(index), Some(after_separator)) = (index, after_index.strip_prefix(b";")) else {
            return PaletteList {
                items,
                malformed: true,
            };
        };
        let (spec, next) = match after_separator
            .iter()
            .position(|&byte| byte == b';')
        {
            Some(end) => (&after_separator[..end], &after_separator[end + 1..]),
            None => (after_separator, &after_separator[after_separator.len()..]),
        };
        items.push((index, spec));
        rest = next;
    }
    PaletteList {
        items,
        malformed: false,
    }
}

/// OSC 112: resets the cursor colour.
pub(in crate::terminal::input) fn reset_cursor_colour(writer: &mut ScreenWriter<'_>, payload: &[u8]) {
    if payload.is_empty() {
        writer
            .screen
            .set_cursor_colour(Colour::Unset);
    }
}

/// The palette indexes of an OSC 104 list (`index[;index...]`), stopping at
/// one out of range or followed by anything but `;`.
pub(in crate::terminal::input) fn parse_osc_104(payload: &[u8]) -> PaletteList<u8> {
    let mut items = Vec::new();
    let mut rest = payload;
    while !rest.is_empty() {
        let (index, after_index) = parse_palette_index(rest);
        let terminated = matches!(after_index.first(), None | Some(b';'));
        let Some(index) = index.filter(|_| terminated) else {
            return PaletteList {
                items,
                malformed: true,
            };
        };
        items.push(index);
        rest = after_index
            .strip_prefix(b";")
            .unwrap_or(after_index);
    }
    PaletteList {
        items,
        malformed: false,
    }
}
