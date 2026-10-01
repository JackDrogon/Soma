#![allow(unsafe_code)]

use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
use bstr::BString;
use std::ptr;

/// Returns glibc's locale-dependent error bytes, including diagnostics for unknown errno values.
pub(crate) fn strerror(errno: i32) -> BString {
    let mut bytes = vec![0; 32];
    // glibc returns EINVAL even when it truncates an unknown-error diagnostic, so also check for a full buffer.
    // SAFETY: bytes is exclusively borrowed, writable for its full length, and never retained by strerror_r.
    while unsafe { nix::libc::strerror_r(errno, bytes.as_mut_ptr() as *mut _, bytes.len()) } == nix::libc::ERANGE
        || bytes[bytes.len() - 2] != 0
    {
        bytes.resize(bytes.len() * 2, 0);
    }
    bytes.truncate(c_string_bytes(&bytes).len());
    bytes.into()
}

/// Parses the first C string in `bytes` with the process locale's libc numeric rules.
///
/// The consumed byte count includes leading whitespace only when a number was read.
/// Empty input and failed conversions both return `(0.0, 0)`, as `strtod` does.
pub(crate) fn strtod(bytes: &[u8]) -> (f64, usize) {
    let input = build_c_string_or_fatal(|output| output.bytes(bytes));
    let mut end = ptr::null_mut();
    // SAFETY: input is live and terminated; libc sets end within this same allocation, including its NUL.
    unsafe {
        let value = nix::libc::strtod(input.as_ptr(), &mut end);
        let consumed = end.offset_from(input.as_ptr()) as usize;
        (value, consumed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod numeric_prefixes {
        use super::*;

        /// Given complete and partial byte inputs, when parsed, then the value and libc end offset are retained.
        #[test]
        fn offsets_follow_libc_conversion_boundaries() {
            // Given
            for (input, expected, consumed) in [
                (b"".as_slice(), 0.0, 0),
                (b" \t", 0.0, 0),
                (b"+", 0.0, 0),
                (b"\xff2", 0.0, 0),
                (b" \t+2.5tail", 2.5, 6),
                (b"0x1.8p+2!", 6.0, 8),
                (b"1e+", 1.0, 1),
                (b"-2\xff", -2.0, 2),
                (b"3\0hidden", 3.0, 1),
                (b"1e9999", f64::INFINITY, 6),
                (b"-INFINITY", f64::NEG_INFINITY, 9),
                (b"1e-9999", 0.0, 7),
            ] {
                // When
                let actual = strtod(input);
                // Then
                assert_eq!(actual, (expected, consumed), "{input:?}");
            }
        }

        /// Given NaN payloads and negative zero, when parsed, then libc's special values are not normalized.
        #[test]
        fn special_values_preserve_signs_and_consumption() {
            // Given / When
            let (nan, consumed) = strtod(b"nan(payload)rest");
            let (negative_nan, negative_consumed) = strtod(b"-nan");
            let (zero, zero_consumed) = strtod(b"-0");
            // Then
            assert!(nan.is_nan());
            assert_eq!(consumed, 12);
            assert!(negative_nan.is_nan() && negative_nan.is_sign_negative());
            assert_eq!(negative_consumed, 4);
            assert_eq!(zero.to_bits(), (-0.0f64).to_bits());
            assert_eq!(zero_consumed, 2);
        }
    }
}
