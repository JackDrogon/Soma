use super::*;

/// A character assembled across reads, and the last complete character available to REP.
pub(super) struct TextAssembler {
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
        cell.character = Utf8Char::from_byte(byte);
        writer.collect_add(cell);
        let character = cell.character;
        self.last
            .copy_from(&character);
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
        match pending.append(
            writer
                .core()
                .utf8(),
            byte,
        ) {
            Utf8DecodeStatus::UTF8_MORE => return false,
            Utf8DecodeStatus::UTF8_ERROR => {
                self.stop_utf8(cell, writer);
                return false;
            }
            _ => {}
        }
        self.started = false;
        crate::log_debug!(
            "input_top_bit_set {} '{}' (width {})",
            pending.len(),
            LogBytes(pending.as_bytes()),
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

    pub(super) fn last(&self) -> Utf8Char {
        self.last
    }

    #[cfg(test)]
    pub(super) fn is_pending(&self) -> bool {
        self.started
    }
}

/// What a UTF-8 sequence cut short by a non-continuation byte prints: U+FFFD.
pub(super) const REPLACEMENT_CHARACTER: Utf8Char = Utf8Char::from_parts(b"\xEF\xBF\xBD", 1);
