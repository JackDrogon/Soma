use soma_cell::attributes::CellAttributes;
use soma_cell::cell::Cell;
use soma_log::log_bytes::LogBytes;
use soma_log::text_diagnostics::Utf8CharExt;
use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};

use super::parser::input_cell::InputCell;
use crate::screen_write::screen_writer::ScreenWriter;

/// A character assembled across reads, and the last complete character available to REP.
pub(crate) struct TextAssembler {
    pending: Utf8Char,
    started: bool,
    last: Utf8Char,
}

impl Default for TextAssembler {
    fn default() -> Self {
        Self {
            pending: Utf8Char::EMPTY,
            started: false,
            last: Utf8Char::EMPTY,
        }
    }
}

impl TextAssembler {
    /// Ends an unfinished UTF-8 character, printing the replacement character for it.
    pub(super) fn stop_utf8(&mut self, cell: &mut Cell, writer: &mut ScreenWriter<'_>) {
        if self.started {
            cell.character = REPLACEMENT_CHARACTER;
            writer.collect_add(cell);
        }
        self.started = false;
    }

    /// Prints the current byte in the character set shifted in.
    pub(super) fn print(&mut self, input_cell: &mut InputCell, writer: &mut ScreenWriter<'_>, byte: u8) {
        self.stop_utf8(&mut input_cell.cell, writer);
        let line_drawing = input_cell.line_drawing();
        let cell = &mut input_cell.cell;
        cell.attributes
            .set(CellAttributes::CHARSET, line_drawing);
        // `from_byte` already clears the tail, so assigning the same value equals `copy_from`. Reusing it instead of
        // reading `cell.character` back avoids a read that its narrower stores cannot forward, on every printed byte.
        let character = Utf8Char::from_byte(byte);
        cell.character = character;
        writer.collect_add(cell);
        self.last = character;
        cell.attributes
            .remove(CellAttributes::CHARSET);
    }

    /// A byte with the top bit set: the start or next byte of a UTF-8
    /// character, printed once complete.
    pub(super) fn top_bit_set(&mut self, cell: &mut Cell, writer: &mut ScreenWriter<'_>, byte: u8) -> bool {
        let pending = &mut self.pending;
        if !self.started {
            self.started = true;
            if pending.open(byte) != Utf8DecodeStatus::UTF8_MORE {
                self.stop_utf8(cell, writer);
            }
            return false;
        }
        let grid = writer
            .screen()
            .grid();
        match pending.append(grid.widths(), byte) {
            Utf8DecodeStatus::UTF8_MORE => return false,
            Utf8DecodeStatus::UTF8_ERROR => {
                self.stop_utf8(cell, writer);
                return false;
            }
            _ => {}
        }
        self.started = false;
        soma_log::log_debug!(
            "input_top_bit_set {} '{}' (width {})",
            pending.len(),
            LogBytes::new(pending.as_bytes()),
            pending.width(),
        );
        cell.character
            .copy_from(pending);
        writer.collect_add(cell);
        let character = cell.character;
        self.last
            .copy_from(&character);
        true
    }

    /// Last complete character for REP; meaningful only while the parser's LAST flag is set.
    pub(super) fn last(&self) -> Utf8Char {
        self.last
    }
}

/// What a UTF-8 sequence cut short by a non-continuation byte prints: U+FFFD.
pub(super) const REPLACEMENT_CHARACTER: Utf8Char = Utf8Char::from_parts(b"\xEF\xBF\xBD", 1);
