use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
use crate::platform::libc_bindings::regmatch_t;
use crate::platform::posix_regex::PosixRegex;
use bstr::BString;
use std::ffi::CString;

/// Keeps compilation failure and byte matching at the same POSIX regex boundary as substitution.
pub(super) fn regex_matches(pattern: &[u8], text: &[u8], flags: i32) -> bool {
    let pattern = build_c_string_or_fatal(|message| message.bytes(pattern));
    let text = build_c_string_or_fatal(|message| message.bytes(text));
    let Some(regex) = PosixRegex::new(&pattern, flags) else {
        return false;
    };
    regex.exec_at(&text, 0, &mut [], 0)
}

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
    let regex = PosixRegex::new(&pattern_c, flags)?;
    let mut matches = [regmatch_t {
        rm_so: 0,
        rm_eo: 0,
    }; 10];
    let mut output = Vec::with_capacity(text.len());
    let mut start = 0;
    let mut last = 0;
    // Set when the previous match was empty, so the next search steps one byte.
    let mut empty = false;
    while start <= text.len() {
        if !regex.exec_at(&text_c, start, &mut matches, 0) {
            output.extend_from_slice(&text[start..]);
            break;
        }
        output.extend_from_slice(&text[last..start + matches[0].rm_so as usize]);
        if pattern.first() == Some(&b'^') {
            regsub_expand(&mut output, replacement, &text[start..], &matches);
            last = start + matches[0].rm_eo as usize;
            output.extend_from_slice(&text[last..]);
            break;
        }
        if empty || start + matches[0].rm_so as usize != last || matches[0].rm_so != matches[0].rm_eo {
            regsub_expand(&mut output, replacement, &text[start..], &matches);
            last = start + matches[0].rm_eo as usize;
            start += matches[0].rm_eo as usize;
            empty = false;
        } else {
            last = start + matches[0].rm_eo as usize;
            start += matches[0].rm_eo as usize + 1;
            empty = true;
        }
    }
    Some(BString::from(output))
}

#[cfg(test)]
mod tests {
    use super::*;

    mod format_modifiers {
        use crate::format::test_support::tree;

        /// Given capture and empty-match patterns, when substitutions expand, then tmux's byte rules survive.
        #[test]
        fn substitutions_preserve_captures_empty_matches_and_anchors() {
            // Given
            let core = crate::app::core::test_core();
            let mut tree = tree(&core);
            for (text, format, expected) in [
                (b"ab ab".as_slice(), b"#{s/a(b)/\\1x/:value}".as_slice(), b"bx bx".as_slice()),
                (b"abc", b"#{s/x*/-/:value}", b"a-b-c-"),
                (b"aaa", b"#{s/^a/X/:value}", b"Xaa"),
                (b"abc", b"#{s/^/-/:value}", b"-abc"),
                (b"b", b"#{s/(a)?b/\\1/:value}", b"1"),
                (b"abc", b"#{s/[/X/:value}", b"abc"),
            ] {
                tree.add(b"value", |message| message.bytes(text));
                // When
                let expanded = tree.expand(format);
                // Then
                assert_eq!(expanded.as_slice(), expected, "text {text:?}, format {format:?}");
            }
        }

        /// Given POSIX patterns, when regex matching expands, then case flags and compilation failure survive.
        #[test]
        fn matching_preserves_case_flags_and_empty_matches() {
            // Given
            let core = crate::app::core::test_core();
            let mut tree = tree(&core);
            for (format, expected) in [
                (b"#{m/r:^a(b)$,ab}".as_slice(), b"1".as_slice()),
                (b"#{m/r:^a(b)$,AB}", b"0"),
                (b"#{m/ri:^a(b)$,AB}", b"1"),
                (b"#{m/r:x*,abc}", b"1"),
                (b"#{m/r:[,abc}", b"0"),
            ] {
                // When
                let expanded = tree.expand(format);
                // Then
                assert_eq!(expanded.as_slice(), expected, "format {format:?}");
            }
        }
    }

    mod byte_inputs {
        use super::*;

        /// Given raw bytes and C terminators, when replacing matches, then only bytes before NUL participate.
        #[test]
        fn substitution_preserves_non_utf8_and_c_string_boundaries() {
            // Given
            let pattern = b"(a)\0ignored";
            let replacement = b"\\1\xff\0ignored";
            let text = b"a\xfea\0ignored";
            // When
            let result = regsub(pattern, replacement, text, 1).unwrap();
            // Then
            assert_eq!(result.as_slice(), b"a\xff\xfea\xff");
        }
    }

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
