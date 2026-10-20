//! BSD `getopt(3)`, adapted from tmux `compat/getopt_long.c`
//! (Copyright (c) 2002 Todd C. Miller, (c) 2000 The NetBSD Foundation).
//!
//! tmux only parses its own short options, so the long-option, permutation and
//! `optreset` machinery of the C file has no caller and is not carried over.
//! `POSIXLY_CORRECT` and the default permutation only matter to `getopt_long`;
//! plain `getopt` always stops at the first operand, as here.

use core::ffi::CStr;

use crate::platform::getprogname;
use crate::platform::write_stderr;

/// BSD `getopt(3)` over short options.
pub struct GetOpt<'a> {
    args: &'a [&'a CStr],
    optstring: &'a [u8],
    /// Index of the argument being scanned, `optind`.
    optind: usize,
    /// Unscanned option characters of `args[optind]`; empty when the next call
    /// must fetch a new argument.
    place: &'a [u8],
}

impl<'a> GetOpt<'a> {
    /// Scans `args` (with `args[0]` the program name) against `optstring`.
    #[inline]
    #[must_use]
    pub fn new(args: &'a [&'a CStr], optstring: &'a [u8]) -> Self {
        Self {
            args,
            optstring,
            optind: 1,
            place: &[],
        }
    }

    /// Index of the first argument not consumed as an option.
    #[inline]
    pub fn optind(&self) -> usize {
        self.optind
    }

    /// Returns the next option with its argument, or `None` at the first operand,
    /// after `--`, or at the end. An unknown option returns `?`; a missing
    /// argument returns `?`, or `:` when `optstring` starts with `:`, which also
    /// silences the warnings. An option argument borrows from `args`.
    /// Port of `getopt_internal()`'s short-option path; long options and permutation are intentionally omitted.
    ///
    /// # Panics
    /// Panics if the internal cluster cursor no longer refers to a suffix of the current C-string argument.
    pub fn next_opt(&mut self) -> Option<(u8, Option<&'a CStr>)> {
        // Step 1: start a new cluster only after the previous one is exhausted, so optind stays on its owner.
        if self
            .place
            .is_empty()
        {
            self.start_argument()?;
        }

        // Step 2: look the character up; `:` never names an option, and `-` only
        // does as a whole argument.
        let optchar = self.place[0];
        self.place = &self.place[1..];
        let known = optchar != b':'
            && (optchar != b'-'
                || self
                    .place
                    .is_empty());
        let Some(spec) = self
            .optstring
            .iter()
            .position(|&c| c == optchar)
            .filter(|_| known)
        else {
            // BSD quirk: a trailing `-` in a cluster ends the scan in place.
            if optchar == b'-'
                && self
                    .place
                    .is_empty()
            {
                return None;
            }
            if self
                .place
                .is_empty()
            {
                self.optind += 1;
            }
            self.report_error(b"unknown option -- ", optchar);
            return Some((b'?', None));
        };

        // Step 3: its argument, if it takes one: the rest of this argument or the
        // next argument (`x:`), or only the rest of this argument (`x::`).
        let takes = &self.optstring[spec + 1..];
        if takes.first() != Some(&b':') {
            if self
                .place
                .is_empty()
            {
                self.optind += 1;
            }
            return Some((optchar, None));
        }
        let optarg = if !self
            .place
            .is_empty()
        {
            // `place` is a suffix of `args[optind]`, so it is a C string too.
            let arg = self.args[self.optind].to_bytes_with_nul();
            let tail = &arg[arg.len()
                - self
                    .place
                    .len()
                - 1..];
            Some(CStr::from_bytes_with_nul(tail).expect("a C string suffix is a C string"))
        } else if takes.get(1) != Some(&b':') {
            self.optind += 1;
            let Some(&next) = self
                .args
                .get(self.optind)
            else {
                self.report_error(b"option requires an argument -- ", optchar);
                let silent = self
                    .optstring
                    .first()
                    == Some(&b':');
                return Some((if silent { b':' } else { b'?' }, None));
            };
            Some(next)
        } else {
            None
        };
        self.place = &[];
        self.optind += 1;
        Some((optchar, optarg))
    }

    /// Begins the next argv cluster when `place` is empty; operands/end stop without consumption.
    /// Port of `getopt_internal()`'s cluster admission: `--` alone is consumed before stopping,
    /// while a listed lone `-` remains an option character rather than an empty cluster.
    fn start_argument(&mut self) -> Option<()> {
        let arg = self
            .args
            .get(self.optind)?
            .to_bytes();
        let is_option = arg.first() == Some(&b'-')
            && (arg.len() > 1
                || self
                    .optstring
                    .contains(&b'-'));
        if !is_option {
            return None;
        }
        if arg == b"--" {
            self.optind += 1;
            return None;
        }
        self.place = if arg.len() > 1 { &arg[1..] } else { arg };
        Some(())
    }

    /// Prints `progname: message` unless `optstring` starts with `:`.
    #[cold]
    fn report_error(&self, message: &[u8], optchar: u8) {
        if self
            .optstring
            .first()
            != Some(&b':')
        {
            let program_name = getprogname();
            write_stderr(&[&program_name, b": ", message, &[optchar], b"\n"]);
        }
    }
}

// `GetOpt` replaced the C2Rust translation after a differential run over every
// argv of up to four tokens drawn from clusters, attached and detached
// arguments, `-`, `--`, `--x`, `-:`, `-a-` and operands, against five option
// strings with `:`, `::`, a leading `:` and a listed `-` (154,705 argv; identical
// return, optarg pointer and optind after every call). These cases pin each rule.
#[cfg(test)]
mod tests {
    use super::*;

    /// One parsed option letter and its argument bytes.
    type Seen<'a> = (u8, Option<&'a [u8]>);

    /// All options of `args` plus the final `optind`, with arguments as bytes.
    fn scan<'a>(args: &'a [&'a CStr], optstring: &'a [u8]) -> (Vec<Seen<'a>>, usize) {
        let mut getopt = GetOpt::new(args, optstring);
        let mut seen = Vec::new();
        while let Some((opt, arg)) = getopt.next_opt() {
            seen.push((opt, arg.map(CStr::to_bytes)));
        }
        (seen, getopt.optind())
    }

    #[test]
    fn clusters_and_attached_or_detached_arguments() {
        let args = [c"tmux", c"-ab", c"X", c"-cY", c"-c", c"rest"];
        let (seen, optind) = scan(&args, b":ab:c::");
        let expected = [(b'a', None), (b'b', Some(&b"X"[..])), (b'c', Some(&b"Y"[..])), (b'c', None)];
        assert_eq!((seen.as_slice(), optind), (&expected[..], 5));
    }

    #[test]
    fn stops_at_the_first_operand_and_consumes_double_dash() {
        assert_eq!(scan(&[c"tmux", c"-a", c"new", c"-b"], b"ab"), (vec![(b'a', None)], 2));
        assert_eq!(scan(&[c"tmux", c"--", c"-a"], b"a"), (vec![], 2));
        assert_eq!(scan(&[c"tmux", c"-"], b"a"), (vec![], 1));
        assert_eq!(scan(&[c"tmux", c"-"], b"a-"), (vec![(b'-', None)], 2));
    }

    #[test]
    fn unknown_and_missing_arguments_report_per_optstring() {
        assert_eq!(scan(&[c"tmux", c"-xa"], b":a"), (vec![(b'?', None), (b'a', None)], 2));
        assert_eq!(scan(&[c"tmux", c"-b"], b":b:"), (vec![(b':', None)], 2));
        assert_eq!(scan(&[c"tmux", c"-a-"], b":a"), (vec![(b'a', None)], 1));
    }

    #[test]
    fn option_arguments_point_into_argv() {
        let args = [c"tmux", c"-cls", c"-S", c"/tmp/sock"];
        let mut getopt = GetOpt::new(&args, b"c:S:");
        let (_, attached) = getopt
            .next_opt()
            .unwrap();
        assert_eq!(
            attached
                .unwrap()
                .as_ptr(),
            // `-cls` is long enough that the option argument starts two bytes in.
            args[1].to_bytes()[2..]
                .as_ptr()
                .cast()
        );
        let (_, detached) = getopt
            .next_opt()
            .unwrap();
        assert_eq!(
            detached
                .unwrap()
                .as_ptr(),
            args[3].as_ptr()
        );
    }
}
