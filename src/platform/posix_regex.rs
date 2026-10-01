#![allow(unsafe_code)]

use std::ffi::CStr;
use std::ops::Range;
use std::ptr;

use super::libc_bindings::{regcomp, regex_t, regexec, regfree, regmatch_t};

/// Owns a successfully compiled POSIX expression; locale and match semantics remain those of tmux.
pub(crate) struct PosixRegex {
    expression: regex_t,
}

impl PosixRegex {
    /// Compiles with the caller's POSIX flags, returning no owner for an invalid expression.
    pub(crate) fn new(pattern: &CStr, flags: i32) -> Option<Self> {
        let mut expression = regex_t {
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
        // SAFETY: pattern is terminated and borrowed for regcomp; expression is initialized only on success.
        let compiled = unsafe { regcomp(&raw mut expression, pattern.as_ptr(), flags) == 0 };
        if !compiled {
            return None;
        }
        Some(Self {
            expression,
        })
    }

    /// Searches a terminated suffix, retaining empty matches and capture offsets relative to that suffix.
    pub(crate) fn exec_at(&self, text: &CStr, start: usize, matches: &mut [regmatch_t], flags: i32) -> bool {
        let suffix = &text[start..];
        // SAFETY: this owner holds a compiled expression; suffix is terminated and matches is writable
        // for exactly its reported length (a zero-length array requests no capture output).
        unsafe { regexec(&self.expression, suffix.as_ptr(), matches.len(), matches.as_mut_ptr(), flags) == 0 }
    }

    /// Returns a nonempty byte range for copy-mode searches.
    pub(crate) fn find(&self, text: &CStr, flags: i32) -> Option<Range<usize>> {
        let mut matched = [regmatch_t {
            rm_so: 0,
            rm_eo: 0,
        }];
        if !self.exec_at(text, 0, &mut matched, flags) || matched[0].rm_so == matched[0].rm_eo {
            return None;
        }
        let start = usize::try_from(matched[0].rm_so).expect("successful POSIX match has a nonnegative start");
        let end = usize::try_from(matched[0].rm_eo).expect("successful POSIX match has a nonnegative end");
        Some(start..end)
    }
}

impl Drop for PosixRegex {
    fn drop(&mut self) {
        // SAFETY: only a successful regcomp creates this owner, which releases the expression exactly once.
        unsafe { regfree(&mut self.expression) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::libc_bindings::{REG_EXTENDED, REG_ICASE, REG_NOTBOL};

    mod matching {
        use super::*;

        /// Given copy-mode expressions, when searching, then ranges, case folding and execution flags survive.
        #[test]
        fn find_preserves_ranges_case_and_notbol() {
            // Given
            let regex = PosixRegex::new(c"a(b)+", REG_EXTENDED | REG_ICASE).unwrap();
            let anchored = PosixRegex::new(c"^a", REG_EXTENDED).unwrap();
            // When / Then
            assert_eq!(regex.find(c"zABBy", 0), Some(1..4));
            assert_eq!(anchored.find(c"abc", 0), Some(0..1));
            assert_eq!(anchored.find(c"abc", REG_NOTBOL), None);
        }

        /// Given empty or invalid matches, when copy mode searches, then no visible range is returned.
        #[test]
        fn invalid_patterns_and_empty_matches_have_no_range() {
            // Given
            let regex = PosixRegex::new(c"x*", REG_EXTENDED).unwrap();
            // When / Then
            assert_eq!(regex.find(c"abc", 0), None);
            assert_eq!(regex.find(c"", 0), None);
            assert!(PosixRegex::new(c"[", REG_EXTENDED).is_none());
        }
    }
}
