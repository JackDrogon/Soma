use crate::platform::bytes::c_string_bytes;
use crate::platform::posix_regex::PosixRegex;
use bstr::BString;
use std::ops::Range;

/// Keeps compilation failure and byte matching at the same regex boundary as substitution.
pub(super) fn regex_matches(pattern: &[u8], text: &[u8], case_insensitive: bool) -> bool {
    let Some(mut regex) = PosixRegex::new(pattern, case_insensitive) else {
        return false;
    };
    regex.exec_at(text, 0, &mut [], false)
}

/// Appends replacement bytes, expanding backslash-digit references to nonempty capture ranges.
/// Port of `regsub_expand()`; ranges address `text`, and an absent or empty capture leaves its digit literal.
fn regsub_expand(output: &mut Vec<u8>, replacement: &[u8], text: &[u8], matches: &[Option<Range<usize>>; 10]) {
    let mut index = 0;
    while index < replacement.len() {
        if replacement[index] == b'\\' && index + 1 < replacement.len() {
            index += 1;
            if replacement[index].is_ascii_digit() {
                let capture = &matches[usize::from(replacement[index] - b'0')];
                if let Some(capture) = capture
                    .as_ref()
                    .filter(|capture| !capture.is_empty())
                {
                    output.extend_from_slice(&text[capture.clone()]);
                    index += 1;
                    continue;
                }
            }
        }
        output.push(replacement[index]);
        index += 1;
    }
}

/// Replace regex matches with optional case folding, preserving tmux's byte-oriented backreference rules.
/// Port of `regsub()`. Inputs stop at their first NUL; empty pattern or text returns unchanged text.
/// Returns `None` on compilation failure. Leading `^` limits replacement to the first match,
/// and empty matches advance by bytes to keep the scan finite.
pub fn regsub(pattern: &[u8], replacement: &[u8], text: &[u8], case_insensitive: bool) -> Option<BString> {
    let pattern = c_string_bytes(pattern);
    let replacement = c_string_bytes(replacement);
    let text = c_string_bytes(text);
    if text.is_empty() || pattern.is_empty() {
        return Some(BString::from(text));
    }

    let mut regex = PosixRegex::new(pattern, case_insensitive)?;
    let mut matches = [const { None }; 10];
    let mut output = Vec::with_capacity(text.len());
    let mut start = 0;
    let mut last = 0;
    // Set when the previous match was empty, so the next search steps one byte.
    let mut empty = false;
    while start <= text.len() {
        if !regex.exec_at(text, start, &mut matches, false) {
            output.extend_from_slice(&text[start..]);
            break;
        }
        let matched = matches[0]
            .as_ref()
            .expect("successful regex execution has a whole-match range");
        output.extend_from_slice(&text[last..start + matched.start]);
        if pattern.first() == Some(&b'^') {
            regsub_expand(&mut output, replacement, &text[start..], &matches);
            last = start + matched.end;
            output.extend_from_slice(&text[last..]);
            break;
        }
        if empty || start + matched.start != last || !matched.is_empty() {
            regsub_expand(&mut output, replacement, &text[start..], &matches);
            last = start + matched.end;
            start += matched.end;
            empty = false;
        } else {
            last = start + matched.end;
            start += matched.end + 1;
            empty = true;
        }
    }
    Some(BString::from(output))
}

#[cfg(test)]
mod tests {
    use super::regsub;

    mod format_modifiers {
        use crate::format::test_support::tree;

        /// Given capture and empty-match patterns, when substitutions expand, then tmux's byte rules survive.
        #[test]
        fn substitutions_preserve_captures_empty_matches_and_anchors() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = tree(&core);
            for (text, format, expected) in [
                (b"ab ab".as_slice(), b"#{s/a(b)/\\1x/:value}".as_slice(), b"bx bx".as_slice()),
                (b"abc", b"#{s/x*/-/:value}", b"a-b-c-"),
                (b"aaa", b"#{s/^a/X/:value}", b"Xaa"),
                (b"abc", b"#{s/^/-/:value}", b"-abc"),
                (b"b", b"#{s/(a)?b/\\1/:value}", b"1"),
                (b"abc", b"#{s/[/X/:value}", b"abc"),
                (b"a\nb", b"#{s/a.b/X/:value}", b"X"),
                (b"xab", b"#{s/(a)?b/[\\0][\\1]/:value}", b"x[ab][a]"),
                (b"AB", b"#{s/a(b)/\\1/i:value}", b"B"),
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
            let core = crate::app::core::test_support::test_core();
            let mut tree = tree(&core);
            for (format, expected) in [
                (b"#{m/r:^a(b)$,ab}".as_slice(), b"1".as_slice()),
                (b"#{m/r:^a(b)$,AB}", b"0"),
                (b"#{m/ri:^a(b)$,AB}", b"1"),
                (b"#{m/r:x*,abc}", b"1"),
                (b"#{m/r:[,abc}", b"0"),
                (b"#{m/r:a.b,a\nb}", b"1"),
            ] {
                // When
                let expanded = tree.expand(format);
                // Then
                assert_eq!(expanded.as_slice(), expected, "format {format:?}");
            }
        }
    }

    mod byte_inputs {
        use super::regsub;

        /// Given raw bytes and C terminators, when replacing matches, then only bytes before NUL participate.
        #[test]
        fn substitution_preserves_non_utf8_and_c_string_boundaries() {
            // Given
            let pattern = b"(a)\0ignored";
            let replacement = b"\\1\xff\0ignored";
            let text = b"a\xfea\0ignored";
            // When
            let result = regsub(pattern, replacement, text, false).unwrap();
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
            assert_eq!(regsub(pattern, replacement, text, false).unwrap(), expected);
        }
    }

    #[test]
    fn invalid_pattern_has_no_result() {
        assert!(regsub(b"[", b"x", b"text", false).is_none());
    }
}
