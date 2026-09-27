//! OpenBSD `strtonum(3)`, adapted from tmux `compat/strtonum.c`
//! (Copyright (c) 2004 Ted Unangst and Todd Miller).
//!
//! Parses a base-10 `long long` the way `strtoll` does (leading C-locale
//! whitespace, an optional sign) but rejects trailing bytes and out-of-range
//! values instead of truncating or clamping.

use core::ffi::{CStr, c_char};
use std::ptr;

use crate::platform::is_c_space;

/// Why a string is not a number within the requested range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StrtonumError {
    /// No digits, trailing bytes, or `min > max`.
    Invalid,
    TooSmall,
    TooLarge,
}

impl StrtonumError {
    /// The exact bytes tmux prints for this error.
    pub(crate) const fn as_bytes(self) -> &'static [u8] {
        match self {
            Self::Invalid => b"invalid",
            Self::TooSmall => b"too small",
            Self::TooLarge => b"too large",
        }
    }

    /// The message tmux prints after the offending value.
    #[inline]
    pub(crate) const fn as_cstr(self) -> &'static CStr {
        match self {
            Self::Invalid => c"invalid",
            Self::TooSmall => c"too small",
            Self::TooLarge => c"too large",
        }
    }
}

/// Parses `src` as a decimal number in `min..=max`.
pub(crate) fn strtonum_bytes(src: &[u8], min: i64, max: i64) -> Result<i64, StrtonumError> {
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

/// C adapter for `strtonum(3)`: returns 0 and points `*errstrp` at the reason on
/// failure, or stores null on success. Unlike libc it does not set `errno`: no
/// caller reads it, every one checks `errstr`.
///
/// # Safety
/// `numstr` must be a C string; `errstrp` must be null or writable.
pub(crate) unsafe fn strtonum(
    numstr: *const c_char,
    minval: i64,
    maxval: i64,
    errstrp: *mut *const c_char,
) -> i64 {
    // SAFETY: the caller guarantees `numstr` is a C string.
    let src = unsafe { CStr::from_ptr(numstr) }.to_bytes();
    let result = strtonum_bytes(src, minval, maxval);
    let errstr = result
        .err()
        .map_or(ptr::null(), |error| {
            error
                .as_cstr()
                .as_ptr()
        });
    if !errstrp.is_null() {
        // SAFETY: the caller guarantees a non-null `errstrp` is writable.
        unsafe { *errstrp = errstr };
    }
    result.unwrap_or(0)
}

// The byte parser replaced the C2Rust translation (over libc `strtoll`) after a
// differential run over every string of up to four bytes from digits, signs,
// C spaces, `x` and 0xa0, the i64 edges and 100,000 random strings, each against
// seven bound pairs (812,798 calls; identical value, errstr and errno). The
// adapter has since stopped writing errno, which no caller reads. These cases
// pin each rule.
#[cfg(test)]
mod tests {
    use super::*;
    use StrtonumError::{Invalid, TooLarge, TooSmall};

    #[test]
    fn accepts_leading_c_space_and_a_sign() {
        assert_eq!(strtonum_bytes(b"42", 0, 100), Ok(42));
        assert_eq!(strtonum_bytes(b" \t\x0b+007", 0, 100), Ok(7));
        assert_eq!(strtonum_bytes(b"-5", -5, 5), Ok(-5));
    }

    #[test]
    fn rejects_empty_trailing_and_non_c_space() {
        for src in [&b""[..], b"-", b" ", b"12x", b"1 ", b"\xa012", b"0x1", b"12\0ignored"] {
            assert_eq!(strtonum_bytes(src, i64::MIN, i64::MAX), Err(Invalid), "{src:?}");
        }
        assert_eq!(strtonum_bytes(b"1", 5, 1), Err(Invalid));
    }

    #[test]
    fn range_errors_follow_the_side_even_on_overflow() {
        assert_eq!(strtonum_bytes(b"9223372036854775807", i64::MIN, i64::MAX), Ok(i64::MAX));
        assert_eq!(strtonum_bytes(b"-9223372036854775808", i64::MIN, i64::MAX), Ok(i64::MIN));
        assert_eq!(strtonum_bytes(b"9223372036854775808", i64::MIN, i64::MAX), Err(TooLarge));
        assert_eq!(strtonum_bytes(b"-9223372036854775809", 0, 1), Err(TooSmall));
        assert_eq!(strtonum_bytes(b"101", 0, 100), Err(TooLarge));
        assert_eq!(strtonum_bytes(b"0", 1, i64::MAX), Err(TooSmall));
    }

    #[test]
    fn c_adapter_reports_through_errstr() {
        let mut errstr: *const c_char = c"sentinel".as_ptr();
        let value = unsafe { strtonum(c"12".as_ptr(), 0, 100, &raw mut errstr) };
        assert_eq!((value, errstr.is_null()), (12, true));

        let value = unsafe { strtonum(c"200".as_ptr(), 0, 100, &raw mut errstr) };
        assert_eq!((value, unsafe { CStr::from_ptr(errstr) }), (0, c"too large"));

        let value = unsafe { strtonum(c"x".as_ptr(), 0, 100, ptr::null_mut()) };
        assert_eq!(value, 0);
    }

    #[test]
    fn errors_expose_the_exact_printed_bytes() {
        assert_eq!(Invalid.as_bytes(), b"invalid");
        assert_eq!(TooSmall.as_bytes(), b"too small");
        assert_eq!(TooLarge.as_bytes(), b"too large");
    }
}
