//! OpenBSD `vis(3)` byte encoding, adapted from tmux `compat/vis.c`
//! (Copyright (c) 1989, 1993 The Regents of the University of California).
//!
//! Every byte is encoded independently, except that C-style NUL looks at the
//! next byte to stay unambiguous before an octal digit. Character classes are
//! the ASCII ones: tmux runs with a UTF-8 `LC_CTYPE`, where no byte above 0x7f
//! is graphic, so the old `<ctype.h>` lookups reduce to these ranges.

use core::iter;

use bitflags::bitflags;

use crate::c_string::c_string_bytes;

bitflags! {
    /// OpenBSD `vis(3)` encoding rules; flags combine without changing their fixed bit values.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::vis::{VisFlags, strvisx_into};
    ///
    /// let flags = VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL;
    /// assert_eq!(flags.bits(), 0x1a);
    /// let mut encoded = Vec::new();
    /// strvisx_into(&mut encoded, b"a\tb\n", flags);
    /// assert_eq!(encoded, b"a\\tb\\n");
    /// ```
    #[derive(Clone, Copy)]
    pub struct VisFlags: i32 {
        /// Uses octal notation when an encoded byte has no selected C-style escape.
        const OCTAL = 0x1;
        /// Uses C-style escapes for supported control bytes, space, and NUL.
        const CSTYLE = 0x2;
        /// Encodes spaces instead of leaving them literal.
        const SP = 0x4;
        /// Encodes tabs instead of leaving them literal.
        const TAB = 0x8;
        /// Encodes newlines instead of leaving them literal.
        const NL = 0x10;
        /// Allows backspace, bell, and carriage return to pass through literally.
        const SAFE = 0x20;
        /// Omits the backslash in meta/control notation and leaves literal backslashes undoubled.
        const NOSLASH = 0x40;
        /// Encodes shell glob characters `*`, `?`, `[`, and `#` in octal notation.
        const GLOB = 0x100;
        /// Prefixes a literal double quote with a backslash.
        const DQ = 0x200;
        /// Encodes every byte except the separately handled backslash.
        const ALL = 0x400;
    }
}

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
fn is_visible(c: u8, flags: VisFlags) -> bool {
    (c == b'\\' || !flags.contains(VisFlags::ALL))
        && ((c.is_ascii_graphic() && (!is_glob(c) || !flags.contains(VisFlags::GLOB)))
            || (!flags.contains(VisFlags::SP) && c == b' ')
            || (!flags.contains(VisFlags::TAB) && c == b'\t')
            || (!flags.contains(VisFlags::NL) && c == b'\n')
            || (flags.contains(VisFlags::SAFE)
                && (c == 0x08 || c == 0x07 || c == b'\r' || c.is_ascii_graphic())))
}

/// Port of `vis()`: chooses visible, C-style, octal, then meta/control notation for one byte.
/// `next` disambiguates a C-style NUL before an octal digit; output is at most four bytes, without NUL.
fn encode(c: u8, flags: VisFlags, next: u8) -> Encoded {
    let mut out = Encoded {
        bytes: [0; MAX_ENCODED],
        len: 0,
    };

    // Rule 1: visible bytes are copied, with `"` and `\` optionally escaped.
    if is_visible(c, flags) {
        if (c == b'"' && flags.contains(VisFlags::DQ)) || (c == b'\\' && !flags.contains(VisFlags::NOSLASH)) {
            out.push(b'\\');
        }
        out.push(c);
        return out;
    }

    // Rule 2: C escapes.
    if flags.contains(VisFlags::CSTYLE) {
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
    if c & 0o177 == b' ' || flags.contains(VisFlags::OCTAL) || (flags.contains(VisFlags::GLOB) && is_glob(c)) {
        out.push(b'\\');
        out.push(b'0' + ((c >> 6) & 0o7));
        out.push(b'0' + ((c >> 3) & 0o7));
        out.push(b'0' + (c & 0o7));
        return out;
    }

    // Rule 4: meta and control notation, `\M-x`, `\^X`, `\M^?`.
    if !flags.contains(VisFlags::NOSLASH) {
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

/// Encodes every byte of `src`, appending to an existing buffer, so a caller that builds a
/// larger record encodes in place instead of through a temporary.
/// Port of `strvisx()` without a trailing terminator; embedded NUL is encoded rather than ending input.
///
/// # Examples
///
/// ```
/// use soma_text::vis::{VisFlags, strvisx_into};
///
/// let mut encoded = b"record: ".to_vec();
/// strvisx_into(&mut encoded, b"\x001\xff", VisFlags::CSTYLE | VisFlags::OCTAL);
/// // The NUL needs three octal digits before `1` to keep the escape unambiguous.
/// assert_eq!(encoded, b"record: \\0001\\377");
/// ```
pub fn strvisx_into(out: &mut Vec<u8>, src: &[u8], flags: VisFlags) {
    out.reserve(src.len());
    // `windows` would miss the last byte; pairing with the shifted tail keeps
    // the "next byte" lookahead branch-free.
    let nexts = src
        .iter()
        .skip(1)
        .copied()
        .chain(iter::once(0));
    for (&c, next) in src
        .iter()
        .zip(nexts)
    {
        out.extend_from_slice(encode(c, flags, next).as_slice());
    }
}

/// Encodes the single byte `c`, `vis(3)`, with `next` as the byte after it.
pub(crate) fn vis_into(out: &mut Vec<u8>, c: u8, flags: VisFlags, next: u8) {
    out.extend_from_slice(encode(c, flags, next).as_slice());
}

/// `strnvis(3)` into a buffer of `size` bytes including the terminator.
///
/// Returns the bytes that fit (without the terminator) and the C return
/// value: the full encoded length when the output was truncated, else the
/// written length. The C quirk that a one-byte buffer reports 0 is kept.
///
/// # Examples
///
/// ```
/// use soma_text::vis::{VisFlags, strnvis};
///
/// let flags = VisFlags::CSTYLE | VisFlags::TAB;
/// assert_eq!(strnvis(b"a\tb", 5, flags), (b"a\\tb".to_vec(), 4));
/// assert_eq!(strnvis(b"a\tb", 3, flags), (b"a".to_vec(), 4)); // Never splits an escape.
/// assert_eq!(strnvis(b"ab", 1, flags), (Vec::new(), 0));
/// assert_eq!(strnvis(b"ab\0hidden", 8, flags), (b"ab".to_vec(), 2));
/// ```
#[must_use]
pub fn strnvis(src: &[u8], size: usize, flags: VisFlags) -> (Vec<u8>, usize) {
    let src = c_string_bytes(src);
    // `end` is where the terminator goes; a zero size has no room even for it.
    let end = size.checked_sub(1);
    let mut out = Vec::new();
    let mut last = 0;
    let mut index = 0;
    while let (Some(&c), Some(end)) = (src.get(index), end) {
        if out.len() >= end {
            break;
        }
        let next = src
            .get(index + 1)
            .copied()
            .unwrap_or(0);
        let encoded = encode(c, flags, next);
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
        for (offset, &c) in src[index..]
            .iter()
            .enumerate()
        {
            let next = src
                .get(index + offset + 1)
                .copied()
                .unwrap_or(0);
            total += encode(c, flags, next).len;
        }
    }
    (out, total)
}

// The byte encoder replaced the C2Rust translation after a differential run
// over every byte x flag combination x lookahead and every strnvis size. These
// cases pin the flag sets tmux actually passes.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_openbsd_bits_are_preserved() {
        assert_eq!(
            [
                VisFlags::OCTAL,
                VisFlags::CSTYLE,
                VisFlags::SP,
                VisFlags::TAB,
                VisFlags::NL,
                VisFlags::SAFE,
                VisFlags::NOSLASH,
                VisFlags::GLOB,
                VisFlags::DQ,
                VisFlags::ALL,
            ]
            .map(|flags| flags.bits()),
            [0x1, 0x2, 0x4, 0x8, 0x10, 0x20, 0x40, 0x100, 0x200, 0x400]
        );
    }

    const LOG: VisFlags = VisFlags::OCTAL
        .union(VisFlags::CSTYLE)
        .union(VisFlags::TAB)
        .union(VisFlags::NL);

    mod flag_contract {
        use super::*;

        #[test]
        fn combined_flags_keep_quote_glob_and_visibility_rules() {
            assert_eq!(strvisx(b"\"\\ ", VisFlags::DQ | VisFlags::SP | VisFlags::CSTYLE), b"\\\"\\\\\\s");
            assert_eq!(strvisx(b"*?[#]", VisFlags::GLOB), b"\\052\\077\\133\\043]");
            assert_eq!(strvisx(b"a ", VisFlags::ALL | VisFlags::OCTAL), b"\\141\\040");
            assert_eq!(strvisx(b"\"\\", VisFlags::DQ | VisFlags::NOSLASH), b"\\\"\\");
        }
    }

    fn strvisx(src: &[u8], flags: VisFlags) -> Vec<u8> {
        let mut out = Vec::with_capacity(src.len());
        strvisx_into(&mut out, src, flags);
        out
    }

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
        let flag = VisFlags::OCTAL | VisFlags::CSTYLE;
        assert_eq!(strvisx(b"a\tb\nc", flag), b"a\tb\nc");
        assert_eq!(strvisx(b"a\tb\nc", flag | VisFlags::TAB), b"a\\tb\nc");
    }

    #[test]
    fn safe_noslash_uses_caret_and_meta_notation() {
        let flag = VisFlags::SAFE | VisFlags::NOSLASH;
        assert_eq!(strvisx(b"\x01\x7f\xff\xe9", flag), b"^A^?M^?M-i");
        assert_eq!(strvisx(b"\x08\x07\r\\ ", flag), b"\x08\x07\r\\ ");
        assert_eq!(strvisx(b"\xa0", flag), b"\\240");
    }

    #[test]
    fn strnvis_truncates_on_whole_encodings_and_reports_full_length() {
        // "a\\tb" needs 4 bytes plus the terminator.
        assert_eq!(strnvis(b"a\tb", 5, LOG), (b"a\\tb".to_vec(), 4));
        // An escape that does not fit is dropped whole; the full length is reported.
        assert_eq!(strnvis(b"a\tb", 3, LOG), (b"a".to_vec(), 4));
        assert_eq!(strnvis(b"ab", 0, LOG), (Vec::new(), 2));
        // The C quirk: a one-byte buffer reports 0.
        assert_eq!(strnvis(b"ab", 1, LOG), (Vec::new(), 0));
        // Stops at the first NUL like the C string it replaces.
        assert_eq!(strnvis(b"ab\0cd", 8, LOG), (b"ab".to_vec(), 2));
    }

    #[test]
    fn vis_into_appends_one_encoding_with_its_lookahead() {
        let mut out = b"x".to_vec();
        vis_into(&mut out, 0xff, LOG, 0);
        assert_eq!(out, b"x\\377");
        vis_into(&mut out, 0, LOG, b'1');
        assert_eq!(out, b"x\\377\\000");
    }
}
