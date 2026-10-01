//! Assembling one byte message with explicit allocation failure.
//!
//! tmux builds a user-visible message with `xvasprintf` before handing it to a
//! sink: the whole message exists first, and a failed allocation is fatal rather
//! than a half-written line. This module is the native successor of that step,
//! so it keeps the same shape:
//!
//! - one owned buffer per message, produced by [`try_build_bytes`];
//! - every growth reserves before it writes, and the first failure keeps its real
//!   [`TryReserveError`] cause;
//! - after a failure the message is abandoned, so a partial message can never reach a sink.
//!
//! It is deliberately not a `printf` engine. Raw bytes (the old `%s`, `%c`)
//! go through the byte methods, which accept non-UTF-8 and embedded NUL
//! unchanged; only literals and numbers go through `write!`, where Rust's
//! integer formatting matches C for the widths the callers actually pass.

use std::collections::TryReserveError;
use std::ffi::CString;
use std::fmt;

/// Builds one complete message, or reports why its allocation failed.
///
/// `build` cannot fail on its own: failures are recorded in the writer so call
/// sites read as a plain sequence of appends.
pub(crate) fn try_build_bytes(build: impl FnOnce(&mut ByteWriter)) -> Result<Vec<u8>, TryReserveError> {
    let mut writer = ByteWriter {
        message: Vec::new(),
        failure: None,
    };
    build(&mut writer);
    match writer.failure {
        Some(cause) => Err(cause),
        None => Ok(writer.message),
    }
}

/// The part of `message` that a C string exposes: everything before the first
/// NUL byte.
///
/// `xvasprintf` produced a C string, so every sink that took its result already
/// ended the message here. Sinks that keep that contract apply this rule
/// explicitly instead of relying on a later `CStr` conversion.
pub(crate) fn c_string_bytes(message: &[u8]) -> &[u8] {
    match message
        .iter()
        .position(|&byte| byte == 0)
    {
        Some(end) => &message[..end],
        None => message,
    }
}

/// Builds one complete message as an owned NUL-terminated buffer.
///
/// This is [`try_build_bytes`] for the sinks that have not been migrated yet and
/// still take a `const char *`. The message is cut at its first NUL by
/// [`c_string_bytes`] before the terminator is appended, so the pointer handed
/// out exposes exactly the bytes `xvasprintf` used to produce. The buffer stays
/// owned by the caller, which keeps the pointer's lifetime visible at the call
/// site rather than handing another allocation to C.
pub(crate) fn try_build_c_string(build: impl FnOnce(&mut ByteWriter)) -> Result<Vec<u8>, TryReserveError> {
    let message = try_build_bytes(build)?;
    let view = c_string_bytes(&message);

    let mut terminated = Vec::new();
    terminated.try_reserve_exact(view.len() + 1)?;
    terminated.extend_from_slice(view);
    terminated.push(0);
    Ok(terminated)
}

/// Builds one complete message as an owned C string, or ends the process.
///
/// Sinks that keep a message rather than borrow it inherited `xvasprintf`'s
/// policy along with its result: there is no partial message worth showing, so a
/// refused allocation is fatal under the diagnostic C reported.
pub(crate) fn build_c_string_or_fatal(build: impl FnOnce(&mut ByteWriter)) -> CString {
    // A refused reservation is the ENOMEM `vasprintf` reported.
    let message =
        try_build_c_string(build).unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"));
    CString::from_vec_with_nul(message).expect("try_build_c_string ends the message at its first NUL")
}

/// Accumulates one message; see the module documentation for the contract.
pub(crate) struct ByteWriter {
    message: Vec<u8>,
    /// First allocation failure. Once set every later append is dropped, and
    /// [`try_build_bytes`] reports the failure instead of the partial message.
    failure: Option<TryReserveError>,
}

impl ByteWriter {
    /// Appends raw bytes. Non-UTF-8 and embedded NUL are kept as-is; deciding
    /// where the message ends belongs to the sink, not here.
    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        if self
            .failure
            .is_some()
        {
            return;
        }
        if let Err(cause) = self
            .message
            .try_reserve(bytes.len())
        {
            self.failure = Some(cause);
            return;
        }
        self.message
            .extend_from_slice(bytes);
    }

    /// Appends at most `precision` leading raw bytes. A negative precision
    /// keeps the complete slice, matching C `%.*s`.
    pub(crate) fn bytes_precision(&mut self, bytes: &[u8], precision: i32) {
        let taken = if precision < 0 {
            bytes.len()
        } else {
            bytes
                .len()
                .min(precision as usize)
        };
        self.bytes(&bytes[..taken]);
    }

    /// Appends one byte narrowed from an integer, the old `%c`. This is C's
    /// conversion to `unsigned char`, not a Rust `char`.
    pub(crate) fn narrow_char(&mut self, value: i32) {
        // C `%c` keeps the low 8 bits, the same conversion as `unsigned char`.
        self.bytes(&[value as u8]);
    }

    /// Whether the message so far would read as an empty C string, the old
    /// `*buf == '\0'`.
    ///
    /// Builders that separate what they append only once something is already
    /// there ask this. It applies [`c_string_bytes`]' rule rather than plain
    /// emptiness, because the sink stops at the first NUL too.
    pub(crate) fn is_c_string_empty(&self) -> bool {
        matches!(
            self.message
                .first(),
            None | Some(0)
        )
    }

    /// Formats literals and numbers. Raw bytes must use [`Self::bytes`],
    /// because `fmt::Arguments` can only carry UTF-8.
    ///
    /// This shadows [`fmt::Write::write_fmt`] so `write!` call sites read as
    /// appends rather than as results that must be handled one by one.
    pub(crate) fn write_fmt(&mut self, arguments: fmt::Arguments<'_>) {
        let _ = fmt::Write::write_fmt(self, arguments);
    }

    /// Records a real `try_reserve` failure so the abandon policy can be
    /// exercised without needing the machine to actually run out of memory.
    #[cfg(test)]
    pub(crate) fn fail_allocation_for_test(&mut self) {
        if let Err(cause) = self
            .message
            .try_reserve(usize::MAX)
        {
            self.failure = Some(cause);
        }
    }
}

impl fmt::Write for ByteWriter {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.bytes(text.as_bytes());
        // Stop `write!` from formatting the remaining arguments into a message
        // that has already been abandoned.
        match self.failure {
            Some(_) => Err(fmt::Error),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    //! Byte-level checks for [`crate::platform::bytes`].
    //!
    //! The writer replaced a C formatter, so the important question is not whether
    //! it looks reasonable but whether it emits the same bytes. Every message shape
    //! the migrated `cmdq_print` and `cmdq_error` callers use is therefore compared
    //! against frozen C-library outputs from the original format strings and
    //! arguments, without a live variadic formatting oracle.

    use std::ffi::{CStr, CString};

    use crate::platform::bytes::{c_string_bytes, try_build_bytes, try_build_c_string};

    /// Builds a message and returns it as the sink would see it.
    fn built(build: impl FnOnce(&mut crate::platform::bytes::ByteWriter)) -> Vec<u8> {
        let message = try_build_bytes(build).expect("message must fit");
        c_string_bytes(&message).to_vec()
    }

    mod byte_arguments {
        use super::*;

        /// Given raw argument bytes, when appended as a C-string view, then only the argument is truncated.
        #[test]
        fn argument_nul_does_not_discard_the_following_literal() {
            // Given
            let argument = b"\xffhead\0tail";

            // When
            let message = built(|writer| {
                writer.bytes(c_string_bytes(argument));
                writer.bytes(b"\n");
            });

            // Then
            assert_eq!(message, b"\xffhead\n");
        }

        /// Given byte precisions, when a terminated view is appended, then negative means the whole argument.
        #[test]
        fn precision_bounds_bytes_without_requiring_utf8() {
            // Given
            let argument = c_string_bytes(b"\xffab\0tail");
            let cases: [(i32, &[u8]); 5] =
                [(0, b""), (1, b"\xff"), (3, b"\xffab"), (8, b"\xffab"), (-1, b"\xffab")];

            for (precision, expected) in cases {
                // When
                let message = built(|writer| writer.bytes_precision(argument, precision));

                // Then
                assert_eq!(message, expected, "precision {precision}");
            }
        }
    }

    #[test]
    fn plain_string_keeps_non_utf8_bytes() {
        let value = CString::new(b"caf\xe9 \xff".as_slice()).unwrap();

        let native = built(|writer| writer.bytes(value.as_bytes()));

        assert_eq!(native, b"caf\xe9 \xff");
    }

    #[test]
    fn acl_entry_narrows_the_type_character() {
        let name = CString::new("alice").unwrap();

        let cases: &[(i32, &[u8])] =
            &[(i32::from(b'U'), b"alice (U,R)"), (i32::from(b'G'), b"alice (G,R)"), (0x141, b"alice (A,R)")];
        for &(kind, expected) in cases {
            let native = built(|writer| {
                writer.bytes(name.as_bytes());
                writer.bytes(b" (");
                writer.narrow_char(kind);
                writer.bytes(b",R)");
            });

            assert_eq!(native, expected, "kind {kind}");
        }
    }

    #[test]
    fn format_log_precision_matches_c() {
        let spaces = CString::new("          ").unwrap();
        let text = CString::new("value").unwrap();

        // 0 and 10 are the real bounds of the expansion depth, and 20 exceeds the
        // padding. -1 only confirms agreement: C ignores a negative precision, and
        // reading it as a huge unsigned one happens to clamp to the same 10 bytes,
        // so this case cannot tell the two readings apart.
        let cases: &[(i32, &[u8])] = &[
            (0, b"#value"),
            (3, b"#   value"),
            (10, b"#          value"),
            (20, b"#          value"),
            (-1, b"#          value"),
        ];
        for &(precision, expected) in cases {
            let native = built(|writer| {
                writer.bytes(b"#");
                writer.bytes_precision(spaces.as_bytes(), precision);
                writer.bytes(text.as_bytes());
            });

            assert_eq!(native, expected, "precision {precision}");
        }
    }

    #[test]
    fn byte_precision_keeps_raw_bytes_within_the_limit() {
        let value = b"caf\xe9\0tail";

        assert_eq!(built(|writer| writer.bytes_precision(b"", 3)), b"");
        assert_eq!(built(|writer| writer.bytes_precision(value, 4)), b"caf\xe9");
        assert_eq!(
            try_build_bytes(|writer| writer.bytes_precision(value, -1)).expect("message must fit"),
            value,
        );
    }

    #[test]
    fn name_value_pair_matches_c() {
        let name = CString::new("PATH").unwrap();
        let value = CString::new(b"/bin:\xc3\x28".as_slice()).unwrap();

        let native = built(|writer| {
            writer.bytes(name.as_bytes());
            writer.bytes(b"=");
            writer.bytes(value.as_bytes());
        });

        assert_eq!(native, b"PATH=/bin:\xc3\x28");
    }

    #[test]
    fn shell_export_forms_match_c() {
        let name = CString::new("EDITOR").unwrap();
        let escaped = CString::new("vi\\ x").unwrap();

        let exported = built(|writer| {
            writer.bytes(name.as_bytes());
            writer.bytes(b"=\"");
            writer.bytes(escaped.as_bytes());
            writer.bytes(b"\"; export ");
            writer.bytes(name.as_bytes());
            writer.bytes(b";");
        });
        assert_eq!(exported, b"EDITOR=\"vi\\ x\"; export EDITOR;");

        let removed = built(|writer| {
            writer.bytes(b"-");
            writer.bytes(name.as_bytes());
        });
        assert_eq!(removed, b"-EDITOR");

        let unset = built(|writer| {
            writer.bytes(b"unset ");
            writer.bytes(name.as_bytes());
            writer.bytes(b";");
        });
        assert_eq!(unset, b"unset EDITOR;");
    }

    #[test]
    fn prompt_history_index_matches_c() {
        let value = CString::new("resize-pane").unwrap();

        // The C call passed an unsigned index through `%d`, so the signed
        // reinterpretation at the top of the range has to survive.
        let cases: &[(u32, &[u8])] =
            &[(0, b"0: resize-pane"), (1, b"1: resize-pane"), (u32::MAX, b"-1: resize-pane")];
        for &(index, expected) in cases {
            let native = built(|writer| {
                write!(writer, "{}: ", index as i32);
                writer.bytes(value.as_bytes());
            });

            assert_eq!(native, expected, "index {index}");
        }
    }

    #[test]
    fn prompt_history_heading_matches_c() {
        let kind = CString::new("command").unwrap();

        let native = built(|writer| {
            writer.bytes(b"History for ");
            writer.bytes(kind.as_bytes());
            writer.bytes(b":\n");
        });

        assert_eq!(native, b"History for command:\n");
    }

    #[test]
    fn terminal_summary_matches_c() {
        let term = CString::new("screen-256color").unwrap();
        let client = CString::new("/dev/pts/7").unwrap();

        // Terminal flags are a signed `int` that `%x` reinterprets as unsigned.
        let cases: &[(i32, &[u8])] = &[
            (0, b"Terminal 3: screen-256color for /dev/pts/7, flags=0x0:"),
            (0x42, b"Terminal 3: screen-256color for /dev/pts/7, flags=0x42:"),
            (-1, b"Terminal 3: screen-256color for /dev/pts/7, flags=0xffffffff:"),
        ];
        for &(flags, expected) in cases {
            let native = built(|writer| {
                write!(writer, "Terminal {}: ", 3u32);
                writer.bytes(term.as_bytes());
                writer.bytes(b" for ");
                writer.bytes(client.as_bytes());
                write!(writer, ", flags=0x{:x}:", flags as u32);
            });

            assert_eq!(native, expected, "flags {flags}");
        }
    }

    #[test]
    fn parse_source_locations_match_c() {
        let file = CString::new("/etc/tmux.conf").unwrap();
        let printed = CString::new("set -g status on").unwrap();

        let cases: &[(u32, &[u8], &[u8])] = &[
            (0, b"/etc/tmux.conf:0: set -g status on", b"0: set -g status on"),
            (17, b"/etc/tmux.conf:17: set -g status on", b"17: set -g status on"),
            (u32::MAX, b"/etc/tmux.conf:4294967295: set -g status on", b"4294967295: set -g status on"),
        ];
        for &(line, expected_with_file, expected_without_file) in cases {
            let with_file = built(|writer| {
                writer.bytes(file.as_bytes());
                write!(writer, ":{line}: ");
                writer.bytes(printed.as_bytes());
            });
            assert_eq!(with_file, expected_with_file, "line {line}");

            let without_file = built(|writer| {
                write!(writer, "{line}: ");
                writer.bytes(printed.as_bytes());
            });
            assert_eq!(without_file, expected_without_file, "line {line}");
        }
    }

    #[test]
    fn job_summary_matches_c() {
        let command = CString::new("echo hi").unwrap();

        let cases: &[(i32, i64, i32, &[u8])] = &[
            (-1, 0, 0, b"Job 5: echo hi [fd=-1, pid=0, status=0]"),
            (12, 4242, 256, b"Job 5: echo hi [fd=12, pid=4242, status=256]"),
            (
                i32::MAX,
                i64::MIN,
                i32::MIN,
                b"Job 5: echo hi [fd=2147483647, pid=-9223372036854775808, status=-2147483648]",
            ),
        ];
        for &(descriptor, pid, status, expected) in cases {
            let native = built(|writer| {
                write!(writer, "Job {}: ", 5u32);
                writer.bytes(command.as_bytes());
                write!(writer, " [fd={descriptor}, pid={pid}, status={status}]");
            });

            assert_eq!(native, expected, "fd {descriptor}");
        }
    }

    #[test]
    fn writer_keeps_embedded_nul_and_the_sink_view_ends_at_it() {
        let message = try_build_bytes(|writer| {
            writer.bytes(b"head");
            writer.narrow_char(0);
            writer.bytes(b"tail");
        })
        .expect("message must fit");

        assert_eq!(message, b"head\0tail");
        assert_eq!(c_string_bytes(&message), b"head");
    }

    /// The `"invalid option: %s"` family: one literal prefix and one raw string.
    /// This is the shape most of the migrated `cmdq_error` callers use.
    #[test]
    fn error_prefix_then_string_matches_c() {
        let argument = CString::new(b"opt\xff".as_slice()).unwrap();

        let native = built(|writer| {
            writer.bytes(b"invalid option: ");
            writer.bytes(argument.as_bytes());
        });

        assert_eq!(native, b"invalid option: opt\xff");
    }

    /// The `"%s: %s"` shape, as `cmd_source_file` and `cmd_load_buffer` build it
    /// from `strerror` and a path that need not be UTF-8.
    #[test]
    fn error_reason_and_path_match_c() {
        let reason = CString::new("No such file or directory").unwrap();
        let path = CString::new(b"/tmp/\xfe.conf".as_slice()).unwrap();

        let native = built(|writer| {
            writer.bytes(reason.as_bytes());
            writer.bytes(b": ");
            writer.bytes(path.as_bytes());
        });

        assert_eq!(native, b"No such file or directory: /tmp/\xfe.conf");
    }

    /// The `"%s %s not found"` shape from `cmd_server_access`, where both strings
    /// sit between literals rather than at the end.
    #[test]
    fn error_two_strings_between_literals_match_c() {
        let kind = CString::new("user").unwrap();
        let name = CString::new("alice").unwrap();

        let native = built(|writer| {
            writer.bytes(kind.as_bytes());
            writer.bytes(b" ");
            writer.bytes(name.as_bytes());
            writer.bytes(b" not found");
        });

        assert_eq!(native, b"user alice not found");
    }

    /// The one `%d` among the error formats, from `cmd_break_pane`. The index is a
    /// signed `int`, so the negative ends of the range are checked too.
    #[test]
    fn error_index_in_use_matches_c() {
        let cases: &[(i32, &[u8])] = &[
            (0, b"index in use: 0"),
            (9, b"index in use: 9"),
            (-1, b"index in use: -1"),
            (i32::MIN, b"index in use: -2147483648"),
            (i32::MAX, b"index in use: 2147483647"),
        ];
        for &(index, expected) in cases {
            let native = built(|writer| write!(writer, "index in use: {index}"));

            assert_eq!(native, expected, "index {index}");
        }
    }

    /// `try_build_c_string` hands a pointer to sinks that still take a C string, so
    /// the buffer must end where `xvasprintf` would have ended it.
    #[test]
    fn c_string_build_terminates_and_stops_at_an_embedded_nul() {
        let message = try_build_c_string(|writer| {
            writer.bytes(b"head");
            writer.narrow_char(0);
            writer.bytes(b"tail");
        })
        .expect("message must fit");

        assert_eq!(message, b"head\0");
        assert_eq!(
            CStr::from_bytes_with_nul(&message)
                .expect("the builder supplies exactly one trailing NUL")
                .to_bytes(),
            b"head"
        );
    }

    /// An empty message still owns its terminator. `cmdq_error` relies on that when
    /// it capitalises the first byte for the status line: capitalising the
    /// terminator leaves the message empty, which is what the C path did.
    #[test]
    fn empty_c_string_build_is_just_the_terminator() {
        let message = try_build_c_string(|_| {}).expect("message must fit");

        assert_eq!(message, b"\0");
    }

    #[test]
    fn c_string_build_propagates_allocation_failure() {
        let failure = try_build_c_string(|writer| {
            writer.bytes(b"head");
            writer.fail_allocation_for_test();
            writer.bytes(b"tail");
        });

        assert!(failure.is_err(), "a failed allocation must not produce a message");
    }

    /// The `"%s\n"` shape used by `file_print` / `file_error` callers in
    /// `server_client` and `cmd_queue`. C `%s` stops at the first NUL in the
    /// argument; the newline is still appended after that truncated view.
    #[test]
    fn file_print_string_then_newline_matches_c() {
        let value = CString::new(b"hello\xff".as_slice()).unwrap();

        let native = built(|writer| {
            writer.bytes(value.as_bytes());
            writer.bytes(b"\n");
        });

        assert_eq!(native, b"hello\xff\n");
    }

    #[test]
    fn file_print_string_then_newline_stops_at_argument_nul() {
        let value = b"head\0tail\0";

        let native = built(|writer| {
            writer.bytes(c_string_bytes(value));
            writer.bytes(b"\n");
        });

        assert_eq!(native, b"head\n");
    }

    /// The `"\n"` shape used by `cmd_capture_pane` after a raw buffer.
    #[test]
    fn file_print_newline_only_matches_c() {
        let native = built(|writer| writer.bytes(b"\n"));

        assert_eq!(native, b"\n");
    }

    #[test]
    fn allocation_failure_abandons_the_whole_message() {
        let failure = try_build_bytes(|writer| {
            writer.bytes(b"head");
            writer.fail_allocation_for_test();
            writer.bytes(b"tail");
            write!(writer, " {}", 1u32);
        });

        assert!(failure.is_err(), "a failed allocation must not produce a message");
    }
}
