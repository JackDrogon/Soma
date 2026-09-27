use crate::platform::libc_bindings::{regcomp, regexec, regfree};
pub use crate::platform::libc_bindings::{regex_t, regmatch_t};
use crate::platform::xmalloc::xmemdup;
use std::ffi::CStr;
use std::ptr;

unsafe fn regsub_expand(output: &mut Vec<u8>, replacement: &[u8], text: &[u8], matches: &[regmatch_t; 10]) {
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
pub unsafe fn regsub(
    mut pattern: *const ::core::ffi::c_char,
    mut with: *const ::core::ffi::c_char,
    mut text: *const ::core::ffi::c_char,
    flags: i32,
) -> *mut ::core::ffi::c_char {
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
    let text_bytes = CStr::from_ptr(text).to_bytes();
    let replacement = CStr::from_ptr(with).to_bytes();
    let mut output = Vec::new();
    let mut start = 0;
    let mut last = 0;
    // Set when the previous match was empty, so the next search steps one byte.
    let mut empty = false;
    if text_bytes.is_empty() || *pattern == 0 {
        return xmemdup(
            text_bytes
                .as_ptr()
                .cast(),
            text_bytes.len(),
        );
    }
    if regcomp(&raw mut r, pattern, flags) != 0 as i32 {
        return ptr::null_mut();
    }
    while start <= text_bytes.len() {
        if regexec(&raw mut r, text.add(start), m.len(), m.as_mut_ptr(), 0) != 0 {
            output.extend_from_slice(&text_bytes[start..]);
            break;
        } else {
            output.extend_from_slice(&text_bytes[last..start + m[0].rm_so as usize]);
            if *pattern == b'^' as i8 {
                regsub_expand(&mut output, replacement, &text_bytes[start..], &m);
                last = start + m[0].rm_eo as usize;
                output.extend_from_slice(&text_bytes[last..]);
                break;
            } else if empty || start + m[0].rm_so as usize != last || m[0].rm_so != m[0].rm_eo {
                regsub_expand(&mut output, replacement, &text_bytes[start..], &m);
                last = start + m[0].rm_eo as usize;
                start += m[0].rm_eo as usize;
                empty = false;
            } else {
                last = start + m[0].rm_eo as usize;
                start += m[0].rm_eo as usize + 1;
                empty = true;
            }
        }
    }
    regfree(&raw mut r);
    xmemdup(
        output
            .as_ptr()
            .cast(),
        output.len(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::libc_bindings::free;

    #[test]
    fn replaces_captures_and_advances_past_empty_matches() {
        unsafe {
            for (pattern, replacement, text, expected) in [
                (b"(a)\0".as_slice(), b"[\\1]\0".as_slice(), b"aba\0".as_slice(), b"[a]b[a]".as_slice()),
                (b"^a\0", b"X\0", b"aaa\0", b"Xaa"),
                (b"z\0", b"X\0", b"abc\0", b"abc"),
                (b"a\0", b"\\q\0", b"a\0", b"q"),
            ] {
                let result = regsub(
                    pattern
                        .as_ptr()
                        .cast(),
                    replacement
                        .as_ptr()
                        .cast(),
                    text.as_ptr()
                        .cast(),
                    1,
                );
                assert_eq!(CStr::from_ptr(result).to_bytes(), expected);
                free(result.cast());
            }
        }
    }
}
