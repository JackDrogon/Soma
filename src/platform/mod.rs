use std::ffi::CStr;
use std::io::{self, Write};

pub(crate) mod account;
pub(crate) mod base64;
pub(crate) mod bytes;
pub mod compat;
pub(crate) mod fnmatch;
pub mod osdep_linux;
pub(crate) mod posix_regex;
pub(crate) mod pty;
pub(crate) mod time;

// The fixed Linux baseline's <paths.h> values (`_PATH_BSHELL`, …) that tmux uses. They are C strings because the
// shell path is also the exec fallback.
pub(crate) const PATH_BSHELL: &CStr = c"/bin/sh";
pub(crate) const PATH_DEFPATH: &CStr = c"/usr/bin:/bin";
pub(crate) const PATH_TMP: &CStr = c"/tmp/";
pub(crate) const PATH_TTY: &CStr = c"/dev/tty";

/// C `isspace` in the C and UTF-8 locales tmux runs under. Unlike
/// [`u8::is_ascii_whitespace`] it includes the vertical tab.
#[inline]
pub(crate) const fn is_c_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// Reads all of `bytes` as one C floating constant, the numbers tmux accepts in `#{e|…}` expressions and as
/// `run-shell -d` delays: leading white space, a sign, then a decimal or hexadecimal float, `inf`/`infinity` or
/// `nan` with an optional `(n-char-sequence)`, in the C locale. Empty input reads as 0, as it did in tmux,
/// where `strtod` converted nothing and still stopped at the end.
pub(crate) fn parse_c_float(bytes: &[u8]) -> Option<f64> {
    let space = bytes
        .iter()
        .take_while(|&&byte| is_c_space(byte))
        .count();
    let (negative, sign) = match bytes.get(space) {
        Some(b'-') => (true, 1),
        Some(b'+') => (false, 1),
        _ => (false, 0),
    };
    let start = space + sign;
    let (magnitude, length) = match unsigned_float(&bytes[start..]) {
        Some(number) => number,
        None if bytes.is_empty() => return Some(0.0),
        None => return None,
    };
    if start + length != bytes.len() {
        return None;
    }
    Some(if negative { -magnitude } else { magnitude })
}

/// The longest unsigned C float at the start of `bytes` and its length: `inf`/`infinity`, `nan` with an optional
/// `(n-char-sequence)`, a hexadecimal float after `0x`, or a decimal float.
fn unsigned_float(bytes: &[u8]) -> Option<(f64, usize)> {
    if starts_with_ignore_case(bytes, b"inf") {
        let length = if starts_with_ignore_case(bytes, b"infinity") {
            8
        } else {
            3
        };
        return Some((f64::INFINITY, length));
    }
    if starts_with_ignore_case(bytes, b"nan") {
        return Some((f64::NAN, 3 + nan_payload_length(&bytes[3..])));
    }
    // `0x` without a hexadecimal digit is the decimal `0` followed by `x`.
    if starts_with_ignore_case(bytes, b"0x")
        && let Some(length) = float_length(&bytes[2..], true)
    {
        return Some((hex_float_magnitude(&bytes[2..2 + length]), 2 + length));
    }
    let length = float_length(bytes, false)?;
    // The scanned digits, point and exponent are ASCII and also form a Rust float literal.
    let value = std::str::from_utf8(&bytes[..length])
        .ok()?
        .parse()
        .ok()?;
    Some((value, length))
}

fn starts_with_ignore_case(bytes: &[u8], prefix: &[u8]) -> bool {
    bytes
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

/// `(` letters, digits or `_` `)` after `nan`; without the closing parenthesis only `nan` is a number.
fn nan_payload_length(bytes: &[u8]) -> usize {
    let Some(rest) = bytes.strip_prefix(b"(") else {
        return 0;
    };
    let payload = rest
        .iter()
        .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
        .count();
    if rest.get(payload) == Some(&b')') {
        payload + 2
    } else {
        0
    }
}

/// Length of digits with at most one point, then an exponent if its marker, optional sign and digits are all
/// there; `None` without a single significand digit. Hexadecimal floats use `p` and a decimal exponent.
fn float_length(bytes: &[u8], hexadecimal: bool) -> Option<usize> {
    let is_digit = |byte: &u8| {
        if hexadecimal {
            byte.is_ascii_hexdigit()
        } else {
            byte.is_ascii_digit()
        }
    };
    let digits_from = |start: usize| {
        bytes[start..]
            .iter()
            .take_while(|byte| is_digit(byte))
            .count()
    };
    let mut length = digits_from(0);
    let mut digits = length;
    if bytes.get(length) == Some(&b'.') {
        let fraction = digits_from(length + 1);
        length += 1 + fraction;
        digits += fraction;
    }
    if digits == 0 {
        return None;
    }
    let marker = if hexadecimal { b'p' } else { b'e' };
    if bytes
        .get(length)
        .is_some_and(|byte| byte.to_ascii_lowercase() == marker)
    {
        let sign = usize::from(matches!(bytes.get(length + 1), Some(b'+' | b'-')));
        let exponent = bytes[length + 1 + sign..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if exponent != 0 {
            length += 1 + sign + exponent;
        }
    }
    Some(length)
}

/// The value of a hexadecimal float's digits after `0x`, rounded to nearest even as C does; `digits` are
/// hexadecimal digits with at most one point, then an optional `p` exponent.
pub(crate) fn hex_float_magnitude(digits: &[u8]) -> f64 {
    let (mantissa, exponent) = match digits
        .iter()
        .position(|byte| byte.eq_ignore_ascii_case(&b'p'))
    {
        Some(marker) => (&digits[..marker], &digits[marker + 1..]),
        None => (digits, &b""[..]),
    };

    // Step 1: the binary exponent. It saturates far beyond anything the
    // mantissa digits of a real input could offset.
    const EXPONENT_LIMIT: i64 = 1 << 40;
    let (negative, exponent_digits) = match exponent.split_first() {
        Some((b'-', rest)) => (true, rest),
        Some((b'+', rest)) => (false, rest),
        _ => (false, exponent),
    };
    let magnitude = exponent_digits
        .iter()
        .fold(0i64, |value, &digit| (value * 10 + i64::from(digit - b'0')).min(EXPONENT_LIMIT));
    let mut scale = if negative { -magnitude } else { magnitude };

    // Step 2: the significand. At least 61 significant bits are kept, enough
    // to round to 53; later digits only matter as "nonzero".
    let mut significand = 0u64;
    let mut inexact = false;
    let mut after_point = false;
    for &byte in mantissa {
        let Some(digit) = char::from(byte).to_digit(16) else {
            after_point = true;
            continue;
        };
        if significand >> 60 == 0 {
            significand = significand << 4 | u64::from(digit);
            if after_point {
                scale -= 4;
            }
        } else {
            inexact |= digit != 0;
            if !after_point {
                scale += 4;
            }
        }
    }
    round_to_f64(significand, scale, inexact)
}

/// `significand * 2^exponent` rounded to the nearest `f64`, ties to even;
/// `inexact` says nonzero bits below the significand were dropped.
fn round_to_f64(significand: u64, exponent: i64, inexact: bool) -> f64 {
    if significand == 0 {
        return 0.0;
    }
    let shift = significand.leading_zeros();
    let (significand, exponent) = (significand << shift, exponent - i64::from(shift));
    let leading_bit = exponent + 63;
    if leading_bit > 1023 {
        return f64::INFINITY;
    }
    // 53 bits for a normal value, fewer as it sinks below 2^-1022.
    let kept = (leading_bit + 1075).min(53);
    if kept < 0 {
        return 0.0;
    }
    let dropped = 64 - kept as u32;
    let mantissa = significand
        .checked_shr(dropped)
        .unwrap_or(0);
    let remainder = significand & (u64::MAX >> kept);
    let half = 1u64 << (dropped - 1);
    let round_up = remainder > half || (remainder == half && (inexact || mantissa & 1 == 1));
    let mantissa = mantissa + u64::from(round_up);

    // The rounded value is representable, so scaling it by a power of two is exact.
    let scale = exponent + i64::from(dropped);
    let power_of_two = if scale >= -1022 {
        f64::from_bits(((scale + 1023) as u64) << 52)
    } else {
        f64::from_bits(1 << (scale + 1074))
    };
    mantissa as f64 * power_of_two
}

/// Writes raw chunks to the process standard output under one stream lock.
pub(crate) fn write_stdout(chunks: &[&[u8]]) {
    write_chunks(io::stdout().lock(), chunks);
}

/// Preserves an explicit standard-output flush point.
pub(crate) fn flush_stdout() {
    let _ = io::stdout().flush();
}

/// Writes raw chunks to the process standard error under one stream lock.
pub(crate) fn write_stderr(chunks: &[&[u8]]) {
    write_chunks(io::stderr().lock(), chunks);
}

fn write_chunks(mut output: impl Write, chunks: &[&[u8]]) {
    // The replaced C callers ignored stream errors; keep their best-effort policy.
    for chunk in chunks {
        if output
            .write_all(chunk)
            .is_err()
        {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PATH_BSHELL;
    use crate::config::options::OptionDef;

    /// Given the fixed Linux shell, when the option default is read, then both boundaries use `/bin/sh`.
    #[test]
    fn shell_option_default_is_the_platform_shell() {
        let definition = OptionDef::find(b"default-shell").expect("default-shell is in the option table");
        let default = definition
            .default_string
            .expect("a string option has a default");
        assert_eq!(default.as_bytes(), PATH_BSHELL.to_bytes());
        assert_eq!(default, "/bin/sh", "the option shell changed");
        assert_eq!(PATH_BSHELL.to_bytes_with_nul(), b"/bin/sh\0", "the exec shell changed");
    }

    mod input_buffer_default {
        use super::*;

        /// Given default input limits, when the schema and parser are queried, then both use one MiB.
        #[test]
        fn option_and_parser_keep_the_same_byte_limit() {
            // Given / When
            let definition = OptionDef::find(b"input-buffer-size").expect("input buffer option exists");
            // Then
            assert_eq!(definition.default_number, 1_048_576, "the option default changed");
            assert_eq!(definition.minimum, 1_048_576, "the minimum allocation changed");
            assert_eq!(crate::terminal::input::INPUT_BUF_DEFAULT_SIZE, 1_048_576, "the parser limit changed");
        }
    }

    mod c_floats {
        use super::super::parse_c_float;

        /// Given whole and partial numbers, when read, then only input `strtod` consumes to its end is a number.
        /// The expectations were taken from glibc `strtod` in the C locale.
        #[test]
        fn only_complete_c_float_constants_are_numbers() {
            for (input, expected) in [
                (b"".as_slice(), Some(0.0)),
                (b" \t", None),
                (b"+", None),
                (b"\xff2", None),
                (b" \t+2.5", Some(2.5)),
                (b" \t+2.5tail", None),
                (b"1 ", None),
                (b"3\0hidden", None),
                (b"0x1.8p+2", Some(6.0)),
                (b"1e+", None),
                (b"-2", Some(-2.0)),
                (b"1e9999", Some(f64::INFINITY)),
                (b"-INFINITY", Some(f64::NEG_INFINITY)),
                (b"1e-9999", Some(0.0)),
                (b".5", Some(0.5)),
                (b"5.", Some(5.0)),
                (b".", None),
                (b"-.e1", None),
                (b"1.e2", Some(100.0)),
                (b"1e", None),
                (b"1E-2", Some(0.01)),
                (b"\x0b\x0c\r\n7", Some(7.0)),
                (b"0x", None),
                (b"0xg", None),
                (b"0x.8", Some(0.5)),
                (b"0x.", None),
                (b"0x1p", None),
                (b"  -0X1P-1", Some(-0.5)),
                (b"0x1fffffffffffff8p-4", Some(9007199254740992.0)),
                (b"0x1p-1075", Some(0.0)),
                (b"0x1p-1074", Some(5e-324)),
                (b"0x1p9999", Some(f64::INFINITY)),
                (b"infinity", Some(f64::INFINITY)),
                (b"infinit", None),
                (b"InF", Some(f64::INFINITY)),
                (b"in", None),
                (b"123456789012345678901234567890", Some(1.2345678901234568e29)),
                (b"2.2250738585072011e-308", Some(2.225073858507201e-308)),
            ] {
                assert_eq!(parse_c_float(input), expected, "{input:?}");
            }
        }

        /// Given NaN spellings and negative zero, when read, then signs survive and payloads need both parentheses.
        #[test]
        fn special_values_keep_signs_and_need_complete_payloads() {
            assert!(parse_c_float(b"nan").is_some_and(f64::is_nan));
            assert!(parse_c_float(b"-nan").is_some_and(|nan| nan.is_nan() && nan.is_sign_negative()));
            assert_eq!(parse_c_float(b"-0").map(f64::to_bits), Some((-0.0f64).to_bits()));
            for input in [b"nan()".as_slice(), b"NaN(a_1)", b"nan(payload)"] {
                assert!(parse_c_float(input).is_some_and(f64::is_nan), "{input:?}");
            }
            for input in [b"nan(".as_slice(), b"nan(a-b)", b"nanx"] {
                assert_eq!(parse_c_float(input), None, "{input:?}");
            }
        }
    }
}
