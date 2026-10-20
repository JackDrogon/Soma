//! Decoding what a client terminal sends: keys, mouse reports and the replies
//! to tmux's own queries. Ports the input handling in upstream `tty-keys.c`;
//! the ordered built-in key definitions live in the private `tables` module.

use core::ffi::CStr;
use std::ffi::CString;

use bstr::BString;
use rustix::termios::{SpecialCodeIndex, Termios};

use super::parse_result::{ParseResult, Parsed, Unparsed};
use crate::kernel::colour::Colour;
use crate::kernel::geometry::Size;
use crate::kernel::key::{C0Control, Key, KeyModifiers};
use crate::kernel::mouse::mouse_button::{BUTTON_MASK, WHEEL_DOWN, WHEEL_UP};
use crate::kernel::mouse::{MOUSE_PARAM_BTN_OFF, MOUSE_PARAM_POS_OFF, MouseEvent};
use crate::platform::base64::b64_pton;
use crate::platform::log::LogBytes;
use crate::platform::text_diagnostics::{LoggedCharacterTable, Utf8CharExt};
use crate::platform::x11_colour::X11ColourExt;
use crate::runtime::DeadlineKind;
use crate::runtime::deadline_state::DeadlineState;
use crate::text::is_c_space;
use crate::text::number::decimal_value;
use crate::text::utf8::{Utf8Char, Utf8DecodeStatus, until_nul};
use crate::text::width::WidthTable;
use crate::tty::client_terminal::ClientTerminal;
use crate::tty::terminal_key_input::TerminalKeyInput;
use crate::tty::{Tty, TtyFlags};

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;

/// Checks that `input` starts with `expected`; `Partial` while it might once
/// more arrives.
/// A conflicting byte is `NoMatch`; this shared prefix check does not consume or mutate input.
fn expect_bytes(input: &[u8], expected: &[u8]) -> std::result::Result<(), Unparsed> {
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
fn after_prefix<'a>(input: &'a [u8], prefix: &[u8]) -> std::result::Result<&'a [u8], Unparsed> {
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
    until_nul(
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
            crate::log_debug!(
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
    crate::log_debug!(
        "{}: extended key {} is {:x} ({})",
        LogBytes::new(client_name),
        LogBytes::new(until_nul(&input[..size])),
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
fn sgr_mouse_number(
    input: &[u8],
    position: &mut usize,
    terminators: &[u8],
) -> std::result::Result<(u32, u8), Unparsed> {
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
    crate::log_debug!(
        "{}: mouse input{encoding}: {}",
        LogBytes::new(client_name),
        LogBytes::new(until_nul(&input[..size])),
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
    let Some(length) = b64_pton(until_nul(reply.data), &mut decoded) else {
        return Ok(Parsed {
            size,
            value: ReplyAction::None,
        });
    };
    decoded.truncate(length);
    crate::log_debug!("tty_keys_clipboard: {}", LogBytes::new(until_nul(&decoded)));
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
    until_nul(parameters)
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
            crate::log_debug!("{}: DA feature: {number}", LogBytes::new(client_name));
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
    crate::log_debug!(
        "{}: received primary DA {}",
        LogBytes::new(client_name),
        LogBytes::new(until_nul(&input[..size])),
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
        b'M' => Some(c"mintty"),
        b'T' => Some(c"tmux"),
        b'U' => Some(c"rxvt-unicode"),
        _ => None,
    };
    if let Some(name) = name {
        terminal.apply_default_features(name.to_bytes(), 0);
    }
    crate::log_debug!(
        "{}: received secondary DA {}",
        LogBytes::new(client_name),
        LogBytes::new(until_nul(&input[..size])),
    );
    Ok(Parsed {
        size,
        value: TtyFlags::HAVE_DA2,
    })
}

/// The version prefixes of extended device attributes replies tmux knows,
/// and the terminal each names. C compared "WezTerm " over 7 bytes, so the
/// space is not required there.
const EXTENDED_DEVICE_ATTRIBUTE_TERMINALS: [(&[u8], &CStr); 8] = [
    (b"iTerm2 ", c"iTerm2"),
    (b"tmux ", c"tmux"),
    (b"XTerm(", c"XTerm"),
    (b"mintty ", c"mintty"),
    (b"foot(", c"foot"),
    (b"WezTerm", c"WezTerm"),
    (b"ghostty ", c"ghostty"),
    (b"Rio ", c"Rio"),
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
        terminal.apply_default_features(name.to_bytes(), 0);
    }
    crate::log_debug!(
        "{}: received extended DA {}",
        LogBytes::new(client_name),
        LogBytes::new(until_nul(&input[..size])),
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
    let name = CString::from(colour);
    if let Some(client_name) = client_name {
        crate::log_debug!("{} {which} is {}", LogBytes::new(client_name), LogBytes::new(name.to_bytes()),);
    } else {
        crate::log_debug!("{which} is {}", LogBytes::new(name.to_bytes()));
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
    crate::log_debug!(
        "{}: received DECRPM {}",
        LogBytes::new(client_name),
        LogBytes::new(until_nul(&input[..size])),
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
    Sync,
    Primary,
    Secondary,
    Extended,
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
            bytes: std::array::from_fn(|index| {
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
    None,
    Clipboard {
        bytes: Vec<u8>,
        selection: u8,
    },
    Sequence {
        kind: ReplyKind,
        flags: TtyFlags,
        bytes: ReplyBytes,
    },
    Colours {
        flags: TtyFlags,
        foreground: Option<Colour>,
        background: Option<Colour>,
    },
    Palette {
        index: i32,
        colour: Colour,
    },
    Mouse {
        x: u32,
        y: u32,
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
            crate::log_debug!("{name}: key {:#x} is BSpace", u64::from(key), name = name);
            key = Key::BSPACE;
        }
        if key == erase | KeyModifiers::META {
            crate::log_debug!("{name}: key {:#x} is M-BSpace", u64::from(key), name = name);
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
        crate::log_debug!("{name}: increasing delay (partial paste end)", name = name);
        delay = delay.max(500);
    }
    let flags = terminal.flags();
    let waiting = flags.intersects(TtyFlags::WAIT_FOREGROUND | TtyFlags::WAIT_BACKGROUND)
        || flags.intersects(TtyFlags::OSC52_QUERY | TtyFlags::WINSIZE_QUERY)
        || !flags.contains(TtyFlags::ALL_REQUESTS)
        || input_requests_pending;
    if waiting {
        crate::log_debug!("{name}: increasing delay (active query)", name = name);
        delay = delay.max(500);
    }
    terminal.arm_deadline(deadlines, DeadlineKind::TtyKey, std::time::Duration::from_millis(delay as u64));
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
    pub size: usize,
    pub reply: ReplyAction,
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
    Features {
        update: bool,
        received: TtyFlags,
    },
    Size {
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
        crate::log_debug!(
            "{}: keys are {} ({})",
            LogBytes::new(name),
            input.len(),
            LogBytes::new(until_nul(input))
        );
        if !has_session {
            crate::log_debug!("{}: discard keys with no session", LogBytes::new(name));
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
        crate::log_debug!("{}: partial key {}", LogBytes::new(name), LogBytes::new(until_nul(tty.input())));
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
                crate::log_debug!(
                    "{}: complete key {} {:#x}",
                    LogBytes::new(name),
                    LogBytes::new(until_nul(sequence)),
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
                crate::log_debug!(
                    "{}: discard key {} {:#x}",
                    LogBytes::new(name),
                    LogBytes::new(until_nul(&tty.input()[..size])),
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

    use super::super::key_trie::tests::register_test_client;
    use super::*;
    use crate::app::core::CoreState;
    use crate::app::test_support::terminal_input_next;
    use crate::kernel::model_key::ClientKey;
    use crate::server::client_terminal;

    mod input_dispatch {
        use super::*;
        use crate::emulator::test_support::input::PaneFixture;
        use crate::events::{Events, probe};
        use crate::kernel::client_flags::ClientFlags;
        use crate::mux::window::PaneFlags;
        use crate::tty::keys::key_trie::KeyTrie;
        use crate::tty::test_support::Fixture;
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        fn install_decoder(core: &CoreState, key: ClientKey) {
            core.client_borrow()
                .with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(key)
                        .unwrap()
                        .tty_mut();
                    let globals = core
                        .mux_borrow()
                        .globals();
                    let user_keys = globals
                        .global_options()
                        .borrow()
                        .array_items(b"user-keys");
                    tty.replace_key_trie(KeyTrie::for_terminal(
                        core.format_borrow()
                            .characters(),
                        user_keys,
                        tty.term(),
                    ));
                    let resource = crate::kernel::identity::ResourceId::new(1, 1).unwrap();
                    tty.native_mut()
                        .register(
                            crate::runtime::flow::ResourceEpoch::new(
                                resource,
                                crate::kernel::identity::IoEpoch::INITIAL,
                            ),
                            Rc::new(crate::runtime::flow::TransportProgress::default()),
                        );
                });
        }

        /// C tty-keys.c:978–1006: focus-out updates the window before notice; focus-in does so after notice.
        #[test]
        fn focus_notices_keep_their_asymmetric_order_before_input_drain() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let state = owner.shared_state();
            let core = state.as_ref();
            let clients = core.client_borrow();
            let server = core.server_borrow();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            // Keep the fixture root in the driver so queued key callbacks can finish before client teardown.
            let window = crate::command::test_support::window(
                core,
                crate::kernel::geometry::Size {
                    width: 20,
                    height: 5,
                },
            );
            let pane = crate::server::pane_create::add_pane(server, window, None, 0, Default::default());
            crate::server::layout_fix::init(server, window, pane);
            let session = core
                .mux_borrow()
                .with_registry_mut(|models| {
                    crate::command::test_support::insert_session(models, b"focus-notices", 0, 0)
                });
            let link = crate::server::session_links::attach(server, session, window, 0).unwrap();
            core.mux_borrow()
                .with_registry_mut(|models| {
                    models
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                });
            let client = crate::client::test_support::register_test_client_with_flags_and_session(
                core,
                b"focus-notices",
                ClientFlags::TERMINAL,
                Some(session),
            );
            clients.with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(client)
                    .unwrap()
                    .tty_mut();
                tty.install_term(Box::new(crate::tty::term::TermCaps::new(b"test", None)));
            });
            install_decoder(core, client);
            clients.with_registry_and_clients_mut(|models, clients| {
                let session = clients
                    .client(client)
                    .unwrap()
                    .session_key()
                    .unwrap();
                models
                    .session_mut(session)
                    .unwrap()
                    .note_attached_client();
                let window = models
                    .pane(pane)
                    .unwrap()
                    .window_key()
                    .unwrap();
                models
                    .window_mut(window)
                    .unwrap()
                    .set_active_key(Some(pane));
                models
                    .pane_mut(pane)
                    .unwrap()
                    .insert_flags(PaneFlags::FOCUSED);
                clients
                    .client_mut(client)
                    .unwrap()
                    .set_focused(true);
                clients
                    .client_mut(client)
                    .unwrap()
                    .tty_mut()
                    .feed_input(b"\x1b[O\x1b[I");
            });
            let trace = Rc::new(RefCell::new(Vec::new()));
            let mut sinks = Vec::new();
            for (name, label, focused, pane_focused, input) in [
                (b"pane-focus-out".as_slice(), "pane-out", false, true, b"\x1b[O\x1b[I".as_slice()),
                (b"client-focus-out", "client-out", false, false, b"\x1b[O\x1b[I"),
                (b"client-focus-in", "client-in", true, false, b"\x1b[I"),
                (b"pane-focus-in", "pane-in", true, false, b"\x1b[I"),
            ] {
                let trace = Rc::clone(&trace);
                sinks.push(
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(
                        name,
                        probe::sink(move |event| {
                            let clients = event
                                .server()
                                .clients();
                            clients.with_registry_and_clients(|models, clients| {
                                let client = clients
                                    .client(client)
                                    .unwrap();
                                assert_eq!(
                                    client
                                        .flags()
                                        .contains(ClientFlags::FOCUSED),
                                    focused
                                );
                                assert_eq!(
                                    models
                                        .pane(pane)
                                        .unwrap()
                                        .flags()
                                        .contains(PaneFlags::FOCUSED),
                                    pane_focused,
                                    "{label}"
                                );
                                assert_eq!(
                                    client
                                        .tty()
                                        .input(),
                                    input
                                );
                                assert!(
                                    !client
                                        .tty()
                                        .flags()
                                        .contains(TtyFlags::KEY_TIMER)
                                );
                            });
                            trace
                                .borrow_mut()
                                .push(label);
                        }),
                    ),
                );
            }
            assert!(terminal_input_next(core, client));
            assert!(terminal_input_next(core, client));
            assert_eq!(*trace.borrow(), ["pane-out", "client-out", "client-in", "pane-in"]);
            assert!(clients.with_clients(|clients| {
                clients
                    .client(client)
                    .unwrap()
                    .tty()
                    .input()
                    .is_empty()
            }));
            for sink in sinks {
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
            }
            clients.with_clients_mut(|clients| {
                clients
                    .client_mut(client)
                    .unwrap()
                    .set_session(None);
            });
            assert_eq!(
                crate::command::queue::cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                2
            );
            let owner = clients.with_clients_mut(|clients| {
                assert!(clients.detach_client(client));
                assert_eq!(clients.unpin_client(client), Ok(0));
                clients
                    .remove_client(client)
                    .unwrap()
            });
            drop(owner);
            clients
                .queue()
                .remove_client_queue(client);
            runtime
                .block_on(driver.shutdown())
                .unwrap();
        }

        /// C tty-keys.c:964–1006: production key dispatch sees the complete input after key-timer cancellation.
        #[test]
        fn prompt_key_callback_runs_before_the_decoded_bytes_are_drained() {
            use crate::ui::prompt::options::PromptOptions;
            use crate::ui::prompt::{Prompt, PromptFlags, PromptResult, continuation::probe};

            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let client = core
                .client_borrow()
                .with_clients(|clients| clients.client_keys()[0]);
            install_decoder(core, client);
            let called = Rc::new(Cell::new(false));
            let observed = Rc::clone(&called);
            let prompt = Prompt::new(
                core.ui_borrow()
                    .prompt(),
                PromptOptions {
                    flags: PromptFlags::KEY | PromptFlags::NO_FORMAT,
                    continuation: Some(probe::input(move |command, _, key, _| {
                        assert_eq!(key, Some(b"x".as_slice()));
                        command
                            .clients()
                            .with_clients(|clients| {
                                let tty = clients
                                    .client(client)
                                    .unwrap()
                                    .tty();
                                assert_eq!(tty.input(), b"xtail");
                                assert!(
                                    !tty.flags()
                                        .contains(TtyFlags::KEY_TIMER)
                                );
                                assert!(
                                    !command
                                        .mux()
                                        .deadlines()
                                        .is_armed(
                                            tty.native()
                                                .deadline_owner()
                                                .unwrap(),
                                            DeadlineKind::TtyKey
                                        )
                                );
                            });
                        observed.set(true);
                        PromptResult::PROMPT_CLOSE
                    })),
                    ..PromptOptions::default()
                },
            );
            core.ui_borrow()
                .with_client_and_view_mut(client, |client, view| {
                    view.install_prompt(prompt);
                    let tty = client.tty_mut();
                    tty.feed_input(b"xtail");
                    tty.insert_flags(TtyFlags::KEY_TIMER);
                    tty.arm_deadline(
                        core.mux_borrow()
                            .deadlines(),
                        DeadlineKind::TtyKey,
                        std::time::Duration::from_secs(1),
                    );
                })
                .unwrap();
            assert!(terminal_input_next(core, client));
            assert!(called.get());
            core.client_borrow()
                .with_clients(|clients| {
                    assert_eq!(
                        clients
                            .client(client)
                            .unwrap()
                            .tty()
                            .input(),
                        b"tail"
                    )
                });
        }

        /// C tty-keys.c:1387–1394: request callbacks precede the live query re-check, buffer add and cancellation.
        #[test]
        fn clipboard_request_notification_can_change_whether_the_query_is_completed() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            for queried_after_callback in [false, true] {
                let fixture = PaneFixture::new(1);
                let core = fixture.core();
                let clients = core.client_borrow();
                let mux = core.mux_borrow();
                let globals = mux.globals();
                let client = clients.with_clients(|clients| clients.client_keys()[0]);
                install_decoder(core, client);
                globals
                    .global_options()
                    .borrow_mut()
                    .set_number(b"set-clipboard", 2);
                globals
                    .global_options()
                    .borrow_mut()
                    .set_number(b"get-clipboard", 3);
                crate::emulator::test_support::input::refresh_settings(core);
                clients.with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut();
                    tty.insert_flags(TtyFlags::STARTED);
                    tty.term_mut()
                        .apply(b"Ms=M%p1%s;%p2%s;", false);
                });
                fixture.parse(b"\x1b]52;c;?\x07");
                // A pane request and the user's paste-buffer query have independent lifetimes.
                client_terminal::clipboard_query(core.server_borrow(), client);
                let owner = clients.with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut();
                    if queried_after_callback {
                        tty.remove_flags(TtyFlags::OSC52_QUERY);
                    }
                    tty.insert_flags(TtyFlags::KEY_TIMER);
                    tty.feed_input(b"\x1b]52;c;eA==\x07tail");
                    tty.native()
                        .deadline_owner()
                        .unwrap()
                });
                assert!(
                    mux.deadlines()
                        .is_armed(owner, DeadlineKind::TtyClipboard)
                );
                let calls = Rc::new(Cell::new(0));
                let observed = Rc::clone(&calls);
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"paste-buffer-changed",
                    probe::sink(move |event| {
                        let server = event.server();
                        let clients = server.clients();
                        let mux = server.mux();
                        let deadlines = mux
                            .deadlines()
                            .records();
                        let call = observed.get();
                        observed.set(call + 1);
                        clients.with_clients_mut(|clients| {
                            let client = clients
                                .client_mut(client)
                                .unwrap();
                            assert!(
                                client
                                    .input_requests()
                                    .is_empty(),
                                "request unlinked before its reply callback"
                            );
                            let tty = client.tty_mut();
                            assert_eq!(tty.input(), b"\x1b]52;c;eA==\x07tail");
                            assert!(
                                !tty.flags()
                                    .contains(TtyFlags::KEY_TIMER)
                            );
                            assert!(
                                deadlines
                                    .borrow()
                                    .is_armed(owner, DeadlineKind::TtyClipboard)
                            );
                            if call == 0 {
                                assert_eq!(
                                    tty.flags()
                                        .contains(TtyFlags::OSC52_QUERY),
                                    !queried_after_callback
                                );
                                if queried_after_callback {
                                    tty.insert_flags(TtyFlags::OSC52_QUERY);
                                } else {
                                    tty.remove_flags(TtyFlags::OSC52_QUERY);
                                }
                            }
                        });
                    }),
                );
                assert!(terminal_input_next(core, client));
                assert_eq!(calls.get(), if queried_after_callback { 2 } else { 1 });
                let formats = core.format_borrow();
                assert_eq!(
                    formats
                        .buffers()
                        .buffers()
                        .len(),
                    calls.get()
                );
                assert_eq!(fixture.replies(), b"\x1b]52;c;eA==\x07");
                assert_eq!(
                    mux.deadlines()
                        .is_armed(owner, DeadlineKind::TtyClipboard),
                    !queried_after_callback
                );
                clients.with_clients(|clients| {
                    let tty = clients
                        .client(client)
                        .unwrap()
                        .tty();
                    assert!(
                        !tty.flags()
                            .contains(TtyFlags::OSC52_QUERY)
                    );
                    assert_eq!(tty.input(), b"tail");
                });
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
            }
        }

        /// C tty-keys.c:1387–1394,1006: a reentrant removal must not cancel or drain a replacement client.
        #[test]
        fn clipboard_callback_removal_does_not_commit_to_a_reused_client_slot() {
            let fixture = Fixture::new();
            let core = fixture.core();
            let clients = core.client_borrow();
            let globals = core
                .mux_borrow()
                .globals();
            for name in [b"buffer-limit".as_slice(), b"theme"] {
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(crate::config::options::OptionDef::find(name).unwrap(), None);
            }
            let client = fixture.client_key();
            let session = crate::client::test_support::session(core, b"clipboard-removal");
            clients.with_registry_and_clients_mut(|models, clients| {
                clients
                    .client_mut(client)
                    .unwrap()
                    .set_session(models.session(session));
            });
            fixture.with_registered_tty(|tty| {
                tty.insert_flags(TtyFlags::OSC52_QUERY | TtyFlags::KEY_TIMER);
                tty.feed_input(b"\x1b]52;c;eA==\x07");
            });
            let replacement = Rc::new(Cell::new(None));
            let installed = Rc::clone(&replacement);
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                b"paste-buffer-changed",
                probe::sink(move |event| {
                    let server = event.server();
                    let clients = server.clients();
                    let owner = clients.with_clients_mut(|clients| {
                        let tty = clients
                            .client(client)
                            .unwrap()
                            .tty();
                        assert_eq!(tty.input(), b"\x1b]52;c;eA==\x07");
                        assert!(
                            tty.flags()
                                .contains(TtyFlags::OSC52_QUERY)
                        );
                        assert!(clients.detach_client(client));
                        assert_eq!(clients.unpin_client(client), Ok(0));
                        clients
                            .remove_client(client)
                            .unwrap()
                    });
                    drop(owner);
                    drop(
                        server
                            .ui()
                            .views()
                            .take(client),
                    );
                    let new = crate::client::test_support::register_client(
                        server.ui(),
                        b"replacement",
                        ClientFlags::empty(),
                        None,
                    );
                    clients.with_clients_mut(|clients| {
                        let tty = clients
                            .client_mut(new)
                            .unwrap()
                            .tty_mut();
                        tty.insert_flags(TtyFlags::OSC52_QUERY | TtyFlags::KEY_TIMER);
                        tty.feed_input(b"replacement-input");
                    });
                    installed.set(Some(new));
                }),
            );
            assert!(terminal_input_next(core, client));
            assert!(!terminal_input_next(core, client));
            let replacement = replacement
                .get()
                .unwrap();
            assert_ne!(replacement, client);
            clients.with_clients(|clients| {
                assert!(
                    clients
                        .client(client)
                        .is_none()
                );
                let tty = clients
                    .client(replacement)
                    .unwrap()
                    .tty();
                assert_eq!(tty.input(), b"replacement-input");
                assert!(
                    tty.flags()
                        .contains(TtyFlags::OSC52_QUERY | TtyFlags::KEY_TIMER)
                );
            });
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);
        }

        /// C tty-keys.c:1480–1481,1529–1532: feature bytes are queued before HAVE_DA/HAVE_SYNC is committed.
        #[test]
        fn feature_output_precedes_received_flags_at_the_real_output_boundary() {
            use std::panic::{AssertUnwindSafe, catch_unwind};

            for (wire, received) in
                [(b"\x1b[?64;52c".as_slice(), TtyFlags::HAVE_DA), (b"\x1b[?2026;2$y", TtyFlags::HAVE_SYNC)]
            {
                let fixture = PaneFixture::new(1);
                let core = fixture.core();
                let clients = core.client_borrow();
                let client = clients.with_clients(|clients| clients.client_keys()[0]);
                install_decoder(core, client);
                clients.with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut();
                    tty.term_mut()
                        .apply(b"Enesc=feature-output", false);
                    tty.feed_input(wire);
                });
                // The existing log cell is a failpoint after queueing bytes, with no fake output host.
                let tty_log = clients
                    .tty()
                    .tty_log();
                let log = tty_log.borrow_mut();
                assert!(catch_unwind(AssertUnwindSafe(|| terminal_input_next(core, client))).is_err());
                drop(log);
                clients.with_clients(|clients| {
                    let tty = clients
                        .client(client)
                        .unwrap()
                        .tty();
                    assert_eq!(tty.output_len(), b"feature-output".len());
                    assert!(
                        !tty.flags()
                            .contains(received)
                    );
                    assert_eq!(tty.input(), wire);
                });
                assert_eq!(crate::tty::test_support::tty_bytes(core, client), b"feature-output");
                assert!(terminal_input_next(core, client));
                clients.with_clients(|clients| {
                    let client = clients
                        .client(client)
                        .unwrap();
                    assert!(
                        client
                            .tty()
                            .flags()
                            .contains(received)
                    );
                    assert!(
                        client
                            .flags()
                            .contains(ClientFlags::ALL_REDRAW)
                    );
                    assert!(
                        client
                            .tty()
                            .input()
                            .is_empty()
                    );
                });
            }
        }

        /// C tty-keys.c:1787–1788: even an unchanged valid colour reply propagates the session theme.
        #[test]
        fn unchanged_colour_reply_still_marks_the_session_panes_for_theme_update() {
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let clients = core.client_borrow();
            let client = clients.with_clients(|clients| clients.client_keys()[0]);
            install_decoder(core, client);
            clients.with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(client)
                    .unwrap()
                    .tty_mut();
                let _ = tty.record_colours(TtyFlags::empty(), Some(Colour::Rgb(0x11, 0x22, 0x33)), None);
                tty.insert_flags(TtyFlags::WAIT_FOREGROUND);
                tty.feed_input(b"\x1b]10;#112233\x07");
            });
            mux.screens()
                .remove_flags(fixture.pane(), crate::emulator::pane_screens::ScreenFlags::THEMECHANGED);

            assert!(terminal_input_next(core, client));

            assert!(
                mux.screens()
                    .flags(fixture.pane())
                    .contains(crate::emulator::pane_screens::ScreenFlags::THEMECHANGED)
            );
            clients.with_clients(|clients| {
                let tty = clients
                    .client(client)
                    .unwrap()
                    .tty();
                assert_eq!(tty.reported_colours(), (Some(Colour::Rgb(0x11, 0x22, 0x33)), None));
                assert!(
                    !tty.flags()
                        .contains(TtyFlags::WAIT_FOREGROUND)
                );
                assert!(
                    tty.input()
                        .is_empty()
                );
            });
        }

        #[test]
        fn no_session_discards_all_input_without_applying_replies() {
            let fixture = Fixture::new();
            let flags = TtyFlags::KEY_TIMER | TtyFlags::WINSIZE_QUERY;
            fixture.with_registered_tty(|tty| {
                tty.insert_flags(flags);
                tty.feed_input(b"\x1b[8;17;61t\x1b[Oremaining");
            });
            assert!(terminal_input_next(fixture.core(), fixture.client_key()));
            fixture.with_registered_tty(|tty| {
                assert!(
                    tty.input()
                        .is_empty()
                );
                assert_eq!(tty.flags(), TtyFlags::WINSIZE_QUERY);
                assert_eq!(
                    tty.size(),
                    Size {
                        width: 80,
                        height: 24
                    }
                );
            });
            assert!(!terminal_input_next(fixture.core(), fixture.client_key()));
        }

        /// Given an unknown decoded key, when dispatched, then no client action consumes it.
        #[test]
        fn unknown_keys_leave_terminal_input_untouched() {
            // Given
            let fixture = Fixture::new();
            fixture.with_registered_tty(|tty| tty.feed_input(b"pending"));
            // When
            fixture
                .core()
                .server_borrow()
                .with_terminal_input(fixture.client_key(), |input| {
                    fixture.with_registered_tty(|tty| {
                        let prepared = PreparedTerminalKey {
                            next: NextKey::key(0, Key::UNKNOWN),
                            reply: ReplyAction::None,
                        };
                        let step = input
                            .keys()
                            .take_key(tty, prepared, b"unknown");
                        assert!(
                            step.event
                                .is_none()
                        );
                    });
                });
            // Then
            fixture.with_registered_tty(|tty| assert_eq!(tty.input(), b"pending"));
        }

        /// Given sequential colour replies, when committed, then flags and colours follow each complete snapshot.
        #[test]
        fn colour_replies_commit_foreground_background_and_wait_flags_together() {
            // Given
            let fixture = Fixture::new();
            let core = fixture.core();
            let theme = crate::config::options::OPTIONS_TABLE
                .iter()
                .find(|entry| entry.name == "theme")
                .unwrap();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(theme, None);
            globals
                .global_options()
                .borrow_mut()
                .set_number(b"theme", 1);
            let foreground = Some(Colour::Rgb(0x12, 0x34, 0x56));
            let background = Some(Colour::Rgb(0x65, 0x43, 0x21));
            // When / Then
            for (flags, fg, bg) in [
                (TtyFlags::WAIT_BACKGROUND | TtyFlags::HAVE_DA, foreground, None),
                (TtyFlags::HAVE_DA, foreground, background),
                (TtyFlags::HAVE_DA | TtyFlags::HAVE_SYNC, None, background),
            ] {
                core.server_borrow()
                    .with_terminal_input(fixture.client_key(), |input| {
                        input.reply(ReplyAction::Colours {
                            flags,
                            foreground: fg,
                            background: bg,
                        });
                    });
                fixture.with_registered_tty(|tty| {
                    assert_eq!(tty.flags(), flags, "reply flags {flags:?}");
                    assert_eq!(tty.reported_colours(), (fg, bg), "reply colours {fg:?}, {bg:?}");
                });
            }
        }

        /// Given a queued clipboard query, when invalid base64 arrives, then the query remains outstanding.
        #[test]
        fn malformed_clipboard_keeps_the_query_pending() {
            // Given
            let fixture = Fixture::new();
            fixture.with_registered_tty(|tty| tty.insert_flags(TtyFlags::OSC52_QUERY));
            // When
            let parsed = tty_keys_clipboard(b"\x1b]52;c;!\x07");
            // Then
            assert_eq!(
                parsed.map(|reply| reply.size),
                Ok(b"\x1b]52;c;!\x07".len()),
                "complete malformed reply is consumed"
            );
            assert!(
                fixture.with_registered_tty(|tty| tty
                    .flags()
                    .contains(TtyFlags::OSC52_QUERY)),
                "invalid base64 cannot finish the query"
            );
        }

        /// Given two size replies, when one key is consumed, then the second reply and the input allocation survive.
        #[test]
        fn consuming_a_reply_preserves_the_remaining_input_and_capacity() {
            // Given
            let fixture = Fixture::new();
            let core = fixture.core();
            let session = crate::client::test_support::session(core, b"size-replies");
            core.client_borrow()
                .with_registry_and_clients_mut(|models, clients| {
                    clients
                        .client_mut(fixture.client_key())
                        .unwrap()
                        .set_session(models.session(session));
                });
            let capacity = fixture.with_registered_tty(|tty| {
                tty.insert_flags(TtyFlags::WINSIZE_QUERY);
                tty.feed_input(b"\x1b[8;24;80t\x1b[4;480;640t");
                let (_, _, _, input) = tty.key_decoder_parts();
                input.capacity()
            });
            // When
            let consumed = terminal_input_next(core, fixture.client_key());
            // Then
            assert!(consumed, "complete character size reply");
            fixture.with_registered_tty(|tty| {
                assert_eq!(tty.input(), b"\x1b[4;480;640t", "only the first reply is drained");
                let (_, _, _, input) = tty.key_decoder_parts();
                assert_eq!(input.capacity(), capacity, "input capacity is reused");
                assert_eq!(
                    tty.size(),
                    Size {
                        width: 80,
                        height: 24
                    },
                    "reported size committed"
                );
            });

            // A new transport epoch on the same client must not consume the old decoder's drain authority.
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(fixture.client_key())
                        .unwrap()
                        .set_session(None);
                });
            let step = core
                .server_borrow()
                .with_terminal_input(fixture.client_key(), |input| input.prepare())
                .unwrap();
            fixture.with_registered_tty(|tty| {
                let resource = crate::kernel::identity::ResourceId::new(2, 1).unwrap();
                let source = crate::runtime::flow::ResourceEpoch::new(
                    resource,
                    crate::kernel::identity::IoEpoch::INITIAL,
                );
                tty.native_mut()
                    .register(source, Rc::new(crate::runtime::flow::TransportProgress::default()));
                tty.feed_input(b"replacement");
            });
            let (_event, drain) = step.into_parts();
            core.server_borrow()
                .with_terminal_input(fixture.client_key(), |input| input.finish(drain));
            fixture.with_registered_tty(|tty| {
                assert_eq!(tty.input(), b"\x1b[4;480;640treplacement", "a replaced terminal is not drained");
            });
        }
    }

    mod escape_sequences {
        use super::{NextKey, ReplyAction, ReplyKind, tty_keys_decode};
        use crate::app::core::test_support::test_core;
        use crate::app::test_support::terminal_input_next;
        use crate::kernel::colour::Colour;
        use crate::kernel::geometry::Size;
        use crate::kernel::key::{Key, KeyModifiers};
        use crate::tty::keys::key_trie::KeyTrie;
        use crate::tty::term::TermCaps;
        use crate::tty::test_support::Fixture;
        use crate::tty::{Tty, TtyFlags};

        #[test]
        fn reports_keep_their_escape_at_every_split() {
            let core = test_core();
            let mux = core.mux_borrow();
            let formats = core.format_borrow();
            let term = TermCaps::new(b"replies", None);
            let mut tty = Tty::new();
            let globals = mux.globals();
            let user_keys = globals
                .global_options()
                .borrow()
                .array_items(b"user-keys");
            tty.replace_key_trie(KeyTrie::for_terminal(formats.characters(), user_keys, &term));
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
                            tty_keys_decode((mux.widths(), formats.characters()), &mut tty, false, b"split");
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
                            tty_keys_decode((mux.widths(), formats.characters()), &mut tty, false, b"escape");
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
                            (mux.widths(), formats.characters()),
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
            let core = test_core();
            let mux = core.mux_borrow();
            let formats = core.format_borrow();
            let mut term = TermCaps::new(b"keys", None);
            term.apply(b"kdch1=\\E[3~", true);
            let mut tty = Tty::new();
            let globals = mux.globals();
            let user_keys = globals
                .global_options()
                .borrow()
                .array_items(b"user-keys");
            tty.replace_key_trie(KeyTrie::for_terminal(formats.characters(), user_keys, &term));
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
                    tty_keys_decode((mux.widths(), formats.characters()), &mut tty, true, b"expired");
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
            tty.replace_key_trie(KeyTrie::for_terminal(formats.characters(), user_keys, &term));
            tty.key_decoder_parts()
                .3
                .clear();
            tty.feed_input(b"\x1b\x1b[3~");
            let (next, action) =
                tty_keys_decode((mux.widths(), formats.characters()), &mut tty, true, b"missing");
            assert!(
                matches!(next, NextKey::Complete { size: 2, key, .. } if key == Key::from_char('\u{1b}') | KeyModifiers::META)
            );
            assert!(matches!(action, ReplyAction::None));
        }

        #[test]
        fn discarded_mouse_reports_preserve_escape_and_mouse_history() {
            let core = test_core();
            let mux = core.mux_borrow();
            let formats = core.format_borrow();
            let term = TermCaps::new(b"mouse", None);
            let mut tty = Tty::new();
            let globals = mux.globals();
            let user_keys = globals
                .global_options()
                .borrow()
                .array_items(b"user-keys");
            tty.replace_key_trie(KeyTrie::for_terminal(formats.characters(), user_keys, &term));
            tty.record_mouse(4, 7, 1);
            for report in [b"\x1b[<35;0;3M".as_slice(), b"\x1b[<64;3;3m"] {
                tty.key_decoder_parts()
                    .3
                    .clear();
                tty.feed_input(&[b"\x1b".as_slice(), report].concat());
                let (next, action) =
                    tty_keys_decode((mux.widths(), formats.characters()), &mut tty, false, b"ignored");
                assert!(
                    matches!(next, NextKey::Complete { size: 1, key, .. } if key == Key::from_char('\u{1b}'))
                );
                assert!(matches!(action, ReplyAction::None));
                tty.key_decoder_parts()
                    .3
                    .drain(..1);
                let (next, _) =
                    tty_keys_decode((mux.widths(), formats.characters()), &mut tty, false, b"ignored");
                assert!(matches!(next, NextKey::Discard { size } if size == report.len()));
                assert_eq!(tty.last_mouse(), (4, 7, 1));
            }
        }

        #[test]
        fn complete_mouse_and_paste_sequences_commit_only_after_the_preceding_escape() {
            crate::app::driver::run_role(|| async {
                let owner = test_core();
                let core = owner.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let core = core.as_ref();
                let clients = core.client_borrow();
                let client = crate::client::test_support::register_test_client(core, b"input-state");
                let with_tty = |use_tty: &mut dyn FnMut(&mut Tty)| {
                    clients.with_clients_mut(|clients| {
                        use_tty(
                            clients
                                .client_mut(client)
                                .unwrap()
                                .tty_mut(),
                        )
                    });
                };
                let session = crate::client::test_support::session(core, b"input-state");
                let term = TermCaps::new(b"input-state", None);
                with_tty(&mut |tty| {
                    let resource = crate::kernel::identity::ResourceId::new(1, 1).unwrap();
                    let source = crate::runtime::flow::ResourceEpoch::new(
                        resource,
                        crate::kernel::identity::IoEpoch::INITIAL,
                    );
                    tty.native_mut()
                        .register(source, std::rc::Rc::new(crate::runtime::flow::TransportProgress::default()));
                    let globals = core
                        .mux_borrow()
                        .globals();
                    let user_keys = globals
                        .global_options()
                        .borrow()
                        .array_items(b"user-keys");
                    tty.replace_key_trie(KeyTrie::for_terminal(
                        core.format_borrow()
                            .characters(),
                        user_keys,
                        &term,
                    ));
                });
                for (report, expected_mouse, expected_paste) in [
                    (b"\x1b[<35;3;3M".as_slice(), (2, 2, 35), false),
                    (b"\x1b[<64;3;3m", (4, 7, 1), false),
                    (b"\x1b[200~", (4, 7, 1), true),
                ] {
                    clients.with_registry_and_clients_mut(|models, clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .set_session(models.session(session));
                    });
                    with_tty(&mut |tty| {
                        tty.record_mouse(4, 7, 1);
                        tty.insert_flags(TtyFlags::KEY_TIMER);
                        tty.feed_input(&[b"\x1b".as_slice(), report].concat());
                    });
                    assert!(terminal_input_next(core, client));
                    with_tty(&mut |tty| {
                        assert_eq!(tty.input(), report);
                        assert_eq!(tty.last_mouse(), (4, 7, 1));
                        assert!(
                            !tty.flags()
                                .contains(TtyFlags::BRACKET_PASTE)
                        );
                        tty.insert_flags(TtyFlags::KEY_TIMER);
                    });
                    assert!(terminal_input_next(core, client));
                    with_tty(&mut |tty| {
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
                    clients.with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .set_session(None)
                    });
                    crate::command::queue::cmdq_next(
                        core.command_borrow(),
                        Some(client),
                        &mut driver.io_context(),
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        #[test]
        fn reply_payloads_are_owned_without_committing_terminal_state() {
            let core = test_core();
            let mux = core.mux_borrow();
            let formats = core.format_borrow();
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
                    tty_keys_decode((mux.widths(), formats.characters()), &mut tty, false, b"payload");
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
                tty_keys_decode((mux.widths(), formats.characters()), &mut tty, false, b"clipboard");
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
            let (_, action) = tty_keys_decode((mux.widths(), formats.characters()), &mut tty, false, b"palette");
            assert!(matches!(
                action,
                ReplyAction::Palette {
                    index: 1,
                    colour: Colour::Rgb(255, 0, 0)
                }
            ));
        }

        #[test]
        fn colour_commit_cancels_the_timer_and_partial_input_does_not_apply() {
            let fixture = Fixture::new();
            let core = fixture.core();
            let escape_time = crate::config::options::OptionDef::find(b"escape-time").unwrap();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(escape_time, None);
            let session = crate::client::test_support::session(core, b"colours");
            core.client_borrow()
                .with_registry_and_clients_mut(|models, clients| {
                    clients
                        .client_mut(fixture.client_key())
                        .unwrap()
                        .set_session(models.session(session));
                });
            fixture.with_registered_tty(|tty| {
                tty.insert_flags(TtyFlags::WAIT_FOREGROUND | TtyFlags::KEY_TIMER);
                tty.feed_input(b"\x1b]10;rgb:0000/0000/0000");
            });
            assert!(!terminal_input_next(core, fixture.client_key()));
            fixture.with_registered_tty(|tty| {
                assert_eq!(tty.reported_colours(), (None, None));
                assert!(
                    tty.flags()
                        .contains(TtyFlags::WAIT_FOREGROUND | TtyFlags::KEY_TIMER)
                );
                tty.feed_input(b"\x07");
            });
            assert!(terminal_input_next(core, fixture.client_key()));
            fixture.with_registered_tty(|tty| {
                assert!(
                    tty.input()
                        .is_empty()
                );
                assert_eq!(tty.reported_colours(), (Some(Colour::Rgb(0, 0, 0)), None));
                assert!(
                    !tty.flags()
                        .intersects(TtyFlags::KEY_TIMER | TtyFlags::WAIT_FOREGROUND)
                );
                assert_eq!(
                    tty.size(),
                    Size {
                        width: 80,
                        height: 24
                    }
                );
            });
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

    #[test]
    fn key_event_keeps_its_own_terminal_bytes() {
        let mut terminal_input = vec![0x1b, b'[', b'A'];
        let event = crate::client::from_terminal(TerminalKeyInput::new(
            Key::NONE,
            MouseEvent::default(),
            terminal_input
                .as_slice()
                .into(),
        ));

        terminal_input.fill(0);

        assert_eq!(
            event
                .bytes
                .as_ref(),
            b"\x1b[A"
        );
    }

    mod feature_replies {
        use super::*;
        use crate::tty::features::tty_get_features;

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
                        .to_bytes()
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
            assert_eq!(tty_get_features(terminal.term_features()).to_bytes(), b"sync");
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
        use crate::app::core::test_support::test_core;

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
            let ctype = test_core();

            // When
            let key = extended_key(
                ctype
                    .mux_borrow()
                    .widths(),
                ctype
                    .format_borrow()
                    .characters(),
                0x1f600,
                1,
                None,
            );

            // Then
            assert_eq!(
                key,
                Key::from_name(
                    ctype
                        .mux_borrow()
                        .widths(),
                    ctype
                        .format_borrow()
                        .characters(),
                    "😀".as_bytes()
                )
            );
            assert!(key.is_some_and(Key::is_unicode), "{key:?}");
        }

        #[test]
        fn extended_keys_keep_the_c_rules() {
            let core = crate::app::core::test_support::test_core();
            let control_a = Key::from_char('a') | KeyModifiers::CTRL;
            let widths = core
                .mux_borrow()
                .widths();
            let characters = core
                .format_borrow()
                .characters();
            assert_eq!(extended_key(widths, characters, 97, 5, None), Some(control_a));
            assert_eq!(extended_key(widths, characters, 9, 2, None), Some(Key::BTAB));
            assert_eq!(extended_key(widths, characters, 65, 2, None), Some(Key::from_char('A')));
            assert_eq!(extended_key(widths, characters, 0x7f, 1, Some(0x7f)), Some(Key::BSPACE));
            // UTF-8 as tmux selects it encodes code points past U+10FFFF, so the key is the packed four-byte
            // character `F4 90 80 80`, as the C build gives under its UTF-8 LC_CTYPE.
            assert_eq!(extended_key(widths, characters, 0x11_0000, 1, None), Some(Key::from(1_140_850_688_u64)));
            let mut terminal = Tty::new();
            super::register_test_client(&mut terminal, &core, b"extended");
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
            type ReplyParser = fn(&[u8]) -> std::result::Result<usize, Unparsed>;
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
