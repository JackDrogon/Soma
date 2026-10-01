//! Locale-sensitive libc conversions, preserving tmux's non-Unicode wide characters.
#![allow(unsafe_code)]

use std::ffi::CStr;
use std::ptr;

use nix::errno::Errno;

use crate::platform::libc_bindings::{__ctype_get_mb_cur_max, mbtowc, strtoull, wctomb, wcwidth};

/// Decodes the first character; NUL is not a character, and failures leave the conversion state alone.
pub(crate) fn decode(bytes: &[u8]) -> Result<Option<i32>, Errno> {
    let mut codepoint = 0;
    let input = bytes.as_ptr();
    // SAFETY: the input is readable for its length and the output is a writable wchar_t.
    let size = unsafe { mbtowc(&raw mut codepoint, input.cast(), bytes.len()) };
    match size {
        -1 => Err(Errno::last()),
        0 => Ok(None),
        _ => Ok(Some(codepoint)),
    }
}

/// Clears the partial state after a failed multibyte decode, as tmux's character decoder does.
pub(crate) fn reset_decode() {
    // SAFETY: a null input only resets libc's conversion state; no pointer is accessed.
    unsafe { mbtowc(ptr::null_mut(), ptr::null(), __ctype_get_mb_cur_max()) };
}

/// The locale's column count, including its negative result for nonprinting code points.
pub(crate) fn width(codepoint: i32) -> i32 {
    // SAFETY: wcwidth only consults the locale and accepts any wchar_t value.
    unsafe { wcwidth(codepoint) }
}

/// Encodes into MB_LEN_MAX bytes. Character conversion resets on error; command escapes do not.
pub(crate) fn encode(codepoint: i32, output: &mut [u8; 16], reset_on_error: bool) -> Result<usize, Errno> {
    let output = output.as_mut_ptr();
    // SAFETY: the buffer holds MB_LEN_MAX bytes on the fixed glibc baseline. A null output only resets state.
    unsafe {
        let size = wctomb(output.cast(), codepoint);
        if size < 0 {
            let error = Errno::last();
            if reset_on_error {
                wctomb(ptr::null_mut(), 0);
            }
            return Err(error);
        }
        Ok(size as usize)
    }
}

/// Reads a hexadecimal prefix with strtoull's locale, sign and overflow rules, returning its byte count.
pub(crate) fn hex_prefix(text: &CStr) -> (u64, usize) {
    let mut end = ptr::null_mut();
    // SAFETY: text is NUL-terminated; strtoull leaves end within the same string, including its terminator.
    unsafe {
        let value = strtoull(text.as_ptr(), &raw mut end, 16);
        let end = end.cast_const();
        let consumed = end.offset_from(text.as_ptr()) as usize;
        (value, consumed)
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::MutexGuard;

    use crate::platform::libc_bindings::{LC_CTYPE, setlocale};

    /// Test locale changes share the same lock as the role's global option fixture.
    pub(crate) fn select_utf8_locale(_guard: &MutexGuard<'_, ()>) {
        // SAFETY: the fixture lock serializes locale changes and all locale-dependent tests; both names are C strings.
        unsafe {
            if setlocale(LC_CTYPE, c"en_US.UTF-8".as_ptr()).is_null() {
                assert!(
                    !setlocale(LC_CTYPE, c"C.UTF-8".as_ptr()).is_null(),
                    "no UTF-8 LC_CTYPE is available, so character width cannot be observed",
                );
            }
        }
    }
}
