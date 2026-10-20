use super::reply_dispatch::ReplyDispatch;
use super::{InputParser, InputRequestKind};
use crate::emulator::input_borrow::InputBorrow;
use crate::emulator::screen_write::ScreenWriter;
use crate::kernel::colour::{Colour, ColourPalette};
use crate::platform::log::LogBytes;
use crate::platform::x11_colour::X11ColourExt;
use crate::text::is_c_space;

/// Palette and default-colour operations, borrowing the parser's reply destination.
pub(in crate::emulator::input) struct ColourRequests<'a> {
    input: InputBorrow<'a>,
    parser: &'a mut InputParser,
}

impl<'a> ColourRequests<'a> {
    /// Borrows parser reply state for one synchronous colour operation on its started writer.
    pub(in crate::emulator::input) fn new(input: InputBorrow<'a>, parser: &'a mut InputParser) -> Self {
        Self {
            input,
            parser,
        }
    }

    /// OSC 4: sets or queries palette entries. A query the palette cannot
    /// answer is passed to the outer terminal.
    pub(in crate::emulator::input) fn osc_4(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        let list = parse_osc_4(payload);
        let mut redraw = false;
        for &(index, spec) in &list.items {
            if spec == b"?" {
                let colour = self
                    .parser
                    .with_palette(self.input, |palette| {
                        palette.and_then(|palette| palette.get(Colour::Palette(index)))
                    });
                if let Some(colour) = colour {
                    let end = self
                        .parser
                        .input_end();
                    ReplyDispatch::new(self.input, self.parser).osc_colour_reply(
                        true,
                        4,
                        Some(i32::from(index)),
                        colour,
                        end,
                    );
                } else {
                    let input = self.input;
                    writer.released(|| {
                        ReplyDispatch::new(input, self.parser)
                            .add_request(InputRequestKind::INPUT_REQUEST_PALETTE, index.into());
                    });
                }
            } else if let Ok(colour) = Colour::parse_x11(spec)
                && self
                    .parser
                    .with_palette(self.input, |palette| {
                        palette.is_some_and(|palette| palette.set(index, Some(colour)))
                    })
            {
                redraw = true;
            }
        }
        if list.malformed {
            crate::log_debug!("bad OSC 4: {}", LogBytes::new(payload));
        }
        if redraw {
            writer.full_redraw();
        }
    }

    /// OSC 10: sets or queries the pane's default foreground.
    pub(in crate::emulator::input) fn osc_10(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        if payload == b"?" {
            let Some(pane_key) = self
                .parser
                .pane_key()
            else {
                return;
            };
            let input = self.input;
            let colour = writer.released(|| {
                // Pane metadata still exposes the user-visible numeric colour encoding.
                let control = Colour::try_from(
                    input
                        .presentation()
                        .control_foreground(pane_key),
                )
                .ok();
                if let Some(colour) = control.filter(|&colour| colour != Colour::Unset) {
                    return Some(colour);
                }
                let defaults = input
                    .presentation()
                    .default_cell(pane_key);
                if defaults
                    .foreground
                    .is_default_or_terminal()
                {
                    Colour::try_from(
                        input
                            .presentation()
                            .foreground(pane_key),
                    )
                    .ok()
                } else {
                    Some(defaults.foreground)
                }
            });
            let end = self
                .parser
                .input_end();
            if let Some(colour) = colour {
                ReplyDispatch::new(input, self.parser).osc_colour_reply(true, 10, None, colour, end);
            }
            return;
        }
        let Ok(colour) = Colour::parse_x11(payload) else {
            crate::log_debug!("bad OSC 10: {}", LogBytes::new(payload));
            return;
        };
        self.set_default_colour(writer, |palette| palette.set_foreground(colour), false);
    }

    /// OSC 110: resets the pane's default foreground.
    pub(in crate::emulator::input) fn osc_110(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        if payload.is_empty() {
            self.set_default_colour(writer, |palette| palette.set_foreground(Colour::Default), false);
        }
    }

    /// OSC 11: sets or queries the pane's default background.
    pub(in crate::emulator::input) fn osc_11(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        if payload == b"?" {
            let Some(pane) = self
                .parser
                .pane_key()
            else {
                return;
            };
            let input = self.input;
            let colour = writer.released(|| {
                Colour::try_from(
                    input
                        .presentation()
                        .background(pane),
                )
                .ok()
            });
            let end = self
                .parser
                .input_end();
            if let Some(colour) = colour {
                ReplyDispatch::new(input, self.parser).osc_colour_reply(true, 11, None, colour, end);
            }
            return;
        }
        let Ok(colour) = Colour::parse_x11(payload) else {
            crate::log_debug!("bad OSC 11: {}", LogBytes::new(payload));
            return;
        };
        self.set_default_colour(writer, |palette| palette.set_background(colour), true);
    }

    /// OSC 111: resets the pane's default background.
    pub(in crate::emulator::input) fn osc_111(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        if payload.is_empty() {
            self.set_default_colour(writer, |palette| palette.set_background(Colour::Default), true);
        }
    }

    /// Changes a default colour in the palette, marks style (and optionally theme)
    /// changed and redraws. Nothing happens without a palette.
    pub(in crate::emulator::input) fn set_default_colour(
        &mut self,
        writer: &mut ScreenWriter<'_>,
        change: impl FnOnce(&mut ColourPalette),
        theme_changed: bool,
    ) {
        let changed = self
            .parser
            .with_palette(self.input, |palette| {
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
            self.input
                .writer()
                .screens()
                .mark_style_changed(pane, theme_changed);
        }
        writer.full_redraw();
    }

    /// OSC 12: sets or queries the cursor colour.
    pub(in crate::emulator::input) fn osc_12(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        let screen = writer.screen_mut();
        if payload == b"?" {
            if self
                .parser
                .pane_key()
                .is_some()
            {
                let mut colour = screen.cursor_colour();
                if colour == Colour::Unset {
                    colour = screen.default_cursor_colour();
                }
                let end = self
                    .parser
                    .input_end();
                ReplyDispatch::new(self.input, self.parser).osc_colour_reply(true, 12, None, colour, end);
            }
            return;
        }
        let Ok(colour) = Colour::parse_x11(payload) else {
            crate::log_debug!("bad OSC 12: {}", LogBytes::new(payload));
            return;
        };
        screen.set_cursor_colour(colour);
    }

    /// OSC 104: resets the palette entries listed, or all of them.
    pub(in crate::emulator::input) fn osc_104(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        if payload.is_empty() {
            self.parser
                .with_palette(self.input, |palette| {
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
            .with_palette(self.input, |palette| {
                let Some(palette) = palette else { return false };
                let mut redraw = false;
                for &index in &list.items {
                    redraw |= palette.set(index, None);
                }
                redraw
            });
        if list.malformed {
            crate::log_debug!("bad OSC 104: {}", LogBytes::new(payload));
        }
        if redraw {
            writer.full_redraw();
        }
    }
}

/// Items read from an OSC 4 or 104 list, up to the first malformed one.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::emulator::input) struct PaletteList<Item> {
    pub items: Vec<Item>,
    pub malformed: bool,
}

/// `strtol(bytes, &end, 10)` as the OSC 4 and 104 lists use it: the number
/// as a palette index, none when it is negative or past 255 (overflow
/// included), and the bytes after it. Without digits `strtol` consumes
/// nothing, giving 0 and all of `bytes`.
pub(in crate::emulator::input) fn parse_palette_index(bytes: &[u8]) -> (Option<u8>, &[u8]) {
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
pub(in crate::emulator::input) fn parse_osc_4(payload: &[u8]) -> PaletteList<(u8, &[u8])> {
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
pub(in crate::emulator::input) fn reset_cursor_colour(writer: &mut ScreenWriter<'_>, payload: &[u8]) {
    if payload.is_empty() {
        writer
            .screen_mut()
            .set_cursor_colour(Colour::Unset);
    }
}

/// The palette indexes of an OSC 104 list (`index[;index...]`), stopping at
/// one out of range or followed by anything but `;`.
pub(in crate::emulator::input) fn parse_osc_104(payload: &[u8]) -> PaletteList<u8> {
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

#[cfg(test)]
mod tests {
    mod frozen_corpus {
        use super::super::{parse_osc_4, parse_osc_104, parse_palette_index};
        use crate::emulator::test_support::input::{CorpusDigest, each_concatenation, each_string};

        /// Given palette indexes, when parsed, then values and consumed lengths match C `strtol`.
        #[test]
        fn palette_index_keeps_frozen_strtol_results() {
            // Given: no conversion, signs, C whitespace, range limits and overflow.
            let cases: &[(&[u8], Option<u8>, usize)] = &[
                (b"", Some(0), 0),
                (b" ", Some(0), 0),
                (b"+", Some(0), 0),
                (b"-", Some(0), 0),
                (b"x", Some(0), 0),
                (b";", Some(0), 0),
                (b"0", Some(0), 1),
                (b"-0", Some(0), 2),
                (b"+5;", Some(5), 2),
                (b" 2x", Some(2), 2),
                (b"\t\x0b5;", Some(5), 3),
                (b"255", Some(255), 3),
                (b"256", None, 3),
                (b"-1", None, 2),
                (b"-256", None, 4),
                (b"0000000000000000000000000255", Some(255), 28),
                (b"99999999999999999999999", None, 23),
                (b"-99999999999999999999999", None, 24),
                (b"4294967297", None, 10),
                (b"\xa05", Some(0), 0),
                (b" \x0c\r\n+7;", Some(7), 6),
            ];
            for &(bytes, expected, consumed) in cases {
                // When / Then
                let (index, rest) = parse_palette_index(bytes);
                assert_eq!((index, bytes.len() - rest.len()), (expected, consumed), "{bytes:?}");
            }

            let mut digest = CorpusDigest::new();
            let mut record = |bytes: &[u8]| {
                let (index, rest) = parse_palette_index(bytes);
                digest.record((index, bytes.len() - rest.len()));
            };
            each_string(b" \t\x0b+-01259;x", 5, &mut record);
            for bytes in [
                &b"255"[..],
                b"256",
                b"-0",
                b"-256",
                b"0000000000000000000000000255",
                b"99999999999999999999999",
                b"-99999999999999999999999",
                b"4294967297",
                b"\xa05",
                b" \x0c\r\n+7;",
            ] {
                record(bytes);
            }
            digest.assert_frozen(271_463, 0x0b83_2a9a_b5ca_5181);
        }

        /// Given palette lists, when parsed, then empty fields and malformed tails retain the C results.
        #[test]
        fn osc_4_and_104_lists_keep_frozen_c_results() {
            type PaletteColourCase = (&'static [u8], &'static [(u8, &'static [u8])], bool);
            // Given: each list keeps its valid prefix before the first malformed entry.
            let osc_4_cases: &[PaletteColourCase] = &[
                (b"", &[], false),
                (b";", &[(0, b"")], false),
                (b";;", &[(0, b"")], false),
                (b"0", &[], true),
                (b"0;", &[(0, b"")], false),
                (b"0;?", &[(0, b"?")], false),
                (b"0;red;", &[(0, b"red")], false),
                (b"255;red", &[(255, b"red")], false),
                (b"256;red", &[], true),
                (b"-1;red", &[], true),
                (b"-0;red", &[(0, b"red")], false),
                (b" 2;red", &[(2, b"red")], false),
                (b"+3;?", &[(3, b"?")], false),
                (b"x;red", &[], true),
                (b"99999999999;red", &[], true),
                (b"0;red;1;?", &[(0, b"red"), (1, b"?")], false),
                (b"0;red;256;?", &[(0, b"red")], true),
                (b"0;red;1", &[(0, b"red")], true),
                (b"0;;1;", &[(0, b""), (1, b"")], false),
                (b"0;;", &[(0, b"")], false),
                (b"0;1;255;", &[(0, b"1"), (255, b"")], false),
                (b"0;1;256", &[(0, b"1")], true),
                (b"0;1;x", &[(0, b"1")], true),
                (b"0;1;;", &[(0, b"1"), (0, b"")], false),
                (b"0x", &[], true),
                (b"0; ", &[(0, b" ")], false),
            ];
            for &(payload, items, malformed) in osc_4_cases {
                // When / Then
                let actual = parse_osc_4(payload);
                assert_eq!(
                    (
                        actual
                            .items
                            .as_slice(),
                        actual.malformed
                    ),
                    (items, malformed),
                    "OSC 4 {payload:?}"
                );
            }
            let osc_104_cases: &[(&[u8], &[u8], bool)] = &[
                (b"", &[], false),
                (b";", &[0], false),
                (b";;", &[0, 0], false),
                (b"0", &[0], false),
                (b"0;", &[0], false),
                (b"0;?", &[0], true),
                (b"0;red;", &[0], true),
                (b"255;red", &[255], true),
                (b"256;red", &[], true),
                (b"-1;red", &[], true),
                (b"-0;red", &[0], true),
                (b" 2;red", &[2], true),
                (b"+3;?", &[3], true),
                (b"x;red", &[], true),
                (b"99999999999;red", &[], true),
                (b"0;red;1;?", &[0], true),
                (b"0;red;256;?", &[0], true),
                (b"0;red;1", &[0], true),
                (b"0;;1;", &[0, 0, 1], false),
                (b"0;;", &[0, 0], false),
                (b"0;1;255;", &[0, 1, 255], false),
                (b"0;1;256", &[0, 1], true),
                (b"0;1;x", &[0, 1], true),
                (b"0;1;;", &[0, 1, 0], false),
                (b"0x", &[], true),
                (b"0; ", &[0], true),
            ];
            for &(payload, items, malformed) in osc_104_cases {
                let actual = parse_osc_104(payload);
                assert_eq!(
                    (
                        actual
                            .items
                            .as_slice(),
                        actual.malformed
                    ),
                    (items, malformed),
                    "OSC 104 {payload:?}"
                );
            }

            let tokens: [&[u8]; 12] =
                [b";", b"0", b"1", b"255", b"256", b"-1", b" 2", b"+3", b"?", b"red", b"x", b"99999999999"];
            let mut digest_4 = CorpusDigest::new();
            let mut digest_104 = CorpusDigest::new();
            each_concatenation(&tokens, 5, &mut |payload| {
                let list_4 = parse_osc_4(payload);
                let list_104 = parse_osc_104(payload);
                digest_4.record((&list_4.items, list_4.malformed));
                digest_104.record((&list_104.items, list_104.malformed));
            });
            digest_4.assert_frozen(271_453, 0x3dba_21e5_d5fb_cb8b);
            digest_104.assert_frozen(271_453, 0xbbc8_8f66_511f_4f3f);
        }
    }

    mod replies {
        use crate::emulator::test_support::input::PaneFixture;

        /// Given palette and default colours, when queried, then RGB components and the query terminator are retained.
        #[test]
        fn palette_and_cursor_queries_keep_their_index_and_terminator() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            fixture.parse(b"\x1b]4;42;#123456\x07\x1b]12;#abcdef\x07");
            // When
            fixture.parse(b"\x1b]4;42;?\x07\x1b]4;42;?\x1b\\\x1b]12;?\x07");
            // Then
            assert_eq!(fixture.replies(), b"\x1b]4;42;rgb:1212/3434/5656\x07\x1b]4;42;rgb:1212/3434/5656\x1b\\\x1b]12;rgb:abab/cdcd/efef\x07");
            // When
            fixture.parse(b"\x1b]104;42\x07\x1b]4;42;?\x07\x1b]112\x07\x1b]12;?\x07");
            // Then
            assert!(
                fixture
                    .replies()
                    .is_empty(),
                "unset colours generated an RGB reply"
            );
        }
    }
}
