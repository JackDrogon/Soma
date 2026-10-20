use crate::kernel::error::bytes::{ByteWriter, build_bytes};
use crate::platform::bytes::c_string_bytes;
use crate::platform::text_diagnostics::Utf8CharExt;
use crate::text::utf8::{Utf8Char, Utf8DecodeStatus};
use crate::text::width::WidthTable;

/// What a screen writer reads next out of a formatted message.
pub(super) enum MessageUnit {
    /// A complete multi-byte character, now held in the caller's `Utf8Char`.
    Character,
    /// A single byte, which the writers judge on its own value.
    Byte(u8),
}

/// Splits a formatted message the way the screen writers read it: a complete
/// multi-byte character at a time, otherwise one byte at a time.
///
/// The message ends at its first NUL, because the C string `xvasprintf`
/// produced is what these writers used to walk. A character whose continuation
/// bytes run past the end of the message ends the walk, so a truncated
/// character is never half-printed; one that decodes to nothing usable is
/// dropped and the walk goes on.
pub(super) struct MessageUnits<'a> {
    rest: &'a [u8],
}

impl<'a> MessageUnits<'a> {
    /// Borrows message bytes through the first NUL for one forward decode walk; never retains the caller.
    pub(super) fn new(message: &'a [u8]) -> Self {
        Self {
            rest: c_string_bytes(message),
        }
    }

    /// Consumes the next byte or decoded character, writing a complete character into `character`.
    /// Returns `None` at the message end or a truncated multi-byte sequence; unusable decoded
    /// sequences are skipped. Uses the supplied width policy and performs no screen writes.
    pub(super) fn next(&mut self, widths: &WidthTable, character: &mut Utf8Char) -> Option<MessageUnit> {
        loop {
            let (&leader, continuation) = self
                .rest
                .split_first()?;
            if leader <= 0x7f || character.open(leader) != Utf8DecodeStatus::UTF8_MORE {
                self.rest = continuation;
                return Some(MessageUnit::Byte(leader));
            }

            // `Utf8Char::open` reported how many bytes the character needs in total.
            if continuation.len() < character.len() - 1 {
                self.rest = &[];
                return None;
            }

            let mut state = Utf8DecodeStatus::UTF8_MORE;
            let mut used = 0;
            for &byte in continuation {
                used += 1;
                state = character.append(widths, byte);
                if state != Utf8DecodeStatus::UTF8_MORE {
                    break;
                }
            }
            self.rest = &continuation[used..];
            if state == Utf8DecodeStatus::UTF8_DONE {
                return Some(MessageUnit::Character);
            }
        }
    }
}

/// Assembles the complete message before the writer measures or renders it.
pub(super) fn build_message(build: impl FnOnce(&mut ByteWriter)) -> Vec<u8> {
    build_bytes(build)
}

/// Whether a lone byte is one the writers put on screen as a single column.
pub(super) fn prints_as_one_column(byte: u8) -> bool {
    byte == b'\t' || (0x1f < byte && byte < 0x7f)
}

/// Columns the message would take on screen, without writing anything.
///
/// Only what the writers actually print counts: a decoded character's own
/// width, or a single column for a tab or printable ASCII byte.
pub fn screen_write_strlen(widths: &WidthTable, build: impl FnOnce(&mut ByteWriter)) -> usize {
    let message = build_message(build);

    let mut character: Utf8Char = Utf8Char::EMPTY;
    let mut units = MessageUnits::new(&message);
    let mut size: usize = 0;
    while let Some(unit) = units.next(widths, &mut character) {
        match unit {
            MessageUnit::Character => size += usize::from(character.width()),
            MessageUnit::Byte(byte) if prints_as_one_column(byte) => size += 1,
            MessageUnit::Byte(_) => {}
        }
    }
    size
}
/// Whether `maxlen` bounds the write and `wanted` more columns would cross it.
/// A `maxlen` of zero or below is no bound at all.
pub(super) fn crosses_column_bound(maxlen: isize, size: usize, wanted: usize) -> bool {
    maxlen > 0 && size + wanted > maxlen as usize
}

#[cfg(test)]
mod tests {
    //! Message bytes are checked against real grid cells, including truncation,
    //! width, combining characters and the caller's cell attributes.

    use super::*;
    use crate::emulator::test_support::screen_write::{
        ScreenOptions, default_cell, occupied, render, row_bytes,
    };
    use crate::kernel::attributes::CellAttributes;
    use crate::kernel::cell::GRID_DEFAULT_CELL;
    use crate::kernel::colour::AnsiColour;
    use crate::kernel::colour::Colour;

    const WIDE: &[u8] = "世".as_bytes();
    const COMBINING_ACUTE: &[u8] = "\u{301}".as_bytes();

    mod message_growth {
        use super::*;

        /// Given a large byte message, when measured, then the first NUL still ends its visible width.
        #[test]
        fn a_growing_message_keeps_its_visible_prefix() {
            // Given
            let prefix = vec![b'a'; 8192];
            // When
            let width = screen_write_strlen(&WidthTable::default(), |out| {
                out.bytes(&prefix);
                out.bytes(b"\0hidden\xff");
            });
            // Then
            assert_eq!(width, prefix.len(), "message growth crossed the first NUL");
        }
    }

    #[test]
    fn strlen_counts_columns_rather_than_bytes() {
        // A tab counts as one column even though nothing is drawn for it.
        // Multibyte character widths require the fixture's UTF-8 LC_CTYPE.
        let _options = ScreenOptions::install();
        let width = screen_write_strlen(
            _options
                .core()
                .mux_borrow()
                .widths(),
            |out| {
                out.bytes(b"ab\tc");
                out.bytes(WIDE);
            },
        );
        assert_eq!(width, 6);
    }

    #[test]
    fn strlen_ignores_what_the_writers_never_draw() {
        let width = screen_write_strlen(&WidthTable::default(), |out| out.bytes(b"a\x01\n\x7fb"));
        assert_eq!(width, 2);
    }

    #[test]
    fn strlen_ends_the_message_at_its_first_nul() {
        let width = screen_write_strlen(&WidthTable::default(), |out| out.bytes(b"ab\0cdef"));
        assert_eq!(width, 2);
    }

    #[test]
    fn strlen_drops_a_character_that_runs_past_the_end_of_the_message() {
        // The leader promises three bytes but only two are there.
        let width = screen_write_strlen(&WidthTable::default(), |out| out.bytes(b"ab\xe4\xb8"));
        assert_eq!(width, 2);
    }

    #[test]
    fn strlen_skips_an_undecodable_character_and_keeps_walking() {
        // The invalid continuation is dropped with its leader.
        let width = screen_write_strlen(&WidthTable::default(), |out| out.bytes(b"a\xc3(b"));
        assert_eq!(width, 2);
    }

    #[test]
    fn nputs_writes_the_message_through_the_cell_it_was_given() {
        let mut base = GRID_DEFAULT_CELL;
        base.foreground = Colour::Basic(AnsiColour::Green);
        base.attributes = CellAttributes::REVERSE;
        let rows = render(10, 2, |writer| writer.nputs(-1, &base, |out| out.bytes(b"hi")));
        assert_eq!(row_bytes(&rows[0]), b"hi");
        for cell in occupied(&rows[0]) {
            assert_eq!(
                cell.foreground,
                Colour::Basic(AnsiColour::Green),
                "the base cell's colour did not reach the screen"
            );
            assert_eq!(cell.attributes, CellAttributes::REVERSE, "the base cell's attributes were dropped");
        }
    }

    #[test]
    fn nputs_without_a_positive_bound_writes_the_whole_message() {
        // `window_copy_add` passes 0 and the `puts` family passes -1; neither is a bound.
        for maxlen in [-1, 0] {
            let rows = render(10, 1, |writer| writer.nputs(maxlen, default_cell(), |out| out.bytes(b"abcdef")));
            assert_eq!(row_bytes(&rows[0]), b"abcdef", "maxlen {maxlen} truncated");
        }
    }

    #[test]
    fn nputs_stops_before_a_byte_that_would_cross_the_bound() {
        let rows = render(10, 1, |writer| writer.nputs(3, default_cell(), |out| out.bytes(b"abcdef")));
        assert_eq!(row_bytes(&rows[0]), b"abc");
    }

    #[test]
    fn nputs_pads_rather_than_split_a_wide_character_at_the_bound() {
        // Only one column remains, so blank it rather than draw half a character.
        let rows = render(10, 1, |writer| {
            writer.nputs(3, default_cell(), |out| {
                out.bytes(b"ab");
                out.bytes(WIDE);
                out.bytes(b"c");
            })
        });
        assert_eq!(row_bytes(&rows[0]), b"ab");
        assert_eq!(
            rows[0][2]
                .character
                .as_bytes(),
            b" ",
            "the refused character left something other than a blank"
        );
    }

    #[test]
    fn nputs_newline_starts_the_next_line_at_column_zero() {
        let rows = render(10, 3, |writer| {
            writer.cursor_move(Some(4), Some(0), false);
            writer.nputs(-1, default_cell(), |out| out.bytes(b"ab\ncd"))
        });
        assert_eq!(row_bytes(&rows[0]), b"    ab");
        assert_eq!(row_bytes(&rows[1]), b"cd");
    }

    #[test]
    fn nputs_charset_toggle_applies_to_everything_after_it() {
        let rows = render(10, 1, |writer| writer.nputs(-1, default_cell(), |out| out.bytes(b"a\x01b\x01c")));
        assert_eq!(row_bytes(&rows[0]), b"abc", "the toggle itself took a column");
        let charset: Vec<bool> = occupied(&rows[0])
            .iter()
            .map(|cell| {
                cell.attributes
                    .contains(CellAttributes::CHARSET)
            })
            .collect();
        assert_eq!(charset, [false, true, false]);
    }

    #[test]
    fn nputs_keeps_a_combining_character_with_the_one_it_follows() {
        let rows = render(10, 1, |writer| {
            writer.nputs(-1, default_cell(), |out| {
                out.bytes(b"e");
                out.bytes(COMBINING_ACUTE);
            })
        });
        let written = occupied(&rows[0]);
        assert_eq!(written.len(), 1, "the accent took a cell of its own");
        assert_eq!(
            written[0]
                .character
                .as_bytes(),
            b"e\xcc\x81"
        );
    }

    #[test]
    fn nputs_bytes_ends_the_message_at_its_first_nul() {
        let rows = render(10, 1, |writer| writer.nputs_bytes(0, default_cell(), b"ab\0cd"));
        assert_eq!(row_bytes(&rows[0]), b"ab");
    }

    #[test]
    fn text_wraps_at_a_space_and_reports_that_it_all_fitted() {
        // Finishing on the last available line itself reports failure, so offer four.
        let mut fitted = 0;
        let rows = render(10, 4, |writer| {
            fitted =
                i32::from(writer.write_text(0, 6, 4, false, default_cell(), |out| out.bytes(b"one two three")));
        });
        assert_eq!(fitted, 1);
        assert_eq!(row_bytes(&rows[0]), b"one");
        assert_eq!(row_bytes(&rows[1]), b"two");
        assert_eq!(row_bytes(&rows[2]), b"three");
    }

    #[test]
    fn text_reports_the_part_that_did_not_fit() {
        let mut fitted = 1;
        let rows = render(10, 3, |writer| {
            fitted =
                i32::from(writer.write_text(0, 6, 1, false, default_cell(), |out| out.bytes(b"one two three")));
        });
        assert_eq!(fitted, 0, "a message that was cut short reported success");
        assert_eq!(row_bytes(&rows[0]), b"one");
    }

    #[test]
    fn text_breaks_on_a_newline_in_the_message() {
        let rows = render(10, 2, |writer| {
            writer.write_text(0, 10, 2, false, default_cell(), |out| out.bytes(b"ab\ncd"));
        });
        assert_eq!(row_bytes(&rows[0]), b"ab");
        assert_eq!(row_bytes(&rows[1]), b"cd");
    }

    #[test]
    fn puts_writes_a_message_that_needs_no_bound() {
        let rows = render(10, 1, |writer| {
            writer.puts(default_cell(), |out| {
                out.bytes(b"ab");
                out.bytes(WIDE);
            })
        });
        assert_eq!(row_bytes(&rows[0]), b"ab\xe4\xb8\x96");
        let measured = {
            let _options = ScreenOptions::install();
            screen_write_strlen(
                _options
                    .core()
                    .mux_borrow()
                    .widths(),
                |out| {
                    out.bytes(b"ab");
                    out.bytes(WIDE);
                },
            )
        };
        assert_eq!(measured, 4, "what was written and what was measured disagree");
    }
}
