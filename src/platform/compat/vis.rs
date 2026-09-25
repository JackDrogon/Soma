//! OpenBSD `vis(3)` byte encoding, adapted from tmux `compat/vis.c`
//! (Copyright (c) 1989, 1993 The Regents of the University of California).
//!
//! Every byte is encoded independently, except that C-style NUL looks at the
//! next byte to stay unambiguous before an octal digit. Character classes are
//! the ASCII ones: tmux runs with a UTF-8 `LC_CTYPE`, where no byte above 0x7f
//! is graphic, so the old `<ctype.h>` lookups reduce to these ranges.

use core::ffi::{CStr, c_char, c_int};

pub use crate::platform::libc_bindings::{
    VIS_ALL, VIS_CSTYLE, VIS_DQ, VIS_GLOB, VIS_NL, VIS_NOSLASH, VIS_OCTAL, VIS_SAFE, VIS_SP,
    VIS_TAB,
};

/// Longest encoding of one byte, e.g. `\M^?` or `\000`.
const MAX_ENCODED: usize = 4;

/// One encoded byte: `bytes[..len]`.
#[derive(Clone, Copy)]
struct Encoded {
    bytes: [u8; MAX_ENCODED],
    len: usize,
}

impl Encoded {
    #[inline]
    fn push(&mut self, byte: u8) {
        self.bytes[self.len] = byte;
        self.len += 1;
    }

    #[inline]
    fn as_slice(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

#[inline]
fn is_glob(c: u8) -> bool {
    matches!(c, b'*' | b'?' | b'[' | b'#')
}

/// Whether `c` passes through as itself (possibly behind a backslash).
#[inline]
fn is_visible(c: u8, flag: c_int) -> bool {
    let set = |bit: c_int| flag & bit != 0;
    (c == b'\\' || !set(VIS_ALL))
        && ((c.is_ascii_graphic() && (!is_glob(c) || !set(VIS_GLOB)))
            || (!set(VIS_SP) && c == b' ')
            || (!set(VIS_TAB) && c == b'\t')
            || (!set(VIS_NL) && c == b'\n')
            || (set(VIS_SAFE) && (c == 0x08 || c == 0x07 || c == b'\r' || c.is_ascii_graphic())))
}

fn encode(c: u8, flag: c_int, next: u8) -> Encoded {
    let set = |bit: c_int| flag & bit != 0;
    let mut out = Encoded {
        bytes: [0; MAX_ENCODED],
        len: 0,
    };

    // Rule 1: visible bytes are copied, with `"` and `\` optionally escaped.
    if is_visible(c, flag) {
        if (c == b'"' && set(VIS_DQ)) || (c == b'\\' && !set(VIS_NOSLASH)) {
            out.push(b'\\');
        }
        out.push(c);
        return out;
    }

    // Rule 2: C escapes.
    if set(VIS_CSTYLE) {
        let letter = match c {
            b'\n' => Some(b'n'),
            b'\r' => Some(b'r'),
            0x08 => Some(b'b'),
            0x07 => Some(b'a'),
            0x0b => Some(b'v'),
            b'\t' => Some(b't'),
            0x0c => Some(b'f'),
            b' ' => Some(b's'),
            0 => Some(b'0'),
            _ => None,
        };
        if let Some(letter) = letter {
            out.push(b'\\');
            out.push(letter);
            // `\0` before an octal digit would read as a longer octal escape.
            if c == 0 && (b'0'..=b'7').contains(&next) {
                out.push(b'0');
                out.push(b'0');
            }
            return out;
        }
    }

    // Rule 3: octal for (meta-)space, when asked for, and for glob characters.
    if c & 0o177 == b' ' || set(VIS_OCTAL) || (set(VIS_GLOB) && is_glob(c)) {
        out.push(b'\\');
        out.push(b'0' + ((c >> 6) & 0o7));
        out.push(b'0' + ((c >> 3) & 0o7));
        out.push(b'0' + (c & 0o7));
        return out;
    }

    // Rule 4: meta and control notation, `\M-x`, `\^X`, `\M^?`.
    if !set(VIS_NOSLASH) {
        out.push(b'\\');
    }
    let mut c = c;
    if c & 0o200 != 0 {
        c &= 0o177;
        out.push(b'M');
    }
    if c.is_ascii_control() {
        out.push(b'^');
        out.push(if c == 0o177 { b'?' } else { c + b'@' });
    } else {
        out.push(b'-');
        out.push(c);
    }
    out
}

/// Encodes every byte of `src`, `strvisx(3)`: the byte after the last one is
/// taken as NUL, as it is for a C string.
#[must_use]
pub(crate) fn strvisx(src: &[u8], flag: c_int) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len());
    strvisx_into(&mut out, src, flag);
    out
}

/// [`strvisx`] appending to an existing buffer, so a caller that builds a
/// larger record encodes in place instead of through a temporary.
pub(crate) fn strvisx_into(out: &mut Vec<u8>, src: &[u8], flag: c_int) {
    out.reserve(src.len());
    // `windows` would miss the last byte; pairing with the shifted tail keeps
    // the "next byte" lookahead branch-free.
    let nexts = src.iter().skip(1).copied().chain(core::iter::once(0));
    for (&c, next) in src.iter().zip(nexts) {
        out.extend_from_slice(encode(c, flag, next).as_slice());
    }
}

/// `strnvis(3)` into a buffer of `size` bytes including the terminator.
///
/// Returns the bytes that fit (without the terminator) and the C return
/// value: the full encoded length when the output was truncated, else the
/// written length. The C quirk that a one-byte buffer reports 0 is kept.
#[must_use]
pub(crate) fn strnvis_bytes(src: &[u8], size: usize, flag: c_int) -> (Vec<u8>, usize) {
    let src = CStr::from_bytes_until_nul(src).map_or(src, CStr::to_bytes);
    // `end` is where the terminator goes; a zero size has no room even for it.
    let end = size.checked_sub(1);
    let mut out = Vec::new();
    let mut last = 0;
    let mut index = 0;
    while let (Some(&c), Some(end)) = (src.get(index), end) {
        if out.len() >= end {
            break;
        }
        let next = src.get(index + 1).copied().unwrap_or(0);
        let encoded = encode(c, flag, next);
        last = encoded.len;
        if out.len() + encoded.len > end {
            break;
        }
        out.extend_from_slice(encoded.as_slice());
        index += 1;
    }

    // Truncated (or no room at all): report the length a big enough buffer needed.
    let overflowed = match end {
        Some(end) => out.len() + last > end,
        None => true,
    };
    let mut total = out.len();
    if overflowed {
        for (offset, &c) in src[index..].iter().enumerate() {
            let next = src.get(index + offset + 1).copied().unwrap_or(0);
            total += encode(c, flag, next).len;
        }
    }
    (out, total)
}

/// C adapter for `vis(3)`. Callers still hand a `char` widened to `int`.
///
/// # Safety
/// `dst` must have room for five bytes.
pub(crate) unsafe fn vis(dst: *mut c_char, c: c_int, flag: c_int, nextc: c_int) -> *mut c_char {
    let encoded = encode(c as u8, flag, nextc as u8);
    let bytes = encoded.as_slice();
    // SAFETY: the caller guarantees room for the encoding plus a NUL.
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr().cast::<c_char>(), dst, bytes.len());
        let end = dst.add(bytes.len());
        *end = 0;
        end
    }
}

/// C adapter for `strnvis(3)`.
///
/// # Safety
/// `src` must be a C string and `dst` must have `siz` writable bytes.
pub(crate) unsafe fn strnvis(
    dst: *mut c_char,
    src: *const c_char,
    siz: usize,
    flag: c_int,
) -> c_int {
    // SAFETY: the caller guarantees `src` is a C string.
    let src = unsafe { CStr::from_ptr(src) }.to_bytes();
    let (written, total) = strnvis_bytes(src, siz, flag);
    if siz > 0 {
        // SAFETY: `strnvis_bytes` keeps `written.len() < siz`, leaving room for the NUL.
        unsafe {
            core::ptr::copy_nonoverlapping(written.as_ptr().cast::<c_char>(), dst, written.len());
            *dst.add(written.len()) = 0;
        }
    }
    total as c_int
}

// The byte encoder replaced the C2Rust translation after a differential run
// over every byte x flag combination x lookahead and every strnvis size. These
// cases pin the flag sets tmux actually passes.
#[cfg(test)]
mod tests {
    use super::*;

    const LOG: c_int = VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL;

    #[test]
    fn log_flags_escape_controls_high_bytes_and_backslash() {
        assert_eq!(strvisx(b"raw \xff tail", LOG), b"raw \\377 tail");
        assert_eq!(strvisx(b"a\tb\nc\\", LOG), b"a\\tb\\nc\\\\");
        assert_eq!(strvisx(b"\x1b[0m\r\x07", LOG), b"\\033[0m\\r\\a");
        assert_eq!(strvisx(b"\xa0 ", LOG), b"\\240 ");
    }

    #[test]
    fn cstyle_nul_stays_unambiguous_before_octal_digits() {
        assert_eq!(strvisx(b"\x001", LOG), b"\\0001");
        assert_eq!(strvisx(b"\x008", LOG), b"\\08");
        assert_eq!(strvisx(b"\x00", LOG), b"\\0");
    }

    #[test]
    fn flags_without_tab_or_newline_pass_them_through() {
        let flag = VIS_OCTAL | VIS_CSTYLE;
        assert_eq!(strvisx(b"a\tb\nc", flag), b"a\tb\nc");
        assert_eq!(strvisx(b"a\tb\nc", flag | VIS_TAB), b"a\\tb\nc");
    }

    #[test]
    fn safe_noslash_uses_caret_and_meta_notation() {
        let flag = VIS_SAFE | VIS_NOSLASH;
        assert_eq!(strvisx(b"\x01\x7f\xff\xe9", flag), b"^A^?M^?M-i");
        assert_eq!(strvisx(b"\x08\x07\r\\ ", flag), b"\x08\x07\r\\ ");
        assert_eq!(strvisx(b"\xa0", flag), b"\\240");
    }

    #[test]
    fn strnvis_truncates_on_whole_encodings_and_reports_full_length() {
        // "a\\tb" needs 4 bytes plus the terminator.
        assert_eq!(strnvis_bytes(b"a\tb", 5, LOG), (b"a\\tb".to_vec(), 4));
        // An escape that does not fit is dropped whole; the full length is reported.
        assert_eq!(strnvis_bytes(b"a\tb", 3, LOG), (b"a".to_vec(), 4));
        assert_eq!(strnvis_bytes(b"ab", 0, LOG), (Vec::new(), 2));
        // The C quirk: a one-byte buffer reports 0.
        assert_eq!(strnvis_bytes(b"ab", 1, LOG), (Vec::new(), 0));
        // Stops at the first NUL like the C string it replaces.
        assert_eq!(strnvis_bytes(b"ab\0cd", 8, LOG), (b"ab".to_vec(), 2));
    }

    #[test]
    fn vis_adapter_writes_a_terminated_encoding() {
        let mut buf = [0x55 as c_char; 5];
        // SAFETY: `buf` has the five bytes the adapter requires.
        let end = unsafe { vis(buf.as_mut_ptr(), -1, LOG, 0) };
        // SAFETY: `end` points into `buf`.
        assert_eq!(unsafe { end.offset_from(buf.as_ptr()) }, 4);
        assert_eq!(buf.map(|b| b as u8), *b"\\377\0");
    }
}
