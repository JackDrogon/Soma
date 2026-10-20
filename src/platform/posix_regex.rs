use std::borrow::Cow;
use std::fmt::Write;
use std::ops::Range;
use std::str;

use super::bytes::c_string_bytes;
use regex::bytes::{CaptureLocations, Regex, RegexBuilder};

/// Byte regex with tmux's newline, case-folding and suffix-offset conventions.
pub struct PosixRegex {
    expression: Regex,
    captures: CaptureLocations,
}

impl PosixRegex {
    /// Compiles Rust regex syntax with optional case folding, rejecting invalid or over-limit expressions.
    pub fn new(pattern: &[u8], case_insensitive: bool) -> Option<Self> {
        let pattern = byte_pattern(c_string_bytes(pattern));
        let mut builder = RegexBuilder::new(&pattern);
        builder
            .unicode(false)
            .case_insensitive(case_insensitive)
            .dot_matches_new_line(true);
        let expression = builder
            .size_limit(10 * 1024 * 1024)
            .build()
            .ok()?;
        let captures = expression.capture_locations();
        Some(Self {
            expression,
            captures,
        })
    }

    /// Retains empty matches and suffix-relative captures, reusing the compiled owner's capture storage.
    /// An empty `matches` slice checks presence without captures.
    /// With `not_bol`, `start` must follow a leading context byte outside the searchable suffix.
    pub fn exec_at(
        &mut self,
        text: &[u8],
        start: usize,
        matches: &mut [Option<Range<usize>>],
        not_bol: bool,
    ) -> bool {
        let (text, offset) = search_suffix(text, start, not_bol);
        if matches.is_empty() {
            return self
                .expression
                .find_at(text, offset)
                .is_some();
        }
        if self
            .expression
            .captures_read_at(&mut self.captures, text, offset)
            .is_none()
        {
            return false;
        }
        for (index, matched) in matches
            .iter_mut()
            .enumerate()
        {
            *matched = self
                .captures
                .get(index)
                .map(|(start, end)| start - offset..end - offset);
        }
        true
    }

    /// Returns a nonempty suffix-relative byte range; `not_bol` has the same context contract as `exec_at`.
    pub fn find(&self, text: &[u8], start: usize, not_bol: bool) -> Option<Range<usize>> {
        let (text, offset) = search_suffix(text, start, not_bol);
        let matched = self
            .expression
            .find_at(text, offset)?;
        (!matched.is_empty()).then(|| matched.start() - offset..matched.end() - offset)
    }
}

/// Selects a NUL-terminated search suffix, resetting anchors unless leading context suppresses `^`.
/// `start` must be within the NUL prefix; with `not_bol` it must follow the unsearchable context byte.
fn search_suffix(text: &[u8], start: usize, not_bol: bool) -> (&[u8], usize) {
    let text = c_string_bytes(text);
    if not_bol { (text, start) } else { (&text[start..], 0) }
}

/// Adapts byte patterns to UTF-8 regex syntax, borrowing ASCII or hex-escaping non-ASCII bytes.
/// Existing backslash escapes keep their meaning, including a backslash before a non-ASCII byte.
fn byte_pattern(pattern: &[u8]) -> Cow<'_, str> {
    if pattern.is_ascii() {
        return Cow::Borrowed(str::from_utf8(pattern).expect("ASCII is UTF-8"));
    }
    let mut escaped = String::with_capacity(pattern.len());
    let mut bytes = pattern
        .iter()
        .copied();
    while let Some(byte) = bytes.next() {
        if byte == b'\\' {
            escaped.push('\\');
            if let Some(byte) = bytes.next() {
                if byte.is_ascii() {
                    escaped.push(char::from(byte));
                } else {
                    write!(escaped, "x{byte:02X}").expect("writing to String cannot fail");
                }
            }
        } else if byte.is_ascii() {
            escaped.push(char::from(byte));
        } else {
            write!(escaped, "\\x{byte:02X}").expect("writing to String cannot fail");
        }
    }
    Cow::Owned(escaped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    mod matching_options {
        use super::*;

        /// Given raw bytes, when case folding is enabled, then ASCII case changes but byte values do not.
        #[test]
        fn case_folding_preserves_byte_matches() {
            // Given
            let regex = PosixRegex::new(b"^a\\xff", true).unwrap();
            let sensitive = PosixRegex::new(b"^a\\xff", false).unwrap();
            // When / Then
            assert_eq!(regex.find(b"A\xff", 0, false), Some(0..2));
            assert_eq!(regex.find(b" A\xff", 1, true), None);
            assert_eq!(sensitive.find(b"A\xff", 0, false), None);
            assert_eq!(sensitive.find(b"a\xff", 0, false), Some(0..2));
        }

        /// Given no capture output, when executing, then empty matches still succeed and missing matches fail.
        #[test]
        fn capture_free_execution_preserves_match_presence() {
            // Given
            let mut empty = PosixRegex::new(b"(x*)", false).unwrap();
            let mut absent = PosixRegex::new(b"(z)", false).unwrap();
            // When / Then
            assert!(empty.exec_at(b"abc", 0, &mut [], false));
            assert!(empty.exec_at(b"", 0, &mut [], false));
            assert!(!absent.exec_at(b"abc", 0, &mut [], false));
        }

        /// Given a suffix and leading context, when NOTBOL is set, then only the anchor alternative is suppressed.
        #[test]
        fn not_bol_keeps_suffix_relative_captures_and_alternatives() {
            // Given
            let mut regex = PosixRegex::new(b"(^a)|(b)", false).unwrap();
            let mut captures = [const { None }; 3];
            // When / Then
            assert!(regex.exec_at(b" ab", 1, &mut captures, false));
            assert_eq!(captures, [Some(0..1), Some(0..1), None]);
            assert_eq!(regex.find(b" ab", 1, false), Some(0..1));
            assert!(regex.exec_at(b" ab", 1, &mut captures, true));
            assert_eq!(captures, [Some(1..2), None, Some(1..2)]);
            assert_eq!(regex.find(b" ab", 1, true), Some(1..2));
        }
    }

    mod corpus {
        use super::*;

        type MatrixRow = Option<[Option<(usize, usize)>; 7]>;

        /// glibc spans in the C locale, followed by the approved byte-regex spans on the same subjects.
        const CORPUS: &[(&CStr, MatrixRow, MatrixRow)] = &[
            (c"", Some([Some((0, 0)); 7]), Some([Some((0, 0)); 7])),
            (
                c"a|aa",
                Some([None, Some((0, 1)), Some((0, 2)), Some((0, 1)), None, None, None]),
                Some([None, Some((0, 1)), Some((0, 1)), Some((0, 1)), None, None, None]),
            ),
            (
                c"(a|aa)(a?)",
                Some([None, Some((0, 1)), Some((0, 2)), Some((0, 1)), None, None, None]),
                Some([None, Some((0, 1)), Some((0, 2)), Some((0, 1)), None, None, None]),
            ),
            (
                c"(a)?b",
                Some([None, None, None, Some((0, 2)), Some((0, 1)), None, None]),
                Some([None, None, None, Some((0, 2)), Some((0, 1)), None, None]),
            ),
            (c"(a)\\1", Some([None, None, Some((0, 2)), None, None, None, None]), None),
            (
                c"[[:alpha:]]+",
                Some([None, Some((0, 1)), Some((0, 2)), Some((0, 2)), Some((0, 1)), Some((0, 1)), None]),
                Some([None, Some((0, 1)), Some((0, 2)), Some((0, 2)), Some((0, 1)), Some((0, 1)), None]),
            ),
            (
                c"[[.a.]]",
                Some([None, Some((0, 1)), Some((0, 1)), Some((0, 1)), None, None, None]),
                Some([None, Some((0, 1)), Some((0, 1)), Some((0, 1)), None, None, None]),
            ),
            (
                c"[[=a=]]",
                Some([None, Some((0, 1)), Some((0, 1)), Some((0, 1)), None, None, None]),
                Some([None, Some((0, 1)), Some((0, 1)), Some((0, 1)), None, None, None]),
            ),
            (
                c"a+?",
                Some([
                    Some((0, 0)),
                    Some((0, 1)),
                    Some((0, 2)),
                    Some((0, 1)),
                    Some((0, 0)),
                    Some((0, 0)),
                    Some((0, 0)),
                ]),
                Some([None, Some((0, 1)), Some((0, 1)), Some((0, 1)), None, None, None]),
            ),
            (
                c"\\d+",
                Some([None, None, None, None, None, Some((0, 1)), None]),
                Some([None, None, None, None, None, Some((1, 2)), None]),
            ),
            (
                c"a{1,2}",
                Some([None, Some((0, 1)), Some((0, 2)), Some((0, 1)), None, None, None]),
                Some([None, Some((0, 1)), Some((0, 2)), Some((0, 1)), None, None, None]),
            ),
            (
                c"^a",
                Some([None, Some((0, 1)), Some((0, 1)), Some((0, 1)), None, None, None]),
                Some([None, Some((0, 1)), Some((0, 1)), Some((0, 1)), None, None, None]),
            ),
            (
                c"b$",
                Some([None, None, None, Some((1, 2)), Some((0, 1)), None, None]),
                Some([None, None, None, Some((1, 2)), Some((0, 1)), None, None]),
            ),
            (
                c".",
                Some([None, Some((0, 1)), Some((0, 1)), Some((0, 1)), Some((0, 1)), Some((0, 1)), Some((0, 1))]),
                Some([None, Some((0, 1)), Some((0, 1)), Some((0, 1)), Some((0, 1)), Some((0, 1)), Some((0, 1))]),
            ),
            (c"[", None, None),
            (c"(", None, None),
            (c"a{2,1}", None, None),
            (c"[[:unknown:]]", None, Some([None; 7])),
            (c"(?i)a", None, Some([None, Some((0, 1)), Some((0, 1)), Some((0, 1)), None, None, None])),
            (c"\\xff", Some([None; 7]), Some([None, None, None, None, None, None, Some((0, 1))])),
        ];

        /// Given a frozen pattern × subject matrix, when executed, then compilation and match spans are pinned.
        #[test]
        fn pattern_subject_matrix_preserves_declared_results() {
            // Given
            let subjects = [c"", c"a", c"aa", c"ab", c"b", c"d1", c"\xff\n"];
            for &(pattern, glibc, native) in CORPUS {
                // When
                let actual = PosixRegex::new(pattern.to_bytes(), false).map(|mut regex| {
                    subjects.map(|subject| {
                        let mut captures = [None];
                        if !regex.exec_at(subject.to_bytes(), 0, &mut captures, false) {
                            return None;
                        }
                        captures[0]
                            .as_ref()
                            .map(|range| (range.start, range.end))
                    })
                });
                // Then
                assert_eq!(actual, native, "{pattern:?}, glibc {glibc:?}");
            }
        }

        /// Given anchors and case flags, when NOTBOL is used, then alternatives still see every subject byte.
        #[test]
        fn case_and_execution_flag_matrix_preserves_spans() {
            // Given
            let subjects = [c"a", c"A", c"ab", c"AB", c"b", c"B", c"a\nb"];
            for (case_insensitive, not_bol, expected) in [
                (false, false, [Some((0, 1)), None, Some((0, 1)), None, Some((0, 1)), None, Some((0, 1))]),
                (false, true, [None, None, Some((1, 2)), None, Some((0, 1)), None, Some((2, 3))]),
                (true, false, [Some((0, 1)); 7]),
                (true, true, [None, None, Some((1, 2)), Some((1, 2)), Some((0, 1)), Some((0, 1)), Some((2, 3))]),
            ] {
                let mut regex = PosixRegex::new(b"^a|b$", case_insensitive).unwrap();
                // When
                let actual = subjects.map(|subject| {
                    let (text, start) = subject_with_context(subject, 0, not_bol);
                    let mut captures = [None];
                    if !regex.exec_at(&text, start, &mut captures, not_bol) {
                        return None;
                    }
                    captures[0]
                        .as_ref()
                        .map(|range| (range.start, range.end))
                });
                // Then
                assert_eq!(actual, expected, "case_insensitive {case_insensitive}, not_bol {not_bol}");
            }
        }

        /// Given POSIX bracket extensions, when compiled as Rust classes, then nested-class rules replace collation.
        #[test]
        fn bracket_extensions_follow_rust_nested_classes() {
            // Given: glibc produces no match for these subjects, and rejects the unknown class entirely.
            for (pattern, subject) in
                [(b"[[.a.]]".as_slice(), b".".as_slice()), (b"[[=a=]]", b"="), (b"[[:unknown:]]", b"u")]
            {
                let regex = PosixRegex::new(pattern, false).unwrap();
                // When / Then
                assert_eq!(regex.find(subject, 0, false), Some(0..1), "{pattern:?}, {subject:?}");
            }
        }
    }

    /// NOTBOL subjects carry one unsearchable context byte; ordinary searches reset at their suffix.
    fn subject_with_context(subject: &CStr, start: usize, not_bol: bool) -> (Vec<u8>, usize) {
        if not_bol {
            let mut text = vec![b' '];
            text.extend_from_slice(&subject.to_bytes()[start..]);
            (text, 1)
        } else {
            (
                subject
                    .to_bytes()
                    .to_vec(),
                start,
            )
        }
    }

    mod matching {
        use super::*;

        /// Given copy-mode expressions, when searching, then ranges, case folding and execution flags survive.
        #[test]
        fn find_preserves_ranges_case_and_notbol() {
            // Given
            let regex = PosixRegex::new(b"a(b)+", true).unwrap();
            let anchored = PosixRegex::new(b"^a", false).unwrap();
            // When / Then
            assert_eq!(regex.find(b"zABBy", 0, false), Some(1..4));
            assert_eq!(anchored.find(b"abc", 0, false), Some(0..1));
            assert_eq!(anchored.find(b" abc", 1, true), None);
        }

        /// Given empty or invalid matches, when copy mode searches, then no visible range is returned.
        #[test]
        fn invalid_patterns_and_empty_matches_have_no_range() {
            // Given
            let regex = PosixRegex::new(b"x*", false).unwrap();
            // When / Then
            assert_eq!(regex.find(b"abc", 0, false), None);
            assert_eq!(regex.find(b"", 0, false), None);
            assert!(PosixRegex::new(b"[", false).is_none());
        }

        /// Given byte subjects, when matching suffixes, then newline, captures and anchor flags survive.
        #[test]
        fn suffixes_preserve_capture_offsets_and_notbol_alternatives() {
            // Given
            for (pattern, text, start, not_bol, expected) in [
                (c"a.b", c"xa\nb", 0, false, [(1, 4), (-1, -1), (-1, -1)]),
                (c"(a)?b", c"xb", 1, false, [(0, 1), (-1, -1), (-1, -1)]),
                (c"(a*)(b)", c"xaaab", 1, false, [(0, 4), (0, 3), (3, 4)]),
                (c"^a|b", c"ab", 0, true, [(1, 2), (-1, -1), (-1, -1)]),
                (c"a", c"ab", 0, true, [(0, 1), (-1, -1), (-1, -1)]),
                (c"^a", c"xa", 1, false, [(0, 1), (-1, -1), (-1, -1)]),
                (c"$", c"a\n", 0, false, [(2, 2), (-1, -1), (-1, -1)]),
                (c".", c"\xff", 0, false, [(0, 1), (-1, -1), (-1, -1)]),
                (c"\xff+", c"x\xff\xff", 0, false, [(1, 3), (-1, -1), (-1, -1)]),
                (c"\\\xff", c"x\xff", 0, false, [(1, 2), (-1, -1), (-1, -1)]),
            ] {
                let mut regex = PosixRegex::new(pattern.to_bytes(), false).unwrap();
                let (text, start) = subject_with_context(text, start, not_bol);
                let mut captures = [const { None }; 3];
                // When
                assert!(regex.exec_at(&text, start, &mut captures, not_bol), "{pattern:?}, {text:?}");
                // Then
                let actual = captures.map(|capture| capture.map(|range| (range.start, range.end)));
                let expected = expected.map(|(start, end)| {
                    usize::try_from(start)
                        .ok()
                        .zip(usize::try_from(end).ok())
                });
                assert_eq!(actual, expected, "{pattern:?}, {text:?}");
            }
        }
    }

    mod compilation_limits {
        use super::*;

        /// Given an expression whose expanded program exceeds the limit, when compiled, then no regex is returned.
        #[test]
        fn excessive_repetition_is_rejected() {
            // Given / When / Then
            assert!(PosixRegex::new(b"a{100000000}", false).is_none());
        }
    }
}
