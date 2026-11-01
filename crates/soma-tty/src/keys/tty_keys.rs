//! Decoding what a client terminal sends: keys, mouse reports and the replies
//! to tmux's own queries. Ports the input handling in upstream `tty-keys.c`;
//! the ordered built-in key definitions live in the private `tables` module.

use std::{array, time};

use bstr::BString;
use rustix::termios::{SpecialCodeIndex, Termios};
use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_state::DeadlineState;
use soma_kernel::colour::colour::Colour;
use soma_kernel::geometry::Size;
use soma_kernel::key::key::{C0Control, Key, KeyModifiers};
use soma_kernel::mouse::mouse_button::{BUTTON_MASK, WHEEL_DOWN, WHEEL_UP};
use soma_kernel::mouse::{MOUSE_PARAM_BTN_OFF, MOUSE_PARAM_POS_OFF, MouseEvent};
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::text_diagnostics::{LoggedCharacterTable, Utf8CharExt};
use soma_platform::x11_colour::X11ColourExt;
use soma_text::base64::b64_pton;
use soma_text::c_string::c_string_bytes;
use soma_text::number::decimal_value;
use soma_text::utf8::bytes::is_c_space;
use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};
use soma_text::width::width_table::WidthTable;

use super::parse_result::{ParseResult, Parsed, Unparsed};
use crate::client_terminal::ClientTerminal;
use crate::client_tty::tty::{Tty, TtyFlags};
use crate::terminal_key_input::TerminalKeyInput;

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;

/// Checks that `input` starts with `expected`; `Partial` while it might once
/// more arrives.
/// A conflicting byte is `NoMatch`; this shared prefix check does not consume or mutate input.
fn expect_bytes(input: &[u8], expected: &[u8]) -> Result<(), Unparsed> {
    if input.starts_with(expected) {
        Ok(())
    } else if expected.starts_with(input) {
        Err(Unparsed::Partial)
    } else {
        Err(Unparsed::NoMatch)
    }
}

/// The input after `prefix`; `Partial` until a byte past it arrives, as every
/// sequence goes on after its fixed start.
/// Propagates `NoMatch` on a conflicting prefix and borrows the remaining input without consuming it.
fn after_prefix<'a>(input: &'a [u8], prefix: &[u8]) -> Result<&'a [u8], Unparsed> {
    expect_bytes(input, prefix)?;
    let rest = &input[prefix.len()..];
    if rest.is_empty() {
        return Err(Unparsed::Partial);
    }
    Ok(rest)
}

/// `ESC [`, a run of digits and `;`, and the final byte after the run: the
/// frame of window size reports and extended keys. C copied the run into a
/// 64-byte buffer, so the final byte must come within the first 64.
/// Shared framing from `tty_keys_winsz()` and `tty_keys_extended_key()`; incomplete
/// input is `Partial`, and a final byte beyond the bound is `NoMatch`. No state is changed.
fn numeric_csi(input: &[u8]) -> ParseResult<(&[u8], u8)> {
    const LIMIT: usize = 64;
    after_prefix(input, b"\x1b[")?;
    let scanned = input
        .len()
        .min(LIMIT);
    let end = (2..scanned)
        .find(|&index| !matches!(input[index], b'0'..=b'9' | b';'))
        .unwrap_or(scanned);
    if end == input.len() {
        return Err(Unparsed::Partial);
    }
    if end == LIMIT {
        return Err(Unparsed::NoMatch);
    }
    Ok(Parsed {
        size: end + 1,
        value: (&input[2..end], input[end]),
    })
}

/// The two numbers glibc `sscanf(parameters, "<prefix>%u;%u")` reads from a
/// run of digits and `;`: each needs a digit, and anything after the second
/// is ignored.
/// Shared conversion from `tty_keys_winsz()` / `tty_keys_extended_key()`;
/// returns `None` when the literal prefix, separator or either number is missing.
fn scan_number_pair(parameters: &[u8], prefix: &[u8]) -> Option<(u32, u32)> {
    let rest = parameters.strip_prefix(prefix)?;
    let (first, rest) = scan_unsigned(rest)?;
    let (second, _) = scan_unsigned(rest.strip_prefix(b";")?)?;
    Some((first, second))
}

/// A `%u` over plain digits: glibc converts them with `strtoul`, which
/// saturates, and stores the low 32 bits in the `unsigned int`.
/// Returns the borrowed suffix, or `None` if the input does not begin with a digit.
fn scan_unsigned(input: &[u8]) -> Option<(u32, &[u8])> {
    let length = input
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if length == 0 {
        return None;
    }
    let (digits, rest) = input.split_at(length);
    Some((decimal_value(digits).unwrap_or(u64::MAX) as u32, rest))
}

/// The largest string reply C copied: `char tmp[128]` less its NUL.
const REPLY_LIMIT: usize = 127;

/// An OSC or DCS reply: `prefix`, then a string ended by ST (`ESC \`) or,
/// where `bel_ends`, by BEL, within `limit` bytes. The value is the string up
/// to the terminator's last byte, so an ST leaves its ESC on the end.
/// Shared framing from upstream string-reply parsers. Requires a nonempty prefix;
/// returns `Partial` while bytes can still arrive and `NoMatch` on a prefix conflict
/// or exhausted bound. The payload borrows input and no terminal state is changed.
fn string_reply<'a>(input: &'a [u8], prefix: &[u8], limit: usize, bel_ends: bool) -> ParseResult<&'a [u8]> {
    expect_bytes(input, prefix)?;
    for offset in 0..limit {
        let end = prefix.len() + offset;
        let Some(&byte) = input.get(end) else {
            return Err(Unparsed::Partial);
        };
        if input[end - 1] == ESC && byte == b'\\' || bel_ends && byte == BEL {
            return Ok(Parsed {
                size: end + 1,
                value: &input[prefix.len()..end],
            });
        }
    }
    Err(Unparsed::NoMatch)
}

/// The text of a string reply as C used it: without a trailing ESC and, as a
/// C string, only up to a NUL.
/// Borrows the payload prepared by `string_reply`, following upstream reply-parser trimming.
fn reply_text(string: &[u8]) -> &[u8] {
    c_string_bytes(
        string
            .strip_suffix(&[ESC])
            .unwrap_or(string),
    )
}

/// Whether `input` is a proper start of the bracketed paste end sequence.
/// Port of `tty_keys_partial_paste_end()`; empty and complete sequences are not partial.
fn is_partial_paste_end(input: &[u8]) -> bool {
    const PASTE_END: &[u8] = b"\x1b[201~";
    !input.is_empty() && input.len() < PASTE_END.len() && PASTE_END.starts_with(input)
}

/// The terminal's erase character (termios VERASE), which tmux takes as
/// backspace because terminfo's `kbs` is unreliable; `None` when disabled or
/// before the tty has its termios.
fn erase_character(termios: Option<&Termios>) -> Option<u8> {
    let erase = termios?.special_codes[SpecialCodeIndex::VERASE];
    (erase != 0).then_some(erase)
}

/// A window size report, to tmux's query: `CSI 8;rows;columns t` in
/// characters or `CSI 4;height;width t` in pixels.
/// Decoded value from `tty_keys_winsz()`; owns dimensions but does not update a terminal itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowSizeReport {
    Characters {
        columns: u32,
        rows: u32,
    },
    Pixels {
        width: u32,
        height: u32,
    },
}

/// Decodes the numeric payload of `tty_keys_winsz()` without changing the tty.
/// Requires the numeric framing to have been checked; `None` means neither size form matched.
fn parse_window_size(parameters: &[u8]) -> Option<WindowSizeReport> {
    if let Some((rows, columns)) = scan_number_pair(parameters, b"8;") {
        return Some(WindowSizeReport::Characters {
            columns,
            rows,
        });
    }
    let (height, width) = scan_number_pair(parameters, b"4;")?;
    Some(WindowSizeReport::Pixels {
        width,
        height,
    })
}

/// Applies a window size report. Like C, a character size is taken as it is,
/// even 0 or one tmux cannot draw.
/// Port of `tty_keys_winsz()`: accepts only an outstanding query, propagates
/// partial framing and rejects other reports with `NoMatch`. Character replies
/// keep the query active; pixel replies clear it and return `true` to request invalidation.
fn apply_window_size_report(terminal: &mut Tty, input: &[u8], client_name: &[u8]) -> ParseResult<bool> {
    if !terminal
        .flags()
        .contains(TtyFlags::WINSIZE_QUERY)
    {
        return Err(Unparsed::NoMatch);
    }
    let Parsed {
        size,
        value: (parameters, final_byte),
    } = numeric_csi(input)?;
    if final_byte != b't' {
        return Err(Unparsed::NoMatch);
    }
    let invalidate = match parse_window_size(parameters) {
        Some(WindowSizeReport::Characters {
            columns,
            rows,
        }) => {
            terminal.set_size(
                Size {
                    width: columns,
                    height: rows,
                },
                terminal.cell_pixels(),
            );
            false
        }
        Some(WindowSizeReport::Pixels {
            width,
            height,
        }) => {
            let cells = terminal.size();
            let cell_width = if width != 0 && cells.width != 0 {
                width / cells.width
            } else {
                0
            };
            let cell_height = if height != 0 && cells.height != 0 {
                height / cells.height
            } else {
                0
            };
            terminal.set_size(
                cells,
                Size {
                    width: cell_width,
                    height: cell_height,
                },
            );
            terminal.remove_flags(TtyFlags::WINSIZE_QUERY);
            true
        }
        None => {
            soma_platform::log_debug!(
                "{}: unrecognized window size sequence: {}",
                LogBytes::new(client_name),
                LogBytes::new(parameters),
            );
            return Err(Unparsed::NoMatch);
        }
    };
    Ok(Parsed {
        size,
        value: invalidate,
    })
}

/// Extended key input: `CSI 27;modifiers;key ~` or `CSI key;modifiers u`,
/// with the key as a number.
/// Port of `tty_keys_extended_key()`; `Partial` awaits framing and `NoMatch`
/// rejects a malformed form or invalid code point. Reads VERASE and logs the key;
/// character packing may intern Unicode but no terminal input is consumed.
fn tty_keys_extended_key(
    widths: &WidthTable,
    characters: &LoggedCharacterTable,
    terminal: &Tty,
    input: &[u8],
    client_name: &[u8],
) -> ParseResult<Key> {
    let Parsed {
        size,
        value: (parameters, final_byte),
    } = numeric_csi(input)?;
    let numbers = match final_byte {
        b'~' => scan_number_pair(parameters, b"27;").map(|(modifiers, number)| (number, modifiers)),
        b'u' => scan_number_pair(parameters, b""),
        _ => None,
    };
    let (number, modifiers) = numbers.ok_or(Unparsed::NoMatch)?;
    let erase = erase_character(terminal.saved_termios());
    let key = extended_key(widths, characters, number, modifiers, erase).ok_or(Unparsed::NoMatch)?;
    soma_platform::log_debug!(
        "{}: extended key {} is {:x} ({})",
        LogBytes::new(client_name),
        LogBytes::new(c_string_bytes(&input[..size])),
        u64::from(key),
        LogBytes::new(&key.name(characters, true)),
    );
    Ok(Parsed {
        size,
        value: key,
    })
}

/// The key an extended key report means. `number` is a code point, or the
/// erase character for backspace; `modifiers` is one more than xterm's
/// modifier bits. `None` for a code point that is no character.
/// Ports the conversion in `tty_keys_extended_key()`: normalizes backtab and
/// printable Shift-only keys after applying modifiers; Unicode packing may intern a character.
fn extended_key(
    widths: &WidthTable,
    characters: &LoggedCharacterTable,
    number: u32,
    modifiers: u32,
    erase: Option<u8>,
) -> Option<Key> {
    let mut key = if erase.is_some_and(|erase| number == u32::from(erase)) {
        Key::BSPACE
    } else {
        Key::from(u64::from(number))
    };
    // A code point past ASCII becomes the packed character Unicode keys hold.
    if key != Key::BSPACE && u64::from(key) & !0x7f != 0 {
        let character = Utf8Char::from_wide(widths, number)?;
        let (state, packed) = characters.pack_or_blank(&character);
        (state == Utf8DecodeStatus::UTF8_DONE).then_some(())?;
        key = Key::from(u64::from(packed));
    }
    if let Some(bits) = modifiers.checked_sub(1) {
        if bits & 1 != 0 {
            key |= KeyModifiers::SHIFT;
        }
        // Alt (2) and Meta (8) are both Meta.
        if bits & 2 != 0 {
            key |= KeyModifiers::META | KeyModifiers::IMPLIED_META;
        }
        if bits & 4 != 0 {
            key |= KeyModifiers::CTRL;
        }
        if bits & 8 != 0 {
            key |= KeyModifiers::META | KeyModifiers::IMPLIED_META;
        }
    }
    if key.base() == Key::from_char('\t') && key.has(KeyModifiers::SHIFT) {
        key = key
            .with_base(Key::BTAB)
            .without_modifiers(KeyModifiers::SHIFT);
    }
    // Shift alone on a printable character is dropped: in mode 2 some
    // terminals report S-a as A and some as S-A, and restoring a missing
    // Shift would need the keyboard layout.
    let only_key = u64::from(key.base());
    if ((0x21..0x7f).contains(&only_key) || key.is_unicode()) && key.modifiers() == KeyModifiers::SHIFT {
        key = key.without_modifiers(KeyModifiers::SHIFT);
    }
    Some(key)
}

/// What a mouse report says, before the tty's last position is added.
/// Decoded value from `tty_keys_mouse()`; owns zero-based coordinates and distinguishes
/// complete reports to discard from malformed or unfinished input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MouseReport {
    Event {
        x: u32,
        y: u32,
        button: u32,
        sgr_type: Option<u8>,
        sgr_button: u32,
    },
    /// A report tmux drops: off the top-left, or a wheel release PuTTY 0.63
    /// sends by mistake for a wheel press.
    Ignored,
}

/// A mouse report: `ESC [ M` and three bytes offset to be printable (the
/// UTF-8 variant is not supported), or SGR `ESC [ <` and three numbers
/// separated by `;` and ended by `M` (press) or `m` (release).
/// Ports framing from `tty_keys_mouse()` without updating history. `Partial`
/// needs more bytes; `NoMatch` is an unsupported or malformed encoding. Offscreen
/// coordinates and wheel releases produce a complete `Ignored` report.
fn parse_mouse(input: &[u8]) -> ParseResult<MouseReport> {
    // Step 1: validate the common CSI prefix before inspecting an encoding-specific payload.
    let rest = after_prefix(input, b"\x1b[")?;
    // Step 2: legacy reports use three fixed bytes; invalid offsets are complete reports to discard.
    if rest[0] == b'M' {
        let Some(&[button, x, y]) = input.get(3..6) else {
            return Err(Unparsed::Partial);
        };
        let (button, x, y) = (u32::from(button), u32::from(x), u32::from(y));
        let value = if button < MOUSE_PARAM_BTN_OFF || x < MOUSE_PARAM_POS_OFF || y < MOUSE_PARAM_POS_OFF {
            MouseReport::Ignored
        } else {
            MouseReport::Event {
                x: x - MOUSE_PARAM_POS_OFF,
                y: y - MOUSE_PARAM_POS_OFF,
                button: button - MOUSE_PARAM_BTN_OFF,
                sgr_type: None,
                sgr_button: 0,
            }
        };
        return Ok(Parsed {
            size: 6,
            value,
        });
    }
    if rest[0] != b'<' {
        return Err(Unparsed::NoMatch);
    }
    // Step 3: SGR reports scan three numbers, retaining release/wheel distinctions before normalization.
    let mut size = 3;
    let (sgr_button, _) = sgr_mouse_number(input, &mut size, b";")?;
    let (x, _) = sgr_mouse_number(input, &mut size, b";")?;
    let (y, sgr_type) = sgr_mouse_number(input, &mut size, b"Mm")?;
    let wheel = matches!(sgr_button & BUTTON_MASK, WHEEL_UP | WHEEL_DOWN);
    let value = if x < 1 || y < 1 || sgr_type == b'm' && wheel {
        MouseReport::Ignored
    } else {
        MouseReport::Event {
            x: x - 1,
            y: y - 1,
            // A release is button 3, as in the legacy encoding.
            button: if sgr_type == b'm' { 3 } else { sgr_button },
            sgr_type: Some(sgr_type),
            sgr_button,
        }
    };
    Ok(Parsed {
        size,
        value,
    })
}

/// The number of an SGR mouse report at `*position`, and which of
/// `terminators` ended it; `*position` moves past the terminator.
/// Ports numeric scanning from `tty_keys_mouse()`. The caller supplies a valid
/// start offset; `Partial` means exhausted input, and nondigits are `NoMatch`.
/// The cursor advances even on failure, and external numbers wrap as upstream unsigned integers.
fn sgr_mouse_number(input: &[u8], position: &mut usize, terminators: &[u8]) -> Result<(u32, u8), Unparsed> {
    let mut value: u32 = 0;
    loop {
        let &byte = input
            .get(*position)
            .ok_or(Unparsed::Partial)?;
        *position += 1;
        if terminators.contains(&byte) {
            return Ok((value, byte));
        }
        if !byte.is_ascii_digit() {
            return Err(Unparsed::NoMatch);
        }
        // Wraps like C: the terminal's digits are summed in an unsigned int.
        value = value
            .wrapping_mul(10)
            .wrapping_add(u32::from(byte - b'0'));
    }
}

/// A mouse report as the event it becomes, `None` for one to drop. The tty
/// remembers the event's position and button for the next report.
/// Ports the commit step of `tty_keys_mouse()`; requires a successfully parsed report
/// and its original input. Logs it, then updates history only for an accepted event.
fn tty_keys_mouse(
    last_x: &mut u32,
    last_y: &mut u32,
    last_button: &mut u32,
    input: &[u8],
    client_name: &[u8],
    report: Parsed<MouseReport>,
) -> Parsed<Option<MouseEvent>> {
    let Parsed {
        size,
        value,
    } = report;
    let encoding = if input[2] == b'<' { " (SGR)" } else { "" };
    soma_platform::log_debug!(
        "{}: mouse input{encoding}: {}",
        LogBytes::new(client_name),
        LogBytes::new(c_string_bytes(&input[..size])),
    );
    let MouseReport::Event {
        x,
        y,
        button,
        sgr_type,
        sgr_button,
    } = value
    else {
        return Parsed {
            size,
            value: None,
        };
    };
    let event = MouseEvent {
        x,
        y,
        button,
        last_x: *last_x,
        last_y: *last_y,
        last_button: *last_button,
        sgr_type,
        sgr_button,
        ..MouseEvent::default()
    };
    *last_x = x;
    *last_y = y;
    *last_button = button;
    Parsed {
        size,
        value: Some(event),
    }
}

/// The payload of an OSC 52 clipboard reply.
/// Borrows base64 bytes from terminal input until `tty_keys_clipboard()` decodes them;
/// mirrors the payload handled by upstream `tty_keys_clipboard()` without owning a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClipboardReply<'a> {
    /// The clipboard named before the data, or 0 unless exactly one was.
    selection: u8,
    /// The base64 data.
    data: &'a [u8],
}

/// An OSC 52 reply `ESC ] 52 ; selection ; data`; the value is `None` when it
/// carries no data.
/// Ports framing from `tty_keys_clipboard()` without effects; an unfinished reply
/// is `Partial`, a conflicting prefix is `NoMatch`, and decoded payload bytes still borrow input.
fn parse_clipboard(input: &[u8]) -> ParseResult<Option<ClipboardReply<'_>>> {
    let Parsed {
        size,
        value: string,
    } = string_reply(input, b"\x1b]52;", usize::MAX, true)?;
    // The ESC of an ST is no part of the payload; one before a BEL is.
    let payload = if input[size - 1] == BEL {
        string
    } else {
        &string[..string.len() - 1]
    };
    let selection = match payload {
        [selection, b';', ..] if *selection != b';' => *selection,
        _ => 0,
    };
    let reply = payload
        .iter()
        .position(|byte| *byte == b';')
        .map(|separator| &payload[separator + 1..])
        .filter(|data| !data.is_empty())
        .map(|data| ClipboardReply {
            selection,
            data,
        });
    Ok(Parsed {
        size,
        value: reply,
    })
}

/// Decodes an OSC 52 reply before any request callback can inspect terminal input.
/// Ports decoding from `tty_keys_clipboard()`. Incomplete or conflicting framing
/// propagates unchanged; empty or invalid base64 becomes a complete no-op action.
/// Valid data is owned for later callbacks; only a debug log is emitted here.
fn tty_keys_clipboard(input: &[u8]) -> ParseResult<ReplyAction> {
    let Parsed {
        size,
        value: reply,
    } = parse_clipboard(input)?;
    let Some(reply) = reply else {
        return Ok(Parsed {
            size,
            value: ReplyAction::None,
        });
    };
    // C decoded the data as a C string, so up to a NUL, into room for all of it.
    let capacity = reply
        .data
        .len()
        .div_ceil(4)
        * 3;
    // The shared decoder requires initialized output storage.
    let mut decoded = vec![0; capacity];
    let Some(length) = b64_pton(c_string_bytes(reply.data), &mut decoded) else {
        return Ok(Parsed {
            size,
            value: ReplyAction::None,
        });
    };
    decoded.truncate(length);
    soma_platform::log_debug!("tty_keys_clipboard: {}", LogBytes::new(c_string_bytes(&decoded)));
    Ok(Parsed {
        size,
        value: ReplyAction::Clipboard {
            bytes: decoded,
            selection: reply.selection,
        },
    })
}

/// The parameters of a device attributes reply: after `prefix`, up to the
/// first lowercase letter, which must be `c`. C copied them into 128 bytes.
/// Shared framing from `tty_keys_device_attributes()` / `tty_keys_device_attributes2()`.
/// Returns a borrowed payload; incomplete input is `Partial`, and a conflicting
/// prefix, wrong final byte or exhausted bound is `NoMatch`. No features are committed.
fn device_attributes_reply<'a>(input: &'a [u8], prefix: &[u8]) -> ParseResult<&'a [u8]> {
    const LIMIT: usize = 128;
    let rest = after_prefix(input, prefix)?;
    let Some(end) = rest
        .iter()
        .take(LIMIT)
        .position(u8::is_ascii_lowercase)
    else {
        return Err(if rest.len() < LIMIT {
            Unparsed::Partial
        } else {
            Unparsed::NoMatch
        });
    };
    if rest[end] != b'c' {
        return Err(Unparsed::NoMatch);
    }
    Ok(Parsed {
        size: prefix.len() + end + 1,
        value: &rest[..end],
    })
}

/// The numbers of device attributes as C kept them: up to 32 `;`-separated
/// fields of what was a C string (so up to a NUL), each the `strtoul` of the
/// whole field (else 0) narrowed to a signed char.
/// Ports conversion from upstream device-attribute handlers into an owned list;
/// malformed fields become zero without changing terminal state.
fn device_attribute_numbers(parameters: &[u8]) -> Vec<i8> {
    c_string_bytes(parameters)
        .split(|byte| *byte == b';')
        .take(32)
        .map(|field| strtoul_whole(field).map_or(0, |value| value as u8 as i8))
        .collect()
}

/// `strtoul(field, &end, 10)` when it converts all of `field`: white space, a
/// sign, then digits only. A value past `u64::MAX` saturates.
/// Returns `None` for missing digits or any unconverted byte; borrows input without effects.
fn strtoul_whole(field: &[u8]) -> Option<u64> {
    let start = field
        .iter()
        .position(|byte| !is_c_space(*byte))
        .unwrap_or(field.len());
    let (negative, digits) = match &field[start..] {
        [b'-', digits @ ..] => (true, digits),
        [b'+', digits @ ..] => (false, digits),
        digits => (false, digits),
    };
    if digits.is_empty()
        || !digits
            .iter()
            .all(u8::is_ascii_digit)
    {
        return None;
    }
    Some(match decimal_value(digits) {
        None => u64::MAX,
        // Wraps like C: strtoul negates in unsigned long.
        Some(magnitude) if negative => magnitude.wrapping_neg(),
        Some(magnitude) => magnitude,
    })
}

/// A primary device attributes reply `CSI ? … c`: the conformance level
/// (61 to 65) and the features it lists.
/// Port of `tty_keys_device_attributes()`; already received or malformed input is
/// `NoMatch`, incomplete input is `Partial`. Adds client features and logs only
/// after a complete reply; returns the received flag for the caller to commit.
fn tty_keys_device_attributes(
    terminal: &mut ClientTerminal,
    flags: TtyFlags,
    client_name: &[u8],
    input: &[u8],
) -> ParseResult<TtyFlags> {
    if flags.contains(TtyFlags::HAVE_DA) {
        return Err(Unparsed::NoMatch);
    }
    let Parsed {
        size,
        value: parameters,
    } = device_attributes_reply(input, b"\x1b[?")?;
    let numbers = device_attribute_numbers(parameters);
    if (61..=65).contains(&numbers[0]) {
        for &number in &numbers[1..] {
            soma_platform::log_debug!("{}: DA feature: {number}", LogBytes::new(client_name));
            let feature = match number {
                4 => b"sixel".as_slice(),
                21 => b"margins",
                28 => b"rectfill",
                52 => b"clipboard",
                _ => continue,
            };
            terminal.add_terminal_features(feature, b",");
        }
    }
    soma_platform::log_debug!(
        "{}: received primary DA {}",
        LogBytes::new(client_name),
        LogBytes::new(c_string_bytes(&input[..size])),
    );
    Ok(Parsed {
        size,
        value: TtyFlags::HAVE_DA,
    })
}

/// A secondary device attributes reply `CSI > … c`, whose first number
/// names a few terminals.
/// Port of `tty_keys_device_attributes2()`: complete replies apply terminal defaults
/// and log, leaving received-flag/output commit to the caller. Duplicate or malformed
/// input is `NoMatch`, and unfinished input is `Partial`.
fn tty_keys_device_attributes2(
    terminal: &mut ClientTerminal,
    flags: TtyFlags,
    client_name: &[u8],
    input: &[u8],
) -> ParseResult<TtyFlags> {
    if flags.contains(TtyFlags::HAVE_DA2) {
        return Err(Unparsed::NoMatch);
    }
    let Parsed {
        size,
        value: parameters,
    } = device_attributes_reply(input, b"\x1b[>")?;
    let name = match device_attribute_numbers(parameters)[0] as u8 {
        b'M' => Some("mintty"),
        b'T' => Some("tmux"),
        b'U' => Some("rxvt-unicode"),
        _ => None,
    };
    if let Some(name) = name {
        terminal.apply_default_features(name.as_bytes(), 0);
    }
    soma_platform::log_debug!(
        "{}: received secondary DA {}",
        LogBytes::new(client_name),
        LogBytes::new(c_string_bytes(&input[..size])),
    );
    Ok(Parsed {
        size,
        value: TtyFlags::HAVE_DA2,
    })
}

/// The version prefixes of extended device attributes replies tmux knows,
/// and the terminal each names. C compared "WezTerm " over 7 bytes, so the
/// space is not required there.
const EXTENDED_DEVICE_ATTRIBUTE_TERMINALS: [(&[u8], &str); 8] = [
    (b"iTerm2 ", "iTerm2"),
    (b"tmux ", "tmux"),
    (b"XTerm(", "XTerm"),
    (b"mintty ", "mintty"),
    (b"foot(", "foot"),
    (b"WezTerm", "WezTerm"),
    (b"ghostty ", "ghostty"),
    (b"Rio ", "Rio"),
];

/// An extended device attributes reply `DCS > | version ST`: the terminal's
/// name and version, which also becomes the client's terminal type.
/// Port of `tty_keys_extended_device_attributes()`: after complete bounded framing,
/// applies matching feature defaults, stores the raw terminal type and logs.
/// Returns the flag for later commit; duplicate/malformed input is `NoMatch`, incomplete input `Partial`.
fn tty_keys_extended_device_attributes(
    terminal: &mut ClientTerminal,
    flags: TtyFlags,
    client_name: &[u8],
    input: &[u8],
) -> ParseResult<TtyFlags> {
    if flags.contains(TtyFlags::HAVE_XDA) {
        return Err(Unparsed::NoMatch);
    }
    let Parsed {
        size,
        value: string,
    } = string_reply(input, b"\x1bP>|", REPLY_LIMIT, false)?;
    let version = reply_text(string);
    let name = EXTENDED_DEVICE_ATTRIBUTE_TERMINALS
        .iter()
        .find(|(prefix, _)| version.starts_with(prefix));
    if let Some((_, name)) = name {
        terminal.apply_default_features(name.as_bytes(), 0);
    }
    soma_platform::log_debug!(
        "{}: received extended DA {}",
        LogBytes::new(client_name),
        LogBytes::new(c_string_bytes(&input[..size])),
    );
    terminal.set_term_type(BString::from(version));
    Ok(Parsed {
        size,
        value: TtyFlags::HAVE_XDA,
    })
}

/// A reply to a foreground (OSC 10) or background (OSC 11) colour query,
/// stored in `foreground` or `background`. refresh-client passes the colours of a pane;
/// `flags` always belong to the client's terminal, and `client_name` is only used for logging.
/// Port of `tty_keys_colours()`; incomplete framing is `Partial`, empty/conflicting
/// or overlong input is `NoMatch`. A complete invalid colour is consumed without
/// effects; a valid colour updates its value and clears its wait flag, with optional logging.
pub fn tty_keys_colours(
    flags: &mut TtyFlags,
    input: &[u8],
    foreground: &mut Option<Colour>,
    background: &mut Option<Colour>,
    client_name: Option<&[u8]>,
) -> ParseResult<()> {
    // refresh-client may pass an empty reply; C read its NUL, which matches nothing.
    if input.is_empty() {
        return Err(Unparsed::NoMatch);
    }
    let is_foreground = input.get(3) != Some(&b'1');
    let prefix: &[u8] = if is_foreground { b"\x1b]10;" } else { b"\x1b]11;" };
    let Parsed {
        size,
        value: string,
    } = string_reply(input, prefix, REPLY_LIMIT, true)?;
    let complete = Ok(Parsed {
        size,
        value: (),
    });
    let Ok(colour) = Colour::parse_x11(reply_text(string)) else {
        return complete;
    };
    let which = if is_foreground { "fg" } else { "bg" };
    let name = colour.to_string();
    if let Some(client_name) = client_name {
        soma_platform::log_debug!(
            "{} {which} is {}",
            LogBytes::new(client_name),
            LogBytes::new(name.as_bytes()),
        );
    } else {
        soma_platform::log_debug!("{which} is {}", LogBytes::new(name.as_bytes()));
    }
    if is_foreground {
        *foreground = Some(colour);
        *flags &= !TtyFlags::WAIT_FOREGROUND;
    } else {
        *background = Some(colour);
        *flags &= !TtyFlags::WAIT_BACKGROUND;
    }
    complete
}

/// The index and colour of an OSC 4 reply `index;colour`: the index is C's
/// `strtol`, narrowed to an `int`, and must be 0 to 255.
/// Ports payload selection from `tty_keys_palette()`; `None` means no separator or
/// an out-of-range narrowed index. The colour bytes borrow input and are not parsed here.
fn palette_entry(text: &[u8]) -> Option<(i32, &[u8])> {
    let (value, rest) = strtol_prefix(text);
    let colour = rest.strip_prefix(b";")?;
    let index = value as i32;
    (0..=255)
        .contains(&index)
        .then_some((index, colour))
}

/// `strtol(text, &end, 10)`: the value, saturated at the `long` range, and
/// the bytes from `end`. Without digits that is 0 and all of `text`.
fn strtol_prefix(text: &[u8]) -> (i64, &[u8]) {
    let start = text
        .iter()
        .position(|byte| !is_c_space(*byte))
        .unwrap_or(text.len());
    let (negative, number) = match &text[start..] {
        [b'-', number @ ..] => (true, number),
        [b'+', number @ ..] => (false, number),
        number => (false, number),
    };
    let length = number
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if length == 0 {
        return (0, text);
    }
    let (digits, rest) = number.split_at(length);
    let value = match (negative, decimal_value(digits)) {
        (false, Some(magnitude)) => i64::try_from(magnitude).unwrap_or(i64::MAX),
        (true, Some(magnitude)) => 0i64
            .checked_sub_unsigned(magnitude)
            .unwrap_or(i64::MIN),
        (false, None) => i64::MAX,
        (true, None) => i64::MIN,
    };
    (value, rest)
}

/// A palette colour reply `OSC 4 ; index ; colour`, answering the pane that
/// asked.
/// Port of `tty_keys_palette()` without callbacks. `Partial` awaits framing;
/// conflicting/overlong framing or an invalid index is `NoMatch`. Empty payloads
/// and invalid colours are consumed as no-ops; a valid colour becomes an owned reply action.
fn tty_keys_palette(input: &[u8]) -> ParseResult<ReplyAction> {
    let Parsed {
        size,
        value: string,
    } = string_reply(input, b"\x1b]4;", REPLY_LIMIT, true)?;
    let complete = Ok(Parsed {
        size,
        value: ReplyAction::None,
    });
    // Unlike a lone ESC, which has no index, an empty reply is complete.
    if string.is_empty() {
        return complete;
    }
    let (index, colour) = palette_entry(reply_text(string)).ok_or(Unparsed::NoMatch)?;
    let Ok(colour) = Colour::parse_x11(colour) else {
        return complete;
    };
    Ok(Parsed {
        size,
        value: ReplyAction::Palette {
            index,
            colour,
        },
    })
}

/// The status of a DECRPM reply for synchronized output (mode 2026):
/// `CSI ? 2026 ; status $ y` with a status of 0 to 4.
/// Ports framing from `tty_keys_sync()` without effects; unfinished input is `Partial`
/// and a conflicting prefix, invalid status or wrong terminator is `NoMatch`.
fn parse_sync_mode(input: &[u8]) -> ParseResult<u8> {
    const PREFIX: &[u8] = b"\x1b[?2026;";
    let rest = after_prefix(input, PREFIX)?;
    let status = rest[0];
    if !(b'0'..=b'4').contains(&status) {
        return Err(Unparsed::NoMatch);
    }
    expect_bytes(&rest[1..], b"$y")?;
    Ok(Parsed {
        size: PREFIX.len() + 3,
        value: status - b'0',
    })
}

/// A synchronized output mode report: a set or reset mode (1 to 3) means the
/// terminal has the feature.
/// Port of `tty_keys_sync()`; duplicates/malformed input are `NoMatch`, unfinished
/// input is `Partial`. Complete supported replies add the client feature and all
/// complete replies log; the returned boolean requests later feature-output application.
fn tty_keys_sync(
    terminal: &mut ClientTerminal,
    flags: TtyFlags,
    client_name: &[u8],
    input: &[u8],
) -> ParseResult<bool> {
    if flags.contains(TtyFlags::HAVE_SYNC) {
        return Err(Unparsed::NoMatch);
    }
    let Parsed {
        size,
        value: status,
    } = parse_sync_mode(input)?;
    let supported = (1..=3).contains(&status);
    if supported {
        terminal.add_terminal_features(b"sync", b",");
    }
    soma_platform::log_debug!(
        "{}: received DECRPM {}",
        LogBytes::new(client_name),
        LogBytes::new(c_string_bytes(&input[..size])),
    );
    Ok(Parsed {
        size,
        value: supported,
    })
}

/// What the start of the tty's input comes to.
/// Prepared outcome of `tty_keys_next()`; owns the key/mouse value or consumed length,
/// while input stays in the terminal until dispatch finishes.
#[derive(Debug)]
enum NextKey {
    /// `size` bytes are one key, `Key::UNKNOWN` for a reply already handled;
    /// a mouse key comes with its event.
    Complete {
        size: usize,
        key: Key,
        mouse: MouseEvent,
        no_meta: bool,
    },
    /// `size` bytes are a mouse report to drop.
    Discard {
        size: usize,
    },
    /// The input may be the start of a longer sequence.
    Partial,
}

impl NextKey {
    /// `size` bytes of `key`, which carries no mouse event.
    /// Prepares the ordinary-key outcome of `tty_keys_next()` without consuming input.
    fn key(size: usize, key: Key) -> Self {
        Self::Complete {
            size,
            key,
            mouse: MouseEvent::default(),
            no_meta: key.has(KeyModifiers::IMPLIED_META)
                || matches!(
                    key,
                    Key::FOCUS_IN | Key::FOCUS_OUT | Key::REPORT_DARK_THEME | Key::REPORT_LIGHT_THEME
                ),
        }
    }
}

/// Selects the feature/size commit handler for a reply validated by `tty_keys_special`.
/// Mirrors the reply branches of `tty_keys_next()`; copies no terminal state itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyKind {
    /// DECRPM response describing support for synchronized-output mode 2026.
    Sync,
    /// Primary device attributes reporting terminal class and capabilities.
    Primary,
    /// Secondary device attributes reporting terminal identity and version.
    Secondary,
    /// Extended device attributes carrying the terminal's identification string.
    Extended,
    /// Window-size response reporting terminal cells or pixel dimensions.
    Size,
}

/// Bounded feature/size replies outlive the input borrow without a heap allocation.
/// Owns a validated prefix from `tty_keys_next()`; `len` fits the payload limit
/// plus eight framing bytes, so later commit need not retain the terminal borrow.
pub struct ReplyBytes {
    bytes: [u8; REPLY_LIMIT + 8],
    len: usize,
}

impl ReplyBytes {
    /// Copies a validated feature/size prefix for post-borrow commit.
    /// The caller must supply at most `REPLY_LIMIT + 8` bytes; unused storage is zero-filled.
    fn capture(input: &[u8]) -> Self {
        Self {
            // Prefixes and terminators fit the eight bytes beyond the reply parser's payload limit.
            bytes: array::from_fn(|index| {
                input
                    .get(index)
                    .copied()
                    .unwrap_or(0)
            }),
            len: input.len(),
        }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

/// Effects leave the input borrow before request callbacks, feature output or notifications run.
/// Owned commit data from the reply branches of `tty_keys_next()`; sequence
/// actions contain already validated bounded bytes and clipboard actions own decoded data.
pub enum ReplyAction {
    /// No deferred terminal or client effect is needed for this input.
    None,
    /// Delivers successfully decoded OSC 52 clipboard data after releasing the input borrow.
    Clipboard {
        /// Owned clipboard contents decoded from the reply's base64 payload.
        bytes: Vec<u8>,
        /// Single selection byte from the reply, or zero when no single selection was named.
        selection: u8,
    },
    /// Commits a validated discovery or size reply after releasing the input borrow.
    Sequence {
        /// Parser and terminal-state update selected for the captured reply.
        kind: ReplyKind,
        /// Terminal flags sampled when the reply was prepared.
        flags: TtyFlags,
        /// Owned validated sequence, including the framing needed by the commit parser.
        bytes: ReplyBytes,
    },
    /// Publishes reported default colours before running theme-related client effects.
    Colours {
        /// Updated query flags with the completed key timer cleared before commit.
        flags: TtyFlags,
        /// Latest reported foreground colour, or none if no report has supplied one.
        foreground: Option<Colour>,
        /// Latest reported background colour, or none if no report has supplied one.
        background: Option<Colour>,
    },
    /// Delivers an OSC 4 palette response to the pending input request.
    Palette {
        /// Terminal palette index in 0..=255 named by the response.
        index: i32,
        /// Colour value reported for the requested palette entry.
        colour: Colour,
    },
    /// Updates the terminal's last mouse position and button for subsequent reports.
    Mouse {
        /// Zero-based terminal column in cells.
        x: u32,
        /// Zero-based terminal row in cells.
        y: u32,
        /// Encoded mouse button state retained for decoding later release and motion reports.
        button: u32,
    },
}

impl ReplyAction {
    /// Prepares a handled-reply outcome and its owned effects without running callbacks.
    /// `NoMatch` lets the next parser try; `Partial` keeps waiting with no commit action.
    fn parsed(result: ParseResult<Self>) -> Option<(NextKey, Self)> {
        match result {
            Ok(Parsed {
                size,
                value,
            }) => Some((
                NextKey::Complete {
                    size,
                    key: Key::UNKNOWN,
                    mouse: MouseEvent::default(),
                    no_meta: true,
                },
                value,
            )),
            Err(Unparsed::Partial) => Some((NextKey::Partial, Self::None)),
            Err(Unparsed::NoMatch) => None,
        }
    }

    /// Captures a successfully validated feature/size reply for later commit.
    /// Successful sizes must fit `ReplyBytes` and the supplied input; parser
    /// failures keep their `Partial`/`NoMatch` outcome and capture no bytes.
    fn sequence<T>(
        kind: ReplyKind,
        flags: TtyFlags,
        input: &[u8],
        result: ParseResult<T>,
    ) -> Option<(NextKey, Self)> {
        Self::parsed(result.map(|parsed| Parsed {
            size: parsed.size,
            value: Self::Sequence {
                kind,
                flags,
                bytes: ReplyBytes::capture(&input[..parsed.size]),
            },
        }))
    }
}

/// Tries replies and value-carrying sequences in C's order without re-entering the registry.
/// Ports the special-sequence branches of `tty_keys_next()` for nonempty input.
/// `None` leaves ordinary-key decoding to the caller; partial input returns a waiting
/// outcome. Effects are prepared, not committed, and no callbacks run under this input borrow.
fn tty_keys_special(
    widths: &WidthTable,
    characters: &LoggedCharacterTable,
    tty: &Tty,
    input: &[u8],
    client_name: &[u8],
) -> Option<(NextKey, ReplyAction)> {
    // Step 1: query replies precede mouse/extended keys and prepare effects without committing them.
    if let Some(next) = tty_keys_query(tty, input) {
        return Some(next);
    }
    // Step 2: mouse reports retain their complete/ignored/partial distinction and last-button snapshot.
    let (mut x, mut y, mut button) = tty.last_mouse();
    let mouse =
        parse_mouse(input).map(|report| tty_keys_mouse(&mut x, &mut y, &mut button, input, client_name, report));
    match mouse {
        Ok(Parsed {
            size,
            value,
        }) => {
            let next = match value {
                Some(mouse) => NextKey::Complete {
                    size,
                    key: Key::MOUSE,
                    mouse,
                    no_meta: true,
                },
                None => NextKey::Discard {
                    size,
                },
            };
            return Some((
                next,
                ReplyAction::Mouse {
                    x,
                    y,
                    button,
                },
            ));
        }
        Err(Unparsed::Partial) => return Some((NextKey::Partial, ReplyAction::None)),
        Err(Unparsed::NoMatch) => {}
    }
    // Step 3: extended keys are the final value-carrying form before ordinary key-table decoding.
    match tty_keys_extended_key(widths, characters, tty, input, client_name) {
        Ok(Parsed {
            size,
            value,
        }) => Some((
            NextKey::Complete {
                size,
                key: value,
                mouse: MouseEvent::default(),
                no_meta: true,
            },
            ReplyAction::None,
        )),
        Err(Unparsed::Partial) => Some((NextKey::Partial, ReplyAction::None)),
        Err(Unparsed::NoMatch) => None,
    }
}

/// Query-reply phase of `tty_keys_next()` in the fixed upstream reply order.
/// `None` permits mouse/key decoding; partial replies wait without applying any terminal effects.
fn tty_keys_query(tty: &Tty, input: &[u8]) -> Option<(NextKey, ReplyAction)> {
    if let Some(next) = ReplyAction::parsed(tty_keys_clipboard(input)) {
        return Some(next);
    }
    let flags = tty.flags();
    if !flags.contains(TtyFlags::HAVE_SYNC)
        && let Some(next) = ReplyAction::sequence(ReplyKind::Sync, flags, input, parse_sync_mode(input))
    {
        return Some(next);
    }
    for (received, kind, prefix) in [
        (TtyFlags::HAVE_DA, ReplyKind::Primary, b"\x1b[?".as_slice()),
        (TtyFlags::HAVE_DA2, ReplyKind::Secondary, b"\x1b[>"),
    ] {
        if !flags.contains(received)
            && let Some(next) = ReplyAction::sequence(kind, flags, input, device_attributes_reply(input, prefix))
        {
            return Some(next);
        }
    }
    if !flags.contains(TtyFlags::HAVE_XDA)
        && let Some(next) = ReplyAction::sequence(
            ReplyKind::Extended,
            flags,
            input,
            string_reply(input, b"\x1bP>|", REPLY_LIMIT, false),
        )
    {
        return Some(next);
    }
    let mut colour_flags = flags;
    let (mut foreground, mut background) = tty.reported_colours();
    let colours = tty_keys_colours(&mut colour_flags, input, &mut foreground, &mut background, None);
    if let Some(next) = ReplyAction::parsed(colours.map(|parsed| Parsed {
        size: parsed.size,
        value: ReplyAction::Colours {
            flags: colour_flags,
            foreground,
            background,
        },
    })) {
        return Some(next);
    }
    if let Some(next) = ReplyAction::parsed(tty_keys_palette(input)) {
        return Some(next);
    }
    if flags.contains(TtyFlags::WINSIZE_QUERY) {
        let size = numeric_csi(input).and_then(|parsed| {
            let (parameters, final_byte) = parsed.value;
            if final_byte != b't' || parse_window_size(parameters).is_none() {
                return Err(Unparsed::NoMatch);
            }
            Ok(parsed)
        });
        if let Some(next) = ReplyAction::sequence(ReplyKind::Size, flags, input, size) {
            return Some(next);
        }
    }
    None
}

/// Tries the same reply, key-table and UTF-8 parsers with or without an Escape prefix.
/// No effects are committed while a sequence may still be part of a longer key.
fn tty_keys_next1(
    tables: (&WidthTable, &LoggedCharacterTable),
    tty: &mut Tty,
    offset: usize,
    expired: bool,
    client_name: &[u8],
) -> Option<(NextKey, ReplyAction)> {
    let (widths, characters) = tables;
    if let Some((next, action)) = tty_keys_special(widths, characters, tty, &tty.input()[offset..], client_name)
        && (!expired || !matches!(next, NextKey::Partial))
    {
        return Some((next, action));
    }
    let (trie, _, _, input) = tty.key_decoder_parts();
    match trie.tty_keys_lookup(tables, &input[offset..], expired, client_name) {
        Ok(Parsed {
            size,
            value: key,
        }) => Some((NextKey::key(size, key), ReplyAction::None)),
        Err(Unparsed::Partial) => Some((NextKey::Partial, ReplyAction::None)),
        Err(Unparsed::NoMatch) => None,
    }
}

/// Selects one key or reply, preserving an Escape before sequences with their own modifiers.
/// Expired partial replies fall through to the same ordinary-key lookup as other partial keys.
fn tty_keys_decode(
    tables: (&WidthTable, &LoggedCharacterTable),
    tty: &mut Tty,
    expired: bool,
    client_name: &[u8],
) -> (NextKey, ReplyAction) {
    if let Some(next) = tty_keys_next1(tables, tty, 0, expired, client_name) {
        return next;
    }
    if tty.input()[0] == ESC
        && tty
            .input()
            .len()
            > 1
        && let Some((next, action)) = tty_keys_next1(tables, tty, 1, expired, client_name)
    {
        match next {
            NextKey::Complete {
                no_meta: true,
                ..
            }
            | NextKey::Discard {
                ..
            } => {
                // The following sequence owns its Escape; deliver the preceding one separately.
                return (NextKey::key(1, Key::from_char('\u{1b}')), ReplyAction::None);
            }
            NextKey::Complete {
                size,
                key,
                ..
            } => {
                return (NextKey::key(size + 1, key | KeyModifiers::META), action);
            }
            NextKey::Partial => return (NextKey::Partial, ReplyAction::None),
        }
    }
    // Partial neither with nor without the escape, so the bytes go through
    // even before the key timer expires.
    let input = tty.input();
    let (size, key) = if input[0] == ESC && input.len() > 1 {
        (2, Key::from(u64::from(input[1])) | KeyModifiers::META)
    } else {
        (1, Key::from(u64::from(input[0])))
    };
    let erase = erase_character(tty.saved_termios());
    (NextKey::key(size, byte_key(key, erase, client_name)), ReplyAction::None)
}

/// A byte key as tmux names it: NUL is C-Space, the `erase` character is
/// BSpace, and other C0 codes without a key of their own are Ctrl keys, with
/// A to Z lowercased (so ^A is C-a). `client_name` is for the log.
/// Ports byte normalization from `tty_keys_next()`; only backspace recognition logs.
fn byte_key(key: Key, erase: Option<u8>, client_name: &[u8]) -> Key {
    let mut key = key;
    let meta = key.modifiers() & KeyModifiers::META;
    if key.base() == C0Control::C0_NUL.key() {
        key = Key::from_char(' ') | KeyModifiers::CTRL | meta;
    }
    if let Some(erase) = erase {
        let name = LogBytes::new(client_name);
        let erase = Key::from(u64::from(erase));
        if key == erase {
            soma_platform::log_debug!("{name}: key {:#x} is BSpace", u64::from(key), name = name);
            key = Key::BSPACE;
        }
        if key == erase | KeyModifiers::META {
            soma_platform::log_debug!("{name}: key {:#x} is M-BSpace", u64::from(key), name = name);
            key = Key::BSPACE | KeyModifiers::META;
        }
    }
    let only_key = u64::from(key.base());
    let own_key = [C0Control::C0_HT, C0Control::C0_CR, C0Control::C0_ESC]
        .iter()
        .any(|control| only_key == u64::from(control.key()));
    if only_key < 0x20 && !own_key {
        let mut character = only_key | 0x40;
        if (u64::from(b'A')..=u64::from(b'Z')).contains(&character) {
            character |= 0x20;
        }
        key = Key::from(character) | KeyModifiers::CTRL | (key.modifiers() & KeyModifiers::META);
    }
    key
}

/// Whether the key timer of a partial key has expired. A timer not yet
/// running starts: `escape-time` (at least 1ms), or at least 500ms while a
/// paste end may be arriving or a query is outstanding.
/// Ports the partial-key branch of `tty_keys_next()` / `tty_keys_callback()`.
/// An existing timer is only inspected; otherwise logs, arms the deadline and
/// sets `KEY_TIMER`, returning `false` so the caller retains the partial input.
fn tty_keys_timer_expired(
    terminal: &mut Tty,
    deadlines: &DeadlineState,
    input: &[u8],
    client_name: &[u8],
    input_requests_pending: bool,
    escape_time: i32,
) -> bool {
    if terminal
        .flags()
        .contains(TtyFlags::KEY_TIMER)
    {
        return terminal
            .native()
            .key_expired();
    }
    let name = LogBytes::new(client_name);
    // C keeps escape-time in an int: the low 32 bits of the option number.
    let mut delay = escape_time;
    if delay == 0 {
        delay = 1;
    }
    if terminal
        .flags()
        .contains(TtyFlags::BRACKET_PASTE)
        && is_partial_paste_end(input)
    {
        soma_platform::log_debug!("{name}: increasing delay (partial paste end)", name = name);
        delay = delay.max(500);
    }
    let flags = terminal.flags();
    let waiting = flags.intersects(TtyFlags::WAIT_FOREGROUND | TtyFlags::WAIT_BACKGROUND)
        || flags.intersects(TtyFlags::OSC52_QUERY | TtyFlags::WINSIZE_QUERY)
        || !flags.contains(TtyFlags::ALL_REQUESTS)
        || input_requests_pending;
    if waiting {
        soma_platform::log_debug!("{name}: increasing delay (active query)", name = name);
        delay = delay.max(500);
    }
    terminal.arm_deadline(deadlines, DeadlineKind::TtyKey, time::Duration::from_millis(delay as u64));
    terminal.insert_flags(TtyFlags::KEY_TIMER);
    false
}

/// Decoder tables and deadlines; callers lend terminal data only for each local decoding step.
pub struct TtyKeys<'a> {
    deadlines: &'a DeadlineState,
    widths: &'a WidthTable,
    characters: &'a LoggedCharacterTable,
}

/// One completed decode; its reply and key must be applied before draining `size` input bytes.
#[must_use]
pub struct DecodedTerminalStep {
    /// Number of leading terminal-input bytes to drain after all effects have been applied.
    pub size: usize,
    /// Owned terminal reply effects to commit before dispatching the key event.
    pub reply: ReplyAction,
    /// Decoded key or mouse event, absent for handled replies or discarded input.
    pub event: Option<TerminalKeyInput>,
}

/// A decode awaiting timeout policy or completion; its private fields keep parser outcomes paired.
pub struct PreparedTerminalKey {
    next: NextKey,
    reply: ReplyAction,
}

impl PreparedTerminalKey {
    /// Only partial input needs the caller's live escape-time and pending-request facts.
    pub fn is_partial(&self) -> bool {
        matches!(self.next, NextKey::Partial)
    }
}

/// Local reply commits leave output and the later received-flag commit to the server.
#[must_use]
pub enum TerminalSequenceCommit {
    /// Applies any discovered feature output before marking the reply as received.
    Features {
        /// Whether the caller must apply the terminal's newly discovered features.
        update: bool,
        /// HAVE_* flags to set only after feature output has completed.
        received: TtyFlags,
    },
    /// Finishes a size report without marking a device-attribute reply as received.
    Size {
        /// Whether changed dimensions require the terminal's drawing cache to be invalidated.
        invalidate: bool,
    },
}

impl<'a> TtyKeys<'a> {
    /// Assembles live decoder inputs without borrowing terminal state.
    pub fn new(
        deadlines: &'a DeadlineState,
        widths: &'a WidthTable,
        characters: &'a LoggedCharacterTable,
    ) -> Self {
        Self {
            deadlines,
            widths,
            characters,
        }
    }

    /// Commits only terminal-owned device/size facts, never output or client effects.
    ///
    /// # Panics
    /// The owned bytes must still satisfy the already validated parser for `kind`.
    pub fn apply_sequence_reply(
        terminal: &mut ClientTerminal,
        kind: ReplyKind,
        flags: TtyFlags,
        bytes: ReplyBytes,
        name: &[u8],
    ) -> TerminalSequenceCommit {
        let bytes = bytes.as_bytes();
        let received = match kind {
            ReplyKind::Sync => {
                let reply = tty_keys_sync(terminal, flags, name, bytes).expect("prepared sync reply");
                return TerminalSequenceCommit::Features {
                    update: reply.value,
                    received: TtyFlags::HAVE_SYNC,
                };
            }
            ReplyKind::Primary | ReplyKind::Secondary | ReplyKind::Extended => {
                let reply = match kind {
                    ReplyKind::Primary => tty_keys_device_attributes(terminal, flags, name, bytes),
                    ReplyKind::Secondary => tty_keys_device_attributes2(terminal, flags, name, bytes),
                    _ => tty_keys_extended_device_attributes(terminal, flags, name, bytes),
                }
                .expect("prepared device attributes reply");
                reply.value
            }
            ReplyKind::Size => {
                let reply =
                    apply_window_size_report(terminal.tty_mut(), bytes, name).expect("prepared size reply");
                return TerminalSequenceCommit::Size {
                    invalidate: reply.value,
                };
            }
        };
        TerminalSequenceCommit::Features {
            update: true,
            received,
        }
    }

    /// Preparation phase of `tty_keys_next()`; no session discards input without applying terminal replies.
    pub fn prepare_key(&self, tty: &mut Tty, name: &[u8], has_session: bool) -> Option<PreparedTerminalKey> {
        let input = tty.input();
        if input.is_empty() {
            return None;
        }
        soma_platform::log_debug!(
            "{}: keys are {} ({})",
            LogBytes::new(name),
            input.len(),
            LogBytes::new(c_string_bytes(input))
        );
        if !has_session {
            soma_platform::log_debug!("{}: discard keys with no session", LogBytes::new(name));
            let size = input.len();
            tty.cancel_deadline(self.deadlines, DeadlineKind::TtyKey);
            tty.remove_flags(TtyFlags::KEY_TIMER);
            return Some(PreparedTerminalKey {
                next: NextKey::Discard {
                    size,
                },
                reply: ReplyAction::None,
            });
        }
        let (next, reply) = tty_keys_decode((self.widths, self.characters), tty, false, name);
        Some(PreparedTerminalKey {
            next,
            reply,
        })
    }

    /// Partial-key phase of `tty_keys_next()`; preserves the paste/query minimum delay and decoder retry order.
    /// Returns `None` while waiting, retaining undecoded input for re-entry.
    pub fn expire_partial_key(
        &self,
        tty: &mut Tty,
        name: &[u8],
        input_requests_pending: bool,
        escape_time: i32,
    ) -> Option<PreparedTerminalKey> {
        let partial_paste = is_partial_paste_end(tty.input());
        soma_platform::log_debug!(
            "{}: partial key {}",
            LogBytes::new(name),
            LogBytes::new(c_string_bytes(tty.input()))
        );
        // Only the paste-end prefix is needed by the timer; keep the input in place for re-entry.
        let input: &[u8] = if partial_paste { b"\x1b[201" } else { b"" };
        if !tty_keys_timer_expired(tty, self.deadlines, input, name, input_requests_pending, escape_time) {
            return None;
        }
        let (next, reply) = tty_keys_decode((self.widths, self.characters), tty, true, name);
        Some(PreparedTerminalKey {
            next,
            reply,
        })
    }

    /// Completion phase of `tty_keys_next()` before reply/key callbacks; owns event bytes but does not drain input.
    /// Cancels the key timer and commits paste state at the original point under one mutable client borrow.
    ///
    /// # Panics
    /// `next` must be complete/discarded with a validated length within the current input, never partial.
    pub fn take_key(&self, tty: &mut Tty, prepared: PreparedTerminalKey, name: &[u8]) -> DecodedTerminalStep {
        let (size, event) = match prepared.next {
            NextKey::Complete {
                size,
                key,
                mouse,
                ..
            } => {
                let sequence = &tty.input()[..size];
                soma_platform::log_debug!(
                    "{}: complete key {} {:#x}",
                    LogBytes::new(name),
                    LogBytes::new(c_string_bytes(sequence)),
                    u64::from(key)
                );
                let event = (key != Key::UNKNOWN).then(|| TerminalKeyInput::new(key, mouse, sequence.into()));
                tty.cancel_deadline(self.deadlines, DeadlineKind::TtyKey);
                tty.remove_flags(TtyFlags::KEY_TIMER);
                if key.base() == Key::PASTE_START {
                    tty.insert_flags(TtyFlags::BRACKET_PASTE);
                } else if key.base() == Key::PASTE_END {
                    tty.remove_flags(TtyFlags::BRACKET_PASTE);
                }
                (size, event)
            }
            NextKey::Discard {
                size,
            } => {
                soma_platform::log_debug!(
                    "{}: discard key {} {:#x}",
                    LogBytes::new(name),
                    LogBytes::new(c_string_bytes(&tty.input()[..size])),
                    u64::from(Key::MOUSE)
                );
                tty.cancel_deadline(self.deadlines, DeadlineKind::TtyKey);
                tty.remove_flags(TtyFlags::KEY_TIMER);
                (size, None)
            }
            NextKey::Partial => unreachable!("expired plain key cannot be partial"),
        };
        let mut reply = prepared.reply;
        // Applying a pre-decoding colour snapshot must not restart the completed key's timer.
        if let ReplyAction::Colours {
            flags,
            ..
        } = &mut reply
        {
            flags.remove(TtyFlags::KEY_TIMER);
        }
        DecodedTerminalStep {
            size,
            reply,
            event,
        }
    }
}

#[cfg(test)]
mod tests {
    mod codepoint_boundaries {
        use super::super::*;

        /// Given extended key reports, when decoded, then glibc's 1–6 byte range is retained.
        #[test]
        fn extended_keys_keep_the_signed_wide_character_limit() {
            // Given
            let widths = WidthTable::default();
            let characters = LoggedCharacterTable::default();
            let cases: &[(u32, &[u8])] = &[
                (0x10ffff, b"\xf4\x8f\xbf\xbf"),
                (0x110000, b"\xf4\x90\x80\x80"),
                (0x1fffff, b"\xf7\xbf\xbf\xbf"),
                (0x200000, b"\xf8\x88\x80\x80\x80"),
                (0x3ffffff, b"\xfb\xbf\xbf\xbf\xbf"),
                (0x4000000, b"\xfc\x84\x80\x80\x80\x80"),
                (0x7fffffff, b"\xfd\xbf\xbf\xbf\xbf\xbf"),
            ];
            for &(number, bytes) in cases {
                // When
                let key =
                    extended_key(&widths, &characters, number, 1, None).expect("valid extended code point");
                // Then
                assert_eq!(
                    characters
                        .unpack(u64::from(key) as u32)
                        .as_bytes(),
                    bytes,
                    "U+{number:X}"
                );
            }
            // When / Then
            for number in [0xd800, 0xdfff, 0x80000000, u32::MAX] {
                assert!(extended_key(&widths, &characters, number, 1, None).is_none(), "U+{number:X}");
            }
            assert_eq!(extended_key(&widths, &characters, 0x7f, 1, Some(0x7f)), Some(Key::BSPACE));
        }
    }

    use super::*;

    mod input_dispatch {
        use super::*;
        use crate::test_fixtures::TtyFixture;

        /// Given an unknown decoded key, when dispatched, then no client action consumes it.
        #[test]
        fn unknown_keys_leave_terminal_input_untouched() {
            // Given
            let fixture = TtyFixture::new();
            fixture.with_tty(|tty| tty.feed_input(b"pending"));
            // When
            fixture.with_tty(|tty| {
                let prepared = PreparedTerminalKey {
                    next: NextKey::key(0, Key::UNKNOWN),
                    reply: ReplyAction::None,
                };
                let step = fixture
                    .keys()
                    .take_key(tty, prepared, b"unknown");
                assert!(
                    step.event
                        .is_none()
                );
            });
            // Then
            fixture.with_tty(|tty| assert_eq!(tty.input(), b"pending"));
        }

        /// Given a queued clipboard query, when invalid base64 arrives, then the query remains outstanding.
        #[test]
        fn malformed_clipboard_keeps_the_query_pending() {
            // Given
            let fixture = TtyFixture::new();
            fixture.with_tty(|tty| tty.insert_flags(TtyFlags::OSC52_QUERY));
            // When
            let parsed = tty_keys_clipboard(b"\x1b]52;c;!\x07");
            // Then
            assert_eq!(
                parsed.map(|reply| reply.size),
                Ok(b"\x1b]52;c;!\x07".len()),
                "complete malformed reply is consumed"
            );
            assert!(
                fixture.with_tty(|tty| tty
                    .flags()
                    .contains(TtyFlags::OSC52_QUERY)),
                "invalid base64 cannot finish the query"
            );
        }
    }

    mod escape_sequences {
        use soma_kernel::colour::colour::Colour;
        use soma_kernel::key::key::{Key, KeyModifiers};

        use super::{NextKey, ReplyAction, ReplyKind, tty_keys_decode};
        use crate::client_tty::tty::{Tty, TtyFlags};
        use crate::keys::key_trie::KeyTrie;
        use crate::term::TermCaps;
        use crate::test_fixtures::TtyFixture;

        #[test]
        fn complete_mouse_and_paste_sequences_commit_only_after_the_preceding_escape() {
            let fixture = TtyFixture::new();
            let term = TermCaps::new(b"input-state", None);
            let globals = fixture.globals();
            let user_keys = globals
                .global_options()
                .borrow()
                .array_items(b"user-keys");
            fixture.with_tty(|tty| {
                tty.replace_key_trie(KeyTrie::for_terminal(fixture.characters(), user_keys, &term));
            });
            let complete_next = || {
                fixture.with_tty(|tty| {
                    let keys = fixture.keys();
                    let prepared = keys
                        .prepare_key(tty, b"input-state", true)
                        .unwrap();
                    assert!(!prepared.is_partial());
                    let step = keys.take_key(tty, prepared, b"input-state");
                    match step.reply {
                        ReplyAction::Mouse {
                            x,
                            y,
                            button,
                        } => tty.record_mouse(x, y, button),
                        ReplyAction::None => {}
                        _ => panic!("unexpected reply for mouse or paste sequence"),
                    }
                    tty.key_decoder_parts()
                        .3
                        .drain(..step.size);
                });
            };
            for (report, expected_mouse, expected_paste) in [
                (b"\x1b[<35;3;3M".as_slice(), (2, 2, 35), false),
                (b"\x1b[<64;3;3m", (4, 7, 1), false),
                (b"\x1b[200~", (4, 7, 1), true),
            ] {
                fixture.with_tty(|tty| {
                    tty.record_mouse(4, 7, 1);
                    tty.insert_flags(TtyFlags::KEY_TIMER);
                    tty.feed_input(&[b"\x1b".as_slice(), report].concat());
                });
                complete_next();
                fixture.with_tty(|tty| {
                    assert_eq!(tty.input(), report);
                    assert_eq!(tty.last_mouse(), (4, 7, 1));
                    assert!(
                        !tty.flags()
                            .contains(TtyFlags::BRACKET_PASTE)
                    );
                    tty.insert_flags(TtyFlags::KEY_TIMER);
                });
                complete_next();
                fixture.with_tty(|tty| {
                    assert!(
                        tty.input()
                            .is_empty()
                    );
                    assert_eq!(tty.last_mouse(), expected_mouse);
                    assert_eq!(
                        tty.flags()
                            .contains(TtyFlags::BRACKET_PASTE),
                        expected_paste
                    );
                    assert!(
                        !tty.flags()
                            .contains(TtyFlags::KEY_TIMER)
                    );
                });
            }
        }

        #[test]
        fn reports_keep_their_escape_at_every_split() {
            let fixture = TtyFixture::new();
            let mux = &fixture;
            let emulator = &fixture;
            let term = TermCaps::new(b"replies", None);
            let mut tty = Tty::new();
            let globals = mux.globals();
            let user_keys = globals
                .global_options()
                .borrow()
                .array_items(b"user-keys");
            tty.replace_key_trie(KeyTrie::for_terminal(emulator.characters(), user_keys, &term));
            let flags = TtyFlags::WINSIZE_QUERY | TtyFlags::WAIT_FOREGROUND | TtyFlags::WAIT_BACKGROUND;
            tty.insert_flags(flags);
            tty.record_mouse(4, 7, 1);
            let reports = [
                (b"\x1b[?65;4;21;28;52c".as_slice(), Key::UNKNOWN),
                (b"\x1b[>85;1;0c", Key::UNKNOWN),
                (b"\x1bP>|ReplyTest\x1b\\", Key::UNKNOWN),
                (b"\x1b[?2026;2$y", Key::UNKNOWN),
                (b"\x1b[8;17;61t", Key::UNKNOWN),
                (b"\x1b[4;480;800t", Key::UNKNOWN),
                (b"\x1b]11;rgb:ffff/ffff/ffff\x1b\\", Key::UNKNOWN),
                (b"\x1b]10;rgb:0000/0000/0000\x07", Key::UNKNOWN),
                (b"\x1b]4;1;rgb:ffff/0000/0000\x1b\\", Key::UNKNOWN),
                (b"\x1b]52;c;dGVzdA==\x07", Key::UNKNOWN),
                (b"\x1b[I", Key::FOCUS_IN),
                (b"\x1b[O", Key::FOCUS_OUT),
                (b"\x1b[?997;1n", Key::REPORT_DARK_THEME),
                (b"\x1b[?997;2n", Key::REPORT_LIGHT_THEME),
                (b"\x1b[<35;3;3M", Key::MOUSE),
                (b"\x1b[<0;3;3M", Key::MOUSE),
                (b"\x1b[<0;3;3m", Key::MOUSE),
                (b"\x1b[<64;3;3M", Key::MOUSE),
                (b"\x1b[MC##", Key::MOUSE),
                (b"\x1b[M ##", Key::MOUSE),
                (b"\x1b[97;5u", Key::from_char('a') | KeyModifiers::CTRL),
                (b"\x1b[27;5;97~", Key::from_char('a') | KeyModifiers::CTRL),
                (
                    b"\x1b[97;7u",
                    Key::from_char('a') | KeyModifiers::CTRL | KeyModifiers::META | KeyModifiers::IMPLIED_META,
                ),
                (b"\x1b[200~", Key::PASTE_START | KeyModifiers::IMPLIED_META),
                (b"\x1b[201~", Key::PASTE_END | KeyModifiers::IMPLIED_META),
            ];
            for (report, expected_key) in reports {
                for prefixed in [false, true] {
                    let wire = if prefixed {
                        [b"\x1b".as_slice(), report].concat()
                    } else {
                        report.to_vec()
                    };
                    for cut in 1..wire.len() {
                        tty.key_decoder_parts()
                            .3
                            .clear();
                        tty.feed_input(&wire[..cut]);
                        let (next, action) =
                            tty_keys_decode((mux.widths(), emulator.characters()), &mut tty, false, b"split");
                        assert!(matches!(next, NextKey::Partial), "{wire:?} split at {cut}: {next:?}");
                        assert!(matches!(action, ReplyAction::None), "partial effect at {cut}");
                        assert_eq!(tty.flags(), flags);
                        assert_eq!(tty.last_mouse(), (4, 7, 1));
                        assert_eq!(tty.reported_colours(), (None, None));
                    }
                    tty.key_decoder_parts()
                        .3
                        .clear();
                    tty.feed_input(&wire);
                    if prefixed {
                        let (next, action) =
                            tty_keys_decode((mux.widths(), emulator.characters()), &mut tty, false, b"escape");
                        assert!(
                            matches!(next, NextKey::Complete { size: 1, key, .. } if key == Key::from_char('\u{1b}')),
                            "{wire:?}: {next:?}"
                        );
                        assert!(matches!(action, ReplyAction::None));
                        tty.key_decoder_parts()
                            .3
                            .drain(..1);
                    }
                    for expired in [false, true] {
                        let (next, _) = tty_keys_decode(
                            (mux.widths(), emulator.characters()),
                            &mut tty,
                            expired,
                            b"complete",
                        );
                        assert!(
                            matches!(next, NextKey::Complete { size, key, no_meta: true, .. } if size == report.len() && key == expected_key),
                            "{wire:?}: {next:?}"
                        );
                        assert_eq!(tty.flags(), flags);
                        assert_eq!(tty.last_mouse(), (4, 7, 1));
                        assert_eq!(tty.reported_colours(), (None, None));
                    }
                }
            }
        }

        #[test]
        fn ordinary_meta_keys_and_expired_prefixes_keep_the_c_fallback() {
            let fixture = TtyFixture::new();
            let mux = &fixture;
            let emulator = &fixture;
            let mut term = TermCaps::new(b"keys", None);
            term.apply(b"kdch1=\\E[3~", true);
            let mut tty = Tty::new();
            let globals = mux.globals();
            let user_keys = globals
                .global_options()
                .borrow()
                .array_items(b"user-keys");
            tty.replace_key_trie(KeyTrie::for_terminal(emulator.characters(), user_keys, &term));
            for (wire, size, key) in [
                (b"\x1b\x1b".as_slice(), 2, Key::from_char('\u{1b}') | KeyModifiers::META),
                (b"\x1b]", 2, Key::from_char(']') | KeyModifiers::META),
                (b"\x1bO", 2, Key::from_char('O') | KeyModifiers::META),
                (b"\x1ba", 2, Key::from_char('a') | KeyModifiers::META),
                (b"\x1b\x1b[A", 4, Key::UP | KeyModifiers::META | KeyModifiers::CURSOR),
                (b"\x1b\x1b[3~", 5, Key::DC | KeyModifiers::META),
                (b"\x1b\x1b[", 2, Key::from_char('\u{1b}') | KeyModifiers::META),
                (b"\x1b[?2026;2$", 2, Key::from_char('[') | KeyModifiers::META),
                (b"\x1b[?2026;5$y", 2, Key::from_char('[') | KeyModifiers::META),
            ] {
                tty.key_decoder_parts()
                    .3
                    .clear();
                tty.feed_input(wire);
                let (next, action) =
                    tty_keys_decode((mux.widths(), emulator.characters()), &mut tty, true, b"expired");
                assert!(
                    matches!(next, NextKey::Complete { size: actual_size, key: actual_key, .. } if actual_size == size && actual_key == key),
                    "{wire:?}: {next:?}"
                );
                assert!(matches!(action, ReplyAction::None));
            }
            term.apply(b"kdch1@", true);
            let user_keys = globals
                .global_options()
                .borrow()
                .array_items(b"user-keys");
            tty.replace_key_trie(KeyTrie::for_terminal(emulator.characters(), user_keys, &term));
            tty.key_decoder_parts()
                .3
                .clear();
            tty.feed_input(b"\x1b\x1b[3~");
            let (next, action) =
                tty_keys_decode((mux.widths(), emulator.characters()), &mut tty, true, b"missing");
            assert!(
                matches!(next, NextKey::Complete { size: 2, key, .. } if key == Key::from_char('\u{1b}') | KeyModifiers::META)
            );
            assert!(matches!(action, ReplyAction::None));
        }

        #[test]
        fn discarded_mouse_reports_preserve_escape_and_mouse_history() {
            let fixture = TtyFixture::new();
            let mux = &fixture;
            let emulator = &fixture;
            let term = TermCaps::new(b"mouse", None);
            let mut tty = Tty::new();
            let globals = mux.globals();
            let user_keys = globals
                .global_options()
                .borrow()
                .array_items(b"user-keys");
            tty.replace_key_trie(KeyTrie::for_terminal(emulator.characters(), user_keys, &term));
            tty.record_mouse(4, 7, 1);
            for report in [b"\x1b[<35;0;3M".as_slice(), b"\x1b[<64;3;3m"] {
                tty.key_decoder_parts()
                    .3
                    .clear();
                tty.feed_input(&[b"\x1b".as_slice(), report].concat());
                let (next, action) =
                    tty_keys_decode((mux.widths(), emulator.characters()), &mut tty, false, b"ignored");
                assert!(
                    matches!(next, NextKey::Complete { size: 1, key, .. } if key == Key::from_char('\u{1b}'))
                );
                assert!(matches!(action, ReplyAction::None));
                tty.key_decoder_parts()
                    .3
                    .drain(..1);
                let (next, _) =
                    tty_keys_decode((mux.widths(), emulator.characters()), &mut tty, false, b"ignored");
                assert!(matches!(next, NextKey::Discard { size } if size == report.len()));
                assert_eq!(tty.last_mouse(), (4, 7, 1));
            }
        }

        #[test]
        fn reply_payloads_are_owned_without_committing_terminal_state() {
            let fixture = TtyFixture::new();
            let mux = &fixture;
            let emulator = &fixture;
            let mut tty = Tty::new();
            for (wire, kind) in [
                (b"\x1b[?65;4;21;28;52c".as_slice(), ReplyKind::Primary),
                (b"\x1b[>85;1;0c", ReplyKind::Secondary),
                (b"\x1bP>|ReplyTest\x1b\\", ReplyKind::Extended),
                (b"\x1b[?2026;2$y", ReplyKind::Sync),
            ] {
                tty.key_decoder_parts()
                    .3
                    .clear();
                tty.feed_input(wire);
                let (_, action) =
                    tty_keys_decode((mux.widths(), emulator.characters()), &mut tty, false, b"payload");
                let ReplyAction::Sequence {
                    kind: actual,
                    bytes,
                    ..
                } = action
                else {
                    panic!("sequence reply")
                };
                assert_eq!(actual, kind);
                assert_eq!(bytes.as_bytes(), wire);
                assert!(
                    tty.flags()
                        .is_empty()
                );
            }
            tty.key_decoder_parts()
                .3
                .clear();
            tty.feed_input(b"\x1b]52;c;dGVzdA==\x07");
            let (_, action) =
                tty_keys_decode((mux.widths(), emulator.characters()), &mut tty, false, b"clipboard");
            let ReplyAction::Clipboard {
                bytes,
                selection,
            } = action
            else {
                panic!("clipboard reply")
            };
            assert_eq!(bytes, b"test");
            assert_eq!(selection, b'c');
            tty.key_decoder_parts()
                .3
                .clear();
            tty.feed_input(b"\x1b]4;1;rgb:ffff/0000/0000\x1b\\");
            let (_, action) =
                tty_keys_decode((mux.widths(), emulator.characters()), &mut tty, false, b"palette");
            assert!(matches!(
                action,
                ReplyAction::Palette {
                    index: 1,
                    colour: Colour::Rgb(255, 0, 0)
                }
            ));
        }
    }

    mod reported_state {
        use super::*;

        /// Given a size query, when its character and pixel replies arrive, then only the pixel reply ends it.
        #[test]
        fn pixel_reply_finishes_the_size_query() {
            // Given
            let mut terminal = Tty::new();
            terminal.insert_flags(TtyFlags::WINSIZE_QUERY);
            // When
            apply_window_size_report(&mut terminal, b"\x1b[8;24;80t", b"size-test").unwrap();
            // Then
            assert_eq!(
                terminal.size(),
                Size {
                    width: 80,
                    height: 24
                }
            );
            assert!(
                terminal
                    .flags()
                    .contains(TtyFlags::WINSIZE_QUERY)
            );
            // When
            apply_window_size_report(&mut terminal, b"\x1b[4;600;800t", b"size-test").unwrap();
            // Then
            assert_eq!(
                terminal.cell_pixels(),
                Size {
                    width: 10,
                    height: 25
                }
            );
            assert!(
                !terminal
                    .flags()
                    .contains(TtyFlags::WINSIZE_QUERY)
            );
        }

        /// Given pending colour queries, when a report is partial or invalid, then the colours and waits survive.
        #[test]
        fn incomplete_colours_do_not_finish_queries() {
            // Given
            let mut flags = TtyFlags::WAIT_FOREGROUND | TtyFlags::WAIT_BACKGROUND;
            let (mut foreground, mut background) = (None, None);
            // When / Then
            for (input, expected) in [
                (b"\x1b]10;rgb:ff/".as_slice(), Err(Unparsed::Partial)),
                (b"".as_slice(), Err(Unparsed::NoMatch)),
                (
                    b"\x1b]10;invalid\x07".as_slice(),
                    Ok(Parsed {
                        size: 13,
                        value: (),
                    }),
                ),
            ] {
                assert_eq!(
                    tty_keys_colours(&mut flags, input, &mut foreground, &mut background, None),
                    expected,
                    "report {input:?}"
                );
                assert_eq!((foreground, background), (None, None), "report {input:?}");
                assert_eq!(flags, TtyFlags::WAIT_FOREGROUND | TtyFlags::WAIT_BACKGROUND);
            }
        }
    }

    mod feature_replies {
        use super::*;
        use crate::features::tty_get_features;

        /// Given a primary report, when client features are committed, then terminal output is left to dispatch.
        #[test]
        fn primary_features_commit_without_a_terminal_borrow() {
            // Given
            let mut terminal = ClientTerminal::new();
            // When
            let reply =
                tty_keys_device_attributes(&mut terminal, TtyFlags::empty(), b"primary", b"\x1b[?64;21;28;52c");
            // Then
            assert_eq!(reply.map(|reply| reply.size), Ok(15), "primary report {reply:?}");
            let features = tty_get_features(terminal.term_features());
            for name in [b"margins".as_slice(), b"rectfill", b"clipboard"] {
                assert!(
                    features
                        .as_slice()
                        .split(|byte| *byte == b',')
                        .any(|feature| feature == name),
                    "missing {name:?} in {features:?}"
                );
            }
            assert!(
                !terminal
                    .tty()
                    .flags()
                    .contains(TtyFlags::HAVE_DA),
                "dispatch owns the received flag"
            );
        }

        /// Given a fragmented sync report, when parsed, then no feature is committed before its final byte.
        #[test]
        fn partial_sync_reports_do_not_enable_the_feature() {
            // Given
            let mut terminal = ClientTerminal::new();
            // When
            let partial = tty_keys_sync(&mut terminal, TtyFlags::empty(), b"sync", b"\x1b[?2026;2$");
            // Then
            assert_eq!(partial, Err(Unparsed::Partial), "partial report {partial:?}");
            assert!(
                terminal
                    .term_features()
                    .is_empty(),
                "partial sync must not add features"
            );
            let supported = tty_keys_sync(&mut terminal, TtyFlags::empty(), b"sync", b"\x1b[?2026;2$y").unwrap();
            assert!(supported.value, "status 2 requires feature output");
            assert_eq!(tty_get_features(terminal.term_features()), b"sync");
        }

        /// Given an unsupported or already received sync report, when parsed, then feature output is not requested.
        #[test]
        fn unsupported_and_duplicate_sync_reports_do_not_reapply_features() {
            // Given
            let mut terminal = ClientTerminal::new();
            // When
            let unsupported =
                tty_keys_sync(&mut terminal, TtyFlags::empty(), b"sync", b"\x1b[?2026;0$y").unwrap();
            let duplicate = tty_keys_sync(&mut terminal, TtyFlags::HAVE_SYNC, b"sync", b"\x1b[?2026;2$y");
            // Then
            assert!(!unsupported.value, "status 0 must not request feature output");
            assert_eq!(duplicate, Err(Unparsed::NoMatch), "duplicate report {duplicate:?}");
            assert!(
                terminal
                    .term_features()
                    .is_empty(),
                "neither report enables sync"
            );
        }

        /// Given a terminal version containing non-UTF-8 bytes, when its reply is committed, then every byte survives.
        #[test]
        fn extended_versions_keep_non_utf8_bytes() {
            // Given
            let mut terminal = ClientTerminal::new();
            // When
            let reply = tty_keys_extended_device_attributes(
                &mut terminal,
                TtyFlags::empty(),
                b"extended",
                b"\x1bP>|tmux \xff\x1b\\",
            );
            // Then
            assert!(reply.is_ok(), "extended report {reply:?}");
            assert_eq!(
                terminal
                    .term_type()
                    .map(BString::from),
                Some(BString::from(b"tmux \xff"))
            );
        }
    }

    /// Run `tty_keys_mouse` on `bytes` for a terminal whose previous report was
    /// button 1 pressed at (4,7).
    fn parse_mouse_event(bytes: &[u8]) -> ParseResult<Option<MouseEvent>> {
        let (mut last_x, mut last_y, mut last_button) = (4, 7, 0);
        let report = parse_mouse(bytes)?;
        let result =
            Ok(tty_keys_mouse(&mut last_x, &mut last_y, &mut last_button, bytes, b"mouse-test", report));
        if let Ok(Parsed {
            value: Some(event),
            ..
        }) = result
        {
            assert_eq!((last_x, last_y), (event.x, event.y), "the report becomes the terminal's last position");
        }
        result
    }

    mod mouse_encoding {
        use super::*;

        /// Given raw button bits, when decoded from SGR, then all button and modifier bits survive unchanged.
        #[test]
        fn sgr_press_preserves_every_raw_button_byte() {
            // Given
            for button in 0..=255 {
                let bytes = format!("\x1b[<{button};11;6M").into_bytes();
                // When
                let event = parse_mouse_event(&bytes)
                    .unwrap()
                    .value
                    .unwrap();
                // Then
                assert_eq!((event.button, event.sgr_button), (button, button), "report {bytes:?}");
                assert_eq!(event.sgr_type, Some(b'M'), "report {bytes:?}");
            }
        }
    }

    #[test]
    fn legacy_report_fills_position_and_button() {
        // Button 3 (value 2) at column 10, row 5, each offset by the X10 bias.
        let event = MouseEvent {
            x: 10,
            y: 5,
            button: 2,
            last_x: 4,
            last_y: 7,
            last_button: 0,
            sgr_type: None,
            ..MouseEvent::default()
        };
        assert_eq!(
            parse_mouse_event(b"\x1b[M\x22\x2b\x26"),
            Ok(Parsed {
                size: 6,
                value: Some(event)
            })
        );
    }

    #[test]
    fn sgr_release_keeps_the_sent_button_apart() {
        let bytes = b"\x1b[<2;11;6m";
        let event = MouseEvent {
            x: 10,
            y: 5,
            // A release is button 3 in the legacy encoding; the SGR button
            // survives separately.
            button: 3,
            sgr_type: Some(b'm'),
            sgr_button: 2,
            last_x: 4,
            last_y: 7,
            last_button: 0,
            ..MouseEvent::default()
        };
        assert_eq!(
            parse_mouse_event(bytes),
            Ok(Parsed {
                size: bytes.len(),
                value: Some(event)
            })
        );
    }

    mod replies {
        //! The reply parsers on cases whose C results a differential run
        //! recorded, and on hostile input.

        use super::super::*;
        use crate::test_fixtures::TtyFixture;

        /// Every truncation of each prefix, and each prefix followed by every
        /// string of up to `tail` bytes of `alphabet`.
        fn sequences(prefixes: &[&[u8]], alphabet: &[u8], tail: usize) -> Vec<Vec<u8>> {
            let mut out = Vec::new();
            for prefix in prefixes {
                for end in 1..=prefix.len() {
                    out.push(prefix[..end].to_vec());
                }
                let mut level = vec![prefix.to_vec()];
                for _ in 0..tail {
                    let next: Vec<Vec<u8>> = level
                        .iter()
                        .flat_map(|stem| {
                            alphabet
                                .iter()
                                .map(move |byte| [stem.as_slice(), &[*byte]].concat())
                        })
                        .collect();
                    out.extend(
                        next.iter()
                            .cloned(),
                    );
                    level = next;
                }
            }
            out
        }

        fn complete<T>(size: usize, value: T) -> ParseResult<T> {
            Ok(Parsed {
                size,
                value,
            })
        }

        #[test]
        fn window_sizes_keep_the_c_number_rules() {
            assert_eq!(numeric_csi(b"\x1b[8;24;80t"), complete(10, (b"8;24;80".as_slice(), b't')));
            assert_eq!(
                parse_window_size(b"8;24;80"),
                Some(WindowSizeReport::Characters {
                    columns: 80,
                    rows: 24
                })
            );
            // `%u` keeps the low 32 bits, and saturates past u64::MAX first.
            assert_eq!(
                parse_window_size(b"8;4294967296;7"),
                Some(WindowSizeReport::Characters {
                    columns: 7,
                    rows: 0
                })
            );
            assert_eq!(
                parse_window_size(b"8;99999999999999999999;1"),
                Some(WindowSizeReport::Characters {
                    columns: 1,
                    rows: u32::MAX
                })
            );
            assert_eq!(
                parse_window_size(b"4;600;800;9"),
                Some(WindowSizeReport::Pixels {
                    width: 800,
                    height: 600
                })
            );
            assert_eq!(parse_window_size(b"8;24"), None);
            assert_eq!(parse_window_size(b"08;1;1"), None);
            // The final byte must come within C's 64-byte copy.
            let digits = |count: usize| [b"\x1b[".as_slice(), &b"1".repeat(count)].concat();
            assert_eq!(numeric_csi(&[digits(61), b"t".to_vec()].concat()).map(|parsed| parsed.size), Ok(64));
            assert_eq!(numeric_csi(&[digits(62), b"t".to_vec()].concat()), Err(Unparsed::NoMatch));
            assert_eq!(numeric_csi(&digits(62)), Err(Unparsed::Partial));
        }

        /// Given a four-byte character, when reported as an extended key, then it matches its Unicode name.
        #[test]
        fn extended_unicode_key_matches_its_name() {
            // Given
            let fixture = TtyFixture::new();

            // When
            let key = extended_key(fixture.widths(), fixture.characters(), 0x1f600, 1, None);

            // Then
            assert_eq!(key, Key::from_name(fixture.widths(), fixture.characters(), "😀".as_bytes()));
            assert!(key.is_some_and(Key::is_unicode), "{key:?}");
        }

        #[test]
        fn extended_keys_keep_the_c_rules() {
            let fixture = TtyFixture::new();
            let control_a = Key::from_char('a') | KeyModifiers::CTRL;
            let widths = fixture.widths();
            let characters = fixture.characters();
            assert_eq!(extended_key(widths, characters, 97, 5, None), Some(control_a));
            assert_eq!(extended_key(widths, characters, 9, 2, None), Some(Key::BTAB));
            assert_eq!(extended_key(widths, characters, 65, 2, None), Some(Key::from_char('A')));
            assert_eq!(extended_key(widths, characters, 0x7f, 1, Some(0x7f)), Some(Key::BSPACE));
            // UTF-8 as tmux selects it encodes code points past U+10FFFF, so the key is the packed four-byte
            // character `F4 90 80 80`, as the C build gives under its UTF-8 LC_CTYPE.
            assert_eq!(extended_key(widths, characters, 0x11_0000, 1, None), Some(Key::from(1_140_850_688_u64)));
            let mut terminal = Tty::new();
            fixture.identify(&mut terminal);
            // The key number keeps its low 32 bits: 2^32 + 97 is `a`.
            assert_eq!(
                tty_keys_extended_key(widths, characters, &terminal, b"\x1b[27;5;4294967393~", b"extended"),
                complete(18, control_a)
            );
            assert_eq!(
                tty_keys_extended_key(widths, characters, &terminal, b"\x1b[97;5x", b"extended"),
                Err(Unparsed::NoMatch)
            );
        }

        #[test]
        fn hostile_mouse_reports_wrap_like_c() {
            // An overlong SGR number wraps in an unsigned int.
            let Ok(Parsed {
                value: MouseReport::Event {
                    button,
                    ..
                },
                ..
            }) = parse_mouse(b"\x1b[<4294967296;1;1M")
            else {
                panic!("an SGR report")
            };
            assert_eq!(button, 0);
            // Off the top-left, a wheel release, and a legacy byte below the offset.
            for ignored in [b"\x1b[<0;0;5M".as_slice(), b"\x1b[<64;3;3m", b"\x1b[M\x1f!!"] {
                assert_eq!(parse_mouse(ignored), complete(ignored.len(), MouseReport::Ignored));
            }
            assert_eq!(parse_mouse(b"\x1b[<1;x"), Err(Unparsed::NoMatch));
        }

        #[test]
        fn device_attributes_keep_the_c_number_rules() {
            assert_eq!(device_attributes_reply(b"\x1b[?64;4c", b"\x1b[?"), complete(8, b"64;4".as_slice()));
            assert_eq!(device_attributes_reply(b"\x1b[?64;4x", b"\x1b[?"), Err(Unparsed::NoMatch));
            let long = |count: usize| [b"\x1b[?".as_slice(), &b"1".repeat(count)].concat();
            assert_eq!(device_attributes_reply(&long(127), b"\x1b[?"), Err(Unparsed::Partial));
            assert_eq!(device_attributes_reply(&long(128), b"\x1b[?"), Err(Unparsed::NoMatch));
            // strtoul negates and saturates; the store keeps a signed low byte.
            assert_eq!(
                device_attribute_numbers(b"64;-4;300;x;;18446744073709551616; 5"),
                vec![64, -4, 44, 0, 0, -1, 5]
            );
            assert_eq!(device_attribute_numbers(b"1\x002"), vec![1]);
            assert_eq!(device_attribute_numbers(&b"1;".repeat(40)).len(), 32);
        }

        #[test]
        fn string_replies_keep_the_c_limits() {
            let colour = |body: &[u8], end: &[u8]| [b"\x1b]11;".as_slice(), body, end].concat();
            assert_eq!(
                string_reply(&colour(&b"x".repeat(126), b"\x07"), b"\x1b]11;", REPLY_LIMIT, true)
                    .map(|parsed| parsed.size),
                Ok(132)
            );
            assert_eq!(
                string_reply(&colour(&b"x".repeat(127), b"\x07"), b"\x1b]11;", REPLY_LIMIT, true),
                Err(Unparsed::NoMatch)
            );
            assert_eq!(
                string_reply(&colour(&b"x".repeat(126), b""), b"\x1b]11;", REPLY_LIMIT, true),
                Err(Unparsed::Partial)
            );
            assert_eq!(reply_text(b"rgb:1/2/3\x1b"), b"rgb:1/2/3");
            assert_eq!(reply_text(b"ab\x00cd\x1b"), b"ab");
            let version = |text: &[u8]| {
                EXTENDED_DEVICE_ATTRIBUTE_TERMINALS
                    .iter()
                    .position(|(prefix, _)| text.starts_with(prefix))
            };
            assert_eq!(version(b"WezTermX"), Some(5));
            assert_eq!(version(b"ghostty"), None);
        }

        #[test]
        fn clipboard_and_palette_keep_the_c_rules() {
            let reply = |selection, data| {
                Some(ClipboardReply {
                    selection,
                    data,
                })
            };
            assert_eq!(parse_clipboard(b"\x1b]52;c;QUJD\x1b\\"), complete(13, reply(b'c', b"QUJD".as_slice())));
            // An ESC before a BEL stays in the data.
            assert_eq!(
                parse_clipboard(b"\x1b]52;;QUJD\x1b\x07"),
                complete(12, reply(0, b"QUJD\x1b".as_slice()))
            );
            assert_eq!(parse_clipboard(b"\x1b]52;cp;QUJD\x07"), complete(13, reply(0, b"QUJD".as_slice())));
            assert_eq!(parse_clipboard(b"\x1b]52;c\x07"), complete(7, None));
            // strtol saturates at the long range and the int keeps its low 32 bits.
            assert_eq!(palette_entry(b"4294967296;red"), Some((0, b"red".as_slice())));
            assert_eq!(palette_entry(b"-9223372036854775809;x"), Some((0, b"x".as_slice())));
            assert_eq!(palette_entry(b" +7;x"), Some((7, b"x".as_slice())));
            assert_eq!(palette_entry(b";x"), Some((0, b"x".as_slice())));
            assert_eq!(palette_entry(b"256;x"), None);
            assert_eq!(palette_entry(b"-1;x"), None);
            assert_eq!(palette_entry(b"x;y"), None);
        }

        #[test]
        fn sync_mode_and_paste_end() {
            assert_eq!(parse_sync_mode(b"\x1b[?2026;2$y"), complete(11, 2));
            assert_eq!(parse_sync_mode(b"\x1b[?2026;5$y"), Err(Unparsed::NoMatch));
            assert_eq!(parse_sync_mode(b"\x1b[?2026;2$"), Err(Unparsed::Partial));
            assert!(is_partial_paste_end(b"\x1b[20"));
            assert!(!is_partial_paste_end(b"\x1b[201~"));
            assert!(!is_partial_paste_end(b""));
        }

        #[test]
        fn every_split_of_a_reply_waits_for_the_rest() {
            type ReplyParser = fn(&[u8]) -> Result<usize, Unparsed>;
            let parsers: [(&[u8], ReplyParser); 9] = [
                (b"\x1b[8;24;80t", |input| numeric_csi(input).map(|parsed| parsed.size)),
                (b"\x1b[27;5;97~", |input| numeric_csi(input).map(|parsed| parsed.size)),
                (b"\x1b[M !!", |input| parse_mouse(input).map(|parsed| parsed.size)),
                (b"\x1b[<0;1;1M", |input| parse_mouse(input).map(|parsed| parsed.size)),
                (b"\x1b]52;c;QUJD\x07", |input| parse_clipboard(input).map(|parsed| parsed.size)),
                (b"\x1b]52;c;QUJD\x1b\\", |input| parse_clipboard(input).map(|parsed| parsed.size)),
                (b"\x1b[?64;4c", |input| device_attributes_reply(input, b"\x1b[?").map(|parsed| parsed.size)),
                (b"\x1b]11;rgb:0/0/0\x1b\\", |input| {
                    string_reply(input, b"\x1b]11;", REPLY_LIMIT, true).map(|parsed| parsed.size)
                }),
                (b"\x1b[?2026;2$y", |input| parse_sync_mode(input).map(|parsed| parsed.size)),
            ];
            for (reply, parse) in parsers {
                for cut in 1..reply.len() {
                    assert_eq!(parse(&reply[..cut]), Err(Unparsed::Partial), "{:?}", &reply[..cut]);
                }
                assert_eq!(parse(reply), Ok(reply.len()));
            }
        }

        #[test]
        fn malformed_input_never_panics() {
            let alphabet = b"\x00\x1b[]P>|?<Mm;09ct~u\x07\\\xff";
            for input in sequences(&[b""], alphabet, 4)
                .iter()
                .filter(|input| !input.is_empty())
            {
                let _ = numeric_csi(input).map(|parsed| {
                    let (parameters, _) = parsed.value;
                    (parse_window_size(parameters), scan_number_pair(parameters, b""))
                });
                let _ = parse_mouse(input);
                let _ = parse_clipboard(input);
                let _ = device_attributes_reply(input, b"\x1b[?")
                    .map(|parsed| device_attribute_numbers(parsed.value));
                let _ = string_reply(input, b"\x1b]4;", REPLY_LIMIT, true)
                    .map(|parsed| palette_entry(reply_text(parsed.value)));
                let _ = string_reply(input, b"\x1b]52;", usize::MAX, true);
                let _ = parse_sync_mode(input);
                let _ = strtol_prefix(input);
                let _ = strtoul_whole(input);
            }
        }
    }
}
