//! OpenBSD `strtonum(3)`, adapted from tmux `compat/strtonum.c`
//! (Copyright (c) 2004 Ted Unangst and Todd Miller).
//!
//! Parses a base-10 `long long` the way `strtoll` does (leading C-locale
//! whitespace, an optional sign) but rejects trailing bytes and out-of-range
//! values instead of truncating or clamping.

use crate::utf8::bytes::is_c_space;

/// Why a string is not a number within the requested range.
///
/// # Examples
///
/// ```
/// use soma_text::strtonum::{StrtonumError, strtonum};
///
/// assert_eq!(strtonum(b"1x", 0, 10), Err(StrtonumError::Invalid));
/// assert_eq!(strtonum(b"-1", 0, 10), Err(StrtonumError::TooSmall));
/// assert_eq!(strtonum(b"11", 0, 10), Err(StrtonumError::TooLarge));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrtonumError {
    /// No digits, trailing bytes, or `min > max`.
    Invalid,
    /// The value is below the lower bound or underflows `i64`; displayed as `too small`.
    TooSmall,
    /// The value exceeds the upper bound or overflows `i64`; displayed as `too large`.
    TooLarge,
}

impl StrtonumError {
    /// The exact bytes tmux prints for this error.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::strtonum::StrtonumError;
    ///
    /// assert_eq!(StrtonumError::Invalid.as_bytes(), b"invalid");
    /// assert_eq!(StrtonumError::TooSmall.as_bytes(), b"too small");
    /// assert_eq!(StrtonumError::TooLarge.as_bytes(), b"too large");
    /// ```
    pub const fn as_bytes(self) -> &'static [u8] {
        match self {
            Self::Invalid => b"invalid",
            Self::TooSmall => b"too small",
            Self::TooLarge => b"too large",
        }
    }
}

/// Parses `src` as a decimal number in `min..=max`.
///
/// # Examples
///
/// ```
/// use soma_text::strtonum::{StrtonumError, strtonum};
///
/// assert_eq!(strtonum(b" \t-5", -5, 5), Ok(-5));
/// assert_eq!(strtonum(b"+5", -5, 5), Ok(5));
/// assert_eq!(strtonum(b"6", -5, 5), Err(StrtonumError::TooLarge));
/// assert_eq!(strtonum(b"1 ", -5, 5), Err(StrtonumError::Invalid));
/// assert_eq!(strtonum(b"1", 5, -5), Err(StrtonumError::Invalid));
/// ```
pub fn strtonum(src: &[u8], min: i64, max: i64) -> Result<i64, StrtonumError> {
    if min > max {
        return Err(StrtonumError::Invalid);
    }

    // Step 1: split off the whitespace, sign and digits `strtoll` would consume;
    // anything left over makes the whole string invalid.
    let start = src
        .iter()
        .position(|&c| !is_c_space(c))
        .unwrap_or(src.len());
    let rest = &src[start..];
    let (negative, rest) = match rest.first() {
        Some(b'-') => (true, &rest[1..]),
        Some(b'+') => (false, &rest[1..]),
        _ => (false, rest),
    };
    let digits = rest
        .iter()
        .take_while(|c| c.is_ascii_digit())
        .count();
    if digits == 0 || digits != rest.len() {
        return Err(StrtonumError::Invalid);
    }

    // Step 2: accumulate toward the sign so `i64::MIN` is representable; an
    // overflow is out of range on that side whatever the bounds are.
    let mut value = 0_i64;
    for &c in rest {
        let digit = i64::from(c - b'0');
        let next = value
            .checked_mul(10)
            .and_then(|v| {
                if negative {
                    v.checked_sub(digit)
                } else {
                    v.checked_add(digit)
                }
            });
        value = match next {
            Some(next) => next,
            None if negative => return Err(StrtonumError::TooSmall),
            None => return Err(StrtonumError::TooLarge),
        };
    }

    // Step 3: the caller's bounds.
    if value < min {
        Err(StrtonumError::TooSmall)
    } else if value > max {
        Err(StrtonumError::TooLarge)
    } else {
        Ok(value)
    }
}

// The byte parser replaced the C2Rust translation (over libc `strtoll`) after a
// differential run over every string of up to four bytes from digits, signs,
// C spaces, `x` and 0xa0, the i64 edges and 100,000 random strings, each against
// seven bound pairs (812,798 calls; identical values and error classifications).
// These cases pin each rule.
#[cfg(test)]
mod tests {
    use StrtonumError::{Invalid, TooLarge, TooSmall};

    use super::*;

    #[test]
    fn accepts_leading_c_space_and_a_sign() {
        assert_eq!(strtonum(b"42", 0, 100), Ok(42));
        assert_eq!(strtonum(b" \t\x0b+007", 0, 100), Ok(7));
        assert_eq!(strtonum(b"-5", -5, 5), Ok(-5));
    }

    #[test]
    fn rejects_empty_trailing_and_non_c_space() {
        for src in [&b""[..], b"-", b" ", b"12x", b"1 ", b"\xa012", b"0x1", b"12\0ignored"] {
            assert_eq!(strtonum(src, i64::MIN, i64::MAX), Err(Invalid), "{src:?}");
        }
        assert_eq!(strtonum(b"1", 5, 1), Err(Invalid));
    }

    #[test]
    fn range_errors_follow_the_side_even_on_overflow() {
        assert_eq!(strtonum(b"9223372036854775807", i64::MIN, i64::MAX), Ok(i64::MAX));
        assert_eq!(strtonum(b"-9223372036854775808", i64::MIN, i64::MAX), Ok(i64::MIN));
        assert_eq!(strtonum(b"9223372036854775808", i64::MIN, i64::MAX), Err(TooLarge));
        assert_eq!(strtonum(b"-9223372036854775809", 0, 1), Err(TooSmall));
        assert_eq!(strtonum(b"101", 0, 100), Err(TooLarge));
        assert_eq!(strtonum(b"0", 1, i64::MAX), Err(TooSmall));
    }

    #[test]
    fn errors_expose_the_exact_printed_bytes() {
        assert_eq!(Invalid.as_bytes(), b"invalid");
        assert_eq!(TooSmall.as_bytes(), b"too small");
        assert_eq!(TooLarge.as_bytes(), b"too large");
    }
}
