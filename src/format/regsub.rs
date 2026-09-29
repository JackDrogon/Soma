use crate::platform::bytes::c_string_bytes;
use crate::platform::libc_bindings::{regcomp, regexec, regfree};
pub use crate::platform::libc_bindings::{regex_t, regmatch_t};
use bstr::BString;
use std::ffi::CString;
use std::ptr;

fn regsub_expand(output: &mut Vec<u8>, replacement: &[u8], text: &[u8], matches: &[regmatch_t; 10]) {
    let mut index = 0;
    while index < replacement.len() {
        if replacement[index] == b'\\' && index + 1 < replacement.len() {
            index += 1;
            if replacement[index].is_ascii_digit() {
                let capture = matches[usize::from(replacement[index] - b'0')];
                if capture.rm_so != capture.rm_eo {
                    output.extend_from_slice(&text[capture.rm_so as usize..capture.rm_eo as usize]);
                    index += 1;
                    continue;
                }
            }
        }
        output.push(replacement[index]);
        index += 1;
    }
}

/// Replace regex matches while preserving tmux's byte-oriented backreference rules.
pub fn regsub(pattern: &[u8], replacement: &[u8], text: &[u8], flags: i32) -> Option<BString> {
    let pattern = c_string_bytes(pattern);
    let replacement = c_string_bytes(replacement);
    let text = c_string_bytes(text);
    if text.is_empty() || pattern.is_empty() {
        return Some(BString::from(text));
    }

    let pattern_c = CString::new(pattern).expect("C string bytes contain no NUL");
    let text_c = CString::new(text).expect("C string bytes contain no NUL");
    let mut r: regex_t = regex_t {
        buffer: ptr::null_mut(),
        allocated: 0,
        used: 0,
        syntax: 0,
        fastmap: ptr::null_mut(),
        translate: ptr::null_mut(),
        re_nsub: 0,
        can_be_null_regs_allocated_fastmap_accurate_no_sub_not_bol_not_eol_newline_anchor: [0; 1],
        c2rust_padding: [0; 7],
    };
    let mut m: [regmatch_t; 10] = [regmatch_t {
        rm_so: 0,
        rm_eo: 0,
    }; 10];
    let mut output = Vec::new();
    let mut start = 0;
    let mut last = 0;
    // Set when the previous match was empty, so the next search steps one byte.
    let mut empty = false;
    // SAFETY: both inputs are live NUL-terminated buffers, the match array is writable,
    // and every successful compilation is paired with `regfree` before returning.
    unsafe {
        if regcomp(&raw mut r, pattern_c.as_ptr(), flags) != 0 {
            return None;
        }
        while start <= text.len() {
            if regexec(
                &raw mut r,
                text_c
                    .as_ptr()
                    .add(start),
                m.len(),
                m.as_mut_ptr(),
                0,
            ) != 0
            {
                output.extend_from_slice(&text[start..]);
                break;
            }
            output.extend_from_slice(&text[last..start + m[0].rm_so as usize]);
            if pattern.first() == Some(&b'^') {
                regsub_expand(&mut output, replacement, &text[start..], &m);
                last = start + m[0].rm_eo as usize;
                output.extend_from_slice(&text[last..]);
                break;
            }
            if empty || start + m[0].rm_so as usize != last || m[0].rm_so != m[0].rm_eo {
                regsub_expand(&mut output, replacement, &text[start..], &m);
                last = start + m[0].rm_eo as usize;
                start += m[0].rm_eo as usize;
                empty = false;
            } else {
                last = start + m[0].rm_eo as usize;
                start += m[0].rm_eo as usize + 1;
                empty = true;
            }
        }
        regfree(&raw mut r);
    }
    Some(BString::from(output))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_captures_and_advances_past_empty_matches() {
        for (pattern, replacement, text, expected) in [
            (b"(a)".as_slice(), b"[\\1]".as_slice(), b"aba".as_slice(), b"[a]b[a]".as_slice()),
            (b"^a", b"X", b"aaa", b"Xaa"),
            (b"z", b"X", b"abc", b"abc"),
            (b"a", b"\\q", b"a", b"q"),
        ] {
            assert_eq!(regsub(pattern, replacement, text, 1).unwrap(), expected);
        }
    }

    #[test]
    fn invalid_pattern_has_no_result() {
        assert!(regsub(b"[", b"x", b"text", 1).is_none());
    }
}
