//! Column measurement and byte-preserving clipping of styled formats.
//! Ports the width and trim operations from tmux's `format-draw.c`, sharing the parent's hash scanner.

use std::iter;

use bstr::BString;
use soma_platform::text_diagnostics::Utf8CharExt;
use soma_text::c_string::c_string_bytes;
use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};
use soma_text::width::width_table::WidthTable;

use super::drawing::format_leading_hashes;
use crate::syntax::format_skip_bytes;

/// Port of `format_width()`: counts rendered columns before NUL, excluding style directives.
/// Uses the supplied width table for completed UTF-8, counts escaped hashes and printable ASCII,
/// and ignores nonprintable or malformed bytes. An unterminated style returns zero for the whole input.
pub fn format_width(utf8: &WidthTable, expanded: &[u8]) -> u32 {
    let expanded = c_string_bytes(expanded);
    let mut index = 0;
    let mut width = 0;
    let mut character = Utf8Char::EMPTY;
    while index < expanded.len() {
        if expanded[index] == b'#' {
            let (after_hashes, _, leading_width) = format_leading_hashes(expanded, index);
            width += leading_width;
            index = after_hashes;
            if expanded.get(index) == Some(&b'#') {
                let Some(end) = format_skip_bytes(None, expanded, index + 2, b"]") else {
                    return 0;
                };
                index = end + 1;
            }
            continue;
        }

        if let Some((state, consumed)) = decode_utf8(utf8, &expanded[index..], &mut character) {
            index += consumed;
            if state == Utf8DecodeStatus::UTF8_DONE {
                width += u32::from(character.width());
            }
        } else {
            if expanded[index].is_ascii_graphic() || expanded[index] == b' ' {
                width += 1;
            }
            index += 1;
        }
    }
    width
}

/// Port of `format_trim_left()`: owns the leftmost prefix that fits within `limit` columns.
/// Reads only before NUL, keeps complete wide characters and encountered style markers, and retains
/// hash escapes for later drawing. An unterminated style stops copying and returns the prefix so far.
pub fn format_trim_left(utf8: &WidthTable, expanded: &[u8], limit: u32) -> BString {
    let expanded = c_string_bytes(expanded);
    let mut output = Vec::with_capacity(expanded.len());
    let mut index = 0;
    let mut width = 0;
    let mut character = Utf8Char::EMPTY;
    while index < expanded.len() && width < limit {
        if expanded[index] == b'#' {
            let (after_hashes, hash_count, leading_width) = format_leading_hashes(expanded, index);
            let copy_width = leading_width.min(limit - width);
            if copy_width != 0 {
                let bytes = if hash_count == 1 { 1 } else { 2 * copy_width };
                output.extend(iter::repeat_n(b'#', bytes as usize));
                width += copy_width;
            }
            index = after_hashes;
            if expanded.get(index) != Some(&b'#') {
                continue;
            }
            let Some(end) = format_skip_bytes(None, expanded, index + 2, b"]") else {
                break;
            };
            output.extend_from_slice(&expanded[index..=end]);
            index = end + 1;
            continue;
        }

        if let Some((state, consumed)) = decode_utf8(utf8, &expanded[index..], &mut character) {
            index += consumed;
            if state == Utf8DecodeStatus::UTF8_DONE {
                if width + u32::from(character.width()) <= limit {
                    output.extend_from_slice(character.as_bytes());
                }
                width += u32::from(character.width());
            } else {
                index = index - character.decoded_len() + 1;
            }
        } else {
            let byte = expanded[index];
            if byte.is_ascii_graphic() || byte == b' ' {
                output.push(byte);
                width += 1;
            }
            index += 1;
        }
    }
    BString::from(output)
}

/// Port of `format_trim_right()`: owns the suffix after dropping excess columns from the left.
/// Reads before NUL and preserves style directives even in the skipped prefix so suffix styling
/// survives. Whole characters crossing the cut are omitted; input already within the limit is copied
/// unchanged, including when an unterminated style makes its measured width zero.
pub fn format_trim_right(utf8: &WidthTable, expanded: &[u8], limit: u32) -> BString {
    let expanded = c_string_bytes(expanded);
    let total_width = format_width(utf8, expanded);
    if total_width <= limit {
        return BString::from(expanded);
    }

    let skip = total_width - limit;
    let mut output = Vec::with_capacity(expanded.len());
    let mut index = 0;
    let mut width = 0;
    let mut character = Utf8Char::EMPTY;
    while index < expanded.len() {
        if expanded[index] == b'#' {
            let (after_hashes, hash_count, leading_width) = format_leading_hashes(expanded, index);
            let copy_width = if width <= skip && skip - width >= leading_width {
                0
            } else if width <= skip {
                leading_width - (skip - width)
            } else {
                leading_width
            };
            if copy_width != 0 {
                let bytes = if hash_count == 1 { 1 } else { 2 * copy_width };
                output.extend(iter::repeat_n(b'#', bytes as usize));
            }
            width += leading_width;
            index = after_hashes;
            if expanded.get(index) != Some(&b'#') {
                continue;
            }
            let Some(end) = format_skip_bytes(None, expanded, index + 2, b"]") else {
                break;
            };
            output.extend_from_slice(&expanded[index..=end]);
            index = end + 1;
            continue;
        }

        if let Some((state, consumed)) = decode_utf8(utf8, &expanded[index..], &mut character) {
            index += consumed;
            if state == Utf8DecodeStatus::UTF8_DONE {
                if width >= skip {
                    output.extend_from_slice(character.as_bytes());
                }
                width += u32::from(character.width());
            } else {
                index = index - character.decoded_len() + 1;
            }
        } else {
            let byte = expanded[index];
            if byte.is_ascii_graphic() || byte == b' ' {
                if width >= skip {
                    output.push(byte);
                }
                width += 1;
            }
            index += 1;
        }
    }
    BString::from(output)
}

/// Consumes one multibyte sequence using the width/trim loops' shared tmux decode order.
/// `text` must be nonempty. Updates `character` and returns state plus consumed bytes, including
/// malformed or incomplete sequences; a byte that cannot open a multibyte sequence returns `None`.
/// Completed characters are measured and logged by the existing UTF-8 diagnostics wrapper.
fn decode_utf8(utf8: &WidthTable, text: &[u8], character: &mut Utf8Char) -> Option<(Utf8DecodeStatus, usize)> {
    let mut state = character.open(text[0]);
    if state != Utf8DecodeStatus::UTF8_MORE {
        return None;
    }
    let mut consumed = 1;
    while consumed < text.len() && state == Utf8DecodeStatus::UTF8_MORE {
        state = character.append(utf8, text[consumed]);
        consumed += 1;
    }
    Some((state, consumed))
}

#[cfg(test)]
mod tests {
    use soma_text::width::width_table::WidthTable;

    use super::{format_trim_left, format_trim_right, format_width};
    use crate::test_fixtures::FormatFixture;

    #[test]
    fn wide_characters_count_and_trim_by_columns() {
        let fixture = FormatFixture::new();
        let mux = fixture.mux();
        let text = "a世😀".as_bytes();
        assert_eq!(format_width(mux.widths(), text), 5);
        assert_eq!(format_trim_left(mux.widths(), text, 3), "a世".as_bytes());
        assert_eq!(format_trim_right(mux.widths(), text, 2), "😀".as_bytes());
    }

    #[test]
    fn width_and_trimming_preserve_style_markers() {
        let utf8 = WidthTable::default();
        let text = b"#[bold]abcdef";
        assert_eq!(format_width(&utf8, text), 6);
        assert_eq!(format_trim_left(&utf8, text, 3), b"#[bold]abc");
        assert_eq!(format_trim_right(&utf8, text, 3), b"#[bold]def");
        assert_eq!(format_width(&utf8, b"##[x]"), 4);
    }
}
