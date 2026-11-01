//! C-style decimal number conversion over byte slices.

use crate::utf8::bytes::is_c_space;

/// Scans a decimal prefix like glibc `%u`: leading C whitespace, an optional sign,
/// then digits. Trailing bytes are ignored; missing digits return `None`.
/// Magnitudes saturate at `u64::MAX`; representable negatives wrap before narrowing to `u32`.
///
/// # Examples
///
/// ```
/// use soma_text::number::scan_unsigned_prefix;
///
/// assert_eq!(scan_unsigned_prefix(b" \t+12ms"), Some(12));
/// assert_eq!(scan_unsigned_prefix(b"-1"), Some(u32::MAX));
/// assert_eq!(scan_unsigned_prefix(b"4294967296tail"), Some(0));
/// assert_eq!(scan_unsigned_prefix(b"18446744073709551616"), Some(u32::MAX));
/// assert_eq!(scan_unsigned_prefix(b"+ 1"), None);
/// ```
pub fn scan_unsigned_prefix(input: &[u8]) -> Option<u32> {
    let start = input
        .iter()
        .position(|byte| !is_c_space(*byte))?;
    let (negative, digits) = match &input[start..] {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        rest => (false, rest),
    };
    let length = digits
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if length == 0 {
        return None;
    }
    let value = match decimal_value(&digits[..length]) {
        None => u64::MAX,
        // glibc negates representable external negative values before narrowing to unsigned int.
        Some(value) if negative => value.wrapping_neg(),
        Some(value) => value,
    };
    Some(value as u32)
}

/// The value of ASCII `digits`; `None` past `u64::MAX`.
/// The caller has already checked every byte is a decimal digit; no input is consumed.
///
/// # Examples
///
/// ```
/// use soma_text::number::decimal_value;
///
/// assert_eq!(decimal_value(b"0042"), Some(42));
/// assert_eq!(decimal_value(b"18446744073709551615"), Some(u64::MAX));
/// assert_eq!(decimal_value(b"18446744073709551616"), None);
/// assert_eq!(decimal_value(b""), Some(0));
/// ```
pub fn decimal_value(digits: &[u8]) -> Option<u64> {
    digits
        .iter()
        .try_fold(0u64, |value, digit| {
            value
                .checked_mul(10)?
                .checked_add(u64::from(digit - b'0'))
        })
}

#[cfg(test)]
mod tests {
    use super::scan_unsigned_prefix;

    #[test]
    fn scan_unsigned_prefix_keeps_c_whitespace() {
        for space in [b' ', b'\t', b'\n', 0x0b, 0x0c, b'\r'] {
            assert_eq!(scan_unsigned_prefix(&[space, b'1', b'2']), Some(12), "{space:#04x}");
            assert_eq!(scan_unsigned_prefix(&[space]), None, "{space:#04x}");
        }
        assert_eq!(scan_unsigned_prefix(b" \t\n\x0b\x0c\r12"), Some(12));
        for byte in [0, 0x08, 0x0e, 0x85, 0xa0, 0xff] {
            assert_eq!(scan_unsigned_prefix(&[byte, b'1', b'2']), None, "{byte:#04x}");
        }
    }

    #[test]
    fn scan_unsigned_prefix_requires_digits_immediately_after_the_sign() {
        for (input, expected) in [
            (b"+12".as_slice(), Some(12)),
            (b"-12", Some(u32::MAX - 11)),
            (b"-0", Some(0)),
            (b" \t-1tail", Some(u32::MAX)),
            (b"", None),
            (b"+", None),
            (b"-", None),
            (b"+ 1", None),
            (b"-\t1", None),
            (b"++1", None),
            (b"--1", None),
            (b"+-1", None),
            (b"-+1", None),
        ] {
            assert_eq!(scan_unsigned_prefix(input), expected, "{input:?}");
        }
    }

    #[test]
    fn scan_unsigned_prefix_ignores_the_suffix() {
        for input in [b"12ms".as_slice(), b"12 34", b"12+34", b"12\0\xff", b"00012x"] {
            assert_eq!(scan_unsigned_prefix(input), Some(12), "{input:?}");
        }
        assert_eq!(scan_unsigned_prefix(b"0x12"), Some(0));
        assert_eq!(scan_unsigned_prefix(b"x12"), None);
    }

    #[test]
    fn scan_unsigned_prefix_saturates_u64_before_narrowing_to_u32() {
        for (input, expected) in [
            (b"4294967295".as_slice(), u32::MAX),
            (b"4294967296", 0),
            (b"4294967297tail", 1),
            (b"-4294967296", 0),
            (b"-4294967297tail", u32::MAX),
            (b"18446744073709551614", u32::MAX - 1),
            (b"18446744073709551615", u32::MAX),
            (b"-18446744073709551614", 2),
            (b"-18446744073709551615", 1),
            (b"18446744073709551616", u32::MAX),
            (b"-18446744073709551616", u32::MAX),
            (b"+184467440737095516160tail", u32::MAX),
            (b"-184467440737095516160tail", u32::MAX),
        ] {
            assert_eq!(scan_unsigned_prefix(input), Some(expected), "{input:?}");
        }
    }
}
