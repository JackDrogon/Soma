use super::*;

/// Writes the single byte `character` with the look of `template`.
pub unsafe fn screen_write_putc(writer: &mut ScreenWriter<'_>, template: *const Cell, character: u8) {
    let mut cell = *template;
    cell.character = Utf8Char::from_byte(character);
    screen_write_cell(writer, &cell);
}
/// What a screen writer reads next out of a formatted message.
enum MessageUnit {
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
struct MessageUnits<'a> {
    rest: &'a [u8],
}

impl<'a> MessageUnits<'a> {
    fn new(message: &'a [u8]) -> Self {
        Self {
            rest: c_string_bytes(message),
        }
    }

    fn next(&mut self, character: &mut Utf8Char) -> Option<MessageUnit> {
        loop {
            let (&leader, continuation) = self
                .rest
                .split_first()?;
            if leader <= 0x7f
                || character
                    .open(leader)
                    .0
                    != Utf8DecodeStatus::UTF8_MORE.0
            {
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
                state = character.append(byte);
                if state.0 != Utf8DecodeStatus::UTF8_MORE.0 {
                    break;
                }
            }
            self.rest = &continuation[used..];
            if state.0 == Utf8DecodeStatus::UTF8_DONE.0 {
                return Some(MessageUnit::Character);
            }
        }
    }
}

/// Assembles a message, failing the way `xvasprintf` did when memory runs out.
fn build_message(build: impl FnOnce(&mut ByteWriter)) -> Vec<u8> {
    try_build_bytes(build).unwrap_or_else(|_| crate::fatal!(Errno::ENOMEM, "xvasprintf"))
}

/// Whether a lone byte is one the writers put on screen as a single column.
fn prints_as_one_column(byte: u8) -> bool {
    byte == b'\t' || (0x1f < byte && byte < 0x7f)
}

/// Columns the message would take on screen, without writing anything.
///
/// Only what the writers actually print counts: a decoded character's own
/// width, or a single column for a tab or printable ASCII byte.
pub(crate) fn screen_write_strlen(build: impl FnOnce(&mut ByteWriter)) -> usize {
    let message = build_message(build);

    let mut character: Utf8Char = Utf8Char::EMPTY;
    let mut units = MessageUnits::new(&message);
    let mut size: usize = 0;
    while let Some(unit) = units.next(&mut character) {
        match unit {
            MessageUnit::Character => size += usize::from(character.width()),
            MessageUnit::Byte(byte) if prints_as_one_column(byte) => size += 1,
            MessageUnit::Byte(_) => {}
        }
    }
    size
}
/// Word-wraps one message into `lines` lines of `width` columns starting at
/// `column`, and reports whether all of it fitted (1) or not (0).
///
/// # Safety
/// `build` may append through the unsafe [`ByteWriter`] methods, whose pointer
/// requirements the caller has to meet.
pub(crate) unsafe fn screen_write_text(
    writer: &mut ScreenWriter<'_>,
    column: u32,
    width: u32,
    lines: u32,
    more: i32,
    template: *const Cell,
    build: impl FnOnce(&mut ByteWriter),
) -> i32 {
    let screen = writer.screen_pointer();
    let first_line = (*screen).cursor_y;
    // With no line budget C's inclusive end is the row before the first one.
    let last_line = if lines == 0 {
        first_line.checked_sub(1)
    } else {
        first_line.checked_add(lines - 1)
    };
    let mut cell = *template;
    let text = message_characters(&build_c_string_or_fatal(build));
    let is_byte = |character: &Utf8Char, byte: u8| character.len() == 1 && character.first_byte() == byte;

    let mut left = column + width - (*screen).cursor_x;
    let mut start = 0;
    loop {
        // Step 1: take the characters that fit, up to a newline.
        let mut used: u32 = 0;
        let mut end = start;
        while !text[end].is_empty() && !is_byte(&text[end], b'\n') {
            let character_width = u32::from(text[end].width());
            if used + character_width > left {
                break;
            }
            used += character_width;
            end += 1;
        }

        // Step 2: break the line after a newline or space, else at its last
        // space; a line with no space is broken wherever it stopped fitting.
        let next = if text[end].is_empty() {
            end
        } else if is_byte(&text[end], b'\n') || is_byte(&text[end], b' ') {
            end + 1
        } else {
            match (start + 1..=end)
                .rev()
                .find(|&i| is_byte(&text[i], b' '))
            {
                Some(space) => {
                    end = space;
                    space + 1
                }
                None => end,
            }
        };

        // Step 3: write the line and move to the next one.
        for character in &text[start..end] {
            cell.character
                .copy_from(character);
            screen_write_cell(writer, &cell);
        }
        start = next;
        if Some((*screen).cursor_y) == last_line || text[start].is_empty() {
            break;
        }
        screen_write_cursormove(writer, Some(column), Some((*screen).cursor_y + 1), false);
        left = width;
    }

    let filled_last_line = column + width == (*screen).cursor_x;
    if Some((*screen).cursor_y) == last_line && (more == 0 || filled_last_line) || !text[start].is_empty() {
        return 0;
    }
    if more == 0 || filled_last_line {
        screen_write_cursormove(writer, Some(column), Some((*screen).cursor_y + 1), false);
    }
    1
}

/// The characters of `message` as `utf8_from_bytes` splits it, ending with its
/// empty terminator.
unsafe fn message_characters(message: &CStr) -> Vec<Utf8Char> {
    let array = utf8_from_bytes(message.to_bytes());
    // SAFETY: the array holds `utf8_strlen` characters and the terminator.
    let characters = unsafe { std::slice::from_raw_parts(array, utf8_strlen(array) + 1) }.to_vec();
    free(array.cast());
    characters
}
/// Builds one message and writes it with no column bound.
///
/// # Safety
/// `build` may append through the unsafe [`ByteWriter`] methods, whose pointer
/// requirements the caller has to meet.
pub(crate) unsafe fn screen_write_puts(
    writer: &mut ScreenWriter<'_>,
    template: *const Cell,
    build: impl FnOnce(&mut ByteWriter),
) {
    screen_write_nputs(writer, -1, template, build);
}

/// Builds one message and writes it within `maxlen` columns.
///
/// # Safety
/// Same requirement on `build` as [`screen_write_puts`].
pub(crate) unsafe fn screen_write_nputs(
    writer: &mut ScreenWriter<'_>,
    maxlen: isize,
    template: *const Cell,
    build: impl FnOnce(&mut ByteWriter),
) {
    screen_write_nputs_bytes(writer, maxlen, template, &build_message(build));
}

/// Whether `maxlen` bounds the write and `wanted` more columns would cross it.
/// A `maxlen` of zero or below is no bound at all.
fn crosses_column_bound(maxlen: isize, size: usize, wanted: usize) -> bool {
    maxlen > 0 && size + wanted > maxlen as usize
}

/// Writes an already-assembled message, the successor of `screen_write_vnputs`:
/// the whole message exists before any of it reaches the screen, so this takes
/// the finished bytes rather than a way to keep producing them.
///
/// Writing starts from `template` and carries its own changes along: `\001`
/// toggles the alternate character set, `\n` starts a new line, and a decoded
/// character is printed through the same cell. A character that would cross
/// `maxlen` is not printed at all; the remaining columns are padded with
/// spaces so no half of a wide character is left behind.
pub(crate) unsafe fn screen_write_nputs_bytes(
    writer: &mut ScreenWriter<'_>,
    maxlen: isize,
    template: *const Cell,
    message: &[u8],
) {
    let mut cell = *template;

    let mut units = MessageUnits::new(message);
    let mut size: usize = 0;
    while let Some(unit) = units.next(&mut cell.character) {
        match unit {
            MessageUnit::Character => {
                let width = usize::from(
                    cell.character
                        .width(),
                );
                if crosses_column_bound(maxlen, size, width) {
                    while size < maxlen as usize {
                        screen_write_putc(writer, &cell, b' ');
                        size += 1;
                    }
                    break;
                }
                size += width;
                screen_write_cell(writer, &cell);
            }
            MessageUnit::Byte(byte) => {
                if crosses_column_bound(maxlen, size, 1) {
                    break;
                }
                if byte == 0x01 {
                    cell.attributes
                        .toggle(CellAttributes::CHARSET);
                } else if byte == b'\n' {
                    screen_write_linefeed(writer, 0, Colour::Default);
                    screen_write_carriagereturn(writer);
                } else if prints_as_one_column(byte) {
                    size += 1;
                    screen_write_putc(writer, &cell, byte);
                }
            }
        }
    }
}
