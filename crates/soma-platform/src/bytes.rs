//! Adapting complete byte messages to platform sinks and OS error text.

use std::io;

use bstr::BString;
use rustix::io as rustix_io;
use soma_kernel::error::bytes::{ByteWriter, build_bytes};
use soma_text::c_string::c_string_bytes;

/// Builds the byte value exposed by one complete message, stopping at its first NUL.
pub fn built_bytes(build: impl FnOnce(&mut ByteWriter)) -> BString {
    let mut message = build_bytes(build);
    let end = c_string_bytes(&message).len();
    message.truncate(end);
    message.into()
}

/// The `strerror` text tmux prints for `error`.
pub fn error_text(error: &io::Error) -> BString {
    // tmux reads errno, so an error without an OS code reads as EINVAL.
    let fallback = io::Error::from(rustix_io::Errno::INVAL);
    let error = if error
        .raw_os_error()
        .is_some()
    {
        error
    } else {
        &fallback
    };
    built_bytes(|message| message.os_error(error))
}

#[cfg(test)]
mod tests {
    //! Byte-level checks for [`crate::bytes`].
    //!
    //! The writer replaced a C formatter, so the important question is not whether
    //! it looks reasonable but whether it emits the same bytes. Every message shape
    //! the migrated `cmdq_print` and `cmdq_error` callers use is therefore compared
    //! against frozen C-library outputs from the original format strings and
    //! arguments, without a live variadic formatting oracle.
    //! Latin-1 café fixtures use byte escapes so text tooling does not reinterpret their spelling.

    use std::io;

    use soma_kernel::error::bytes::{ByteWriter, build_bytes};
    use soma_text::c_string::c_string_bytes;

    use crate::bytes::built_bytes;

    /// Builds a message and returns it as the sink would see it.
    fn built(build: impl FnOnce(&mut ByteWriter)) -> Vec<u8> {
        let message = build_bytes(build);
        c_string_bytes(&message).to_vec()
    }

    mod complete_messages {
        use super::*;

        /// Given an empty or NUL-leading message, when built, then no bytes are exposed.
        #[test]
        fn empty_and_nul_leading_messages_are_empty_bytes() {
            // Given
            for input in [b"".as_slice(), b"\0tail"] {
                // When
                let message = built_bytes(|writer| writer.bytes(input));
                // Then
                assert_eq!(message.as_slice(), b"", "input {input:?}");
            }
        }

        /// Given a non-UTF-8 message without NUL, when built, then every byte is preserved without a terminator.
        #[test]
        fn raw_bytes_have_no_trailing_terminator() {
            // Given
            let input = b"\x63\x61\x66\xe9\xff";
            // When
            let message = built_bytes(|writer| writer.bytes(input));
            // Then
            assert_eq!(message.as_slice(), b"\x63\x61\x66\xe9\xff");
        }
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
        let value = b"\x63\x61\x66\xe9 \xff";

        let native = built(|writer| writer.bytes(value));

        assert_eq!(native, b"\x63\x61\x66\xe9 \xff");
    }

    #[test]
    fn acl_entry_narrows_the_type_character() {
        let name = "alice";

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
        let spaces = "          ";
        let text = "value";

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
        let value = b"\x63\x61\x66\xe9\0tail";

        assert_eq!(built(|writer| writer.bytes_precision(b"", 3)), b"");
        assert_eq!(built(|writer| writer.bytes_precision(value, 4)), b"\x63\x61\x66\xe9");
        assert_eq!(build_bytes(|writer| writer.bytes_precision(value, -1)), value,);
    }

    #[test]
    fn name_value_pair_matches_c() {
        let name = "PATH";
        let value = b"/bin:\xc3\x28";

        let native = built(|writer| {
            writer.bytes(name.as_bytes());
            writer.bytes(b"=");
            writer.bytes(value);
        });

        assert_eq!(native, b"PATH=/bin:\xc3\x28");
    }

    #[test]
    fn shell_export_forms_match_c() {
        let name = "EDITOR";
        let escaped = "vi\\ x";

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
        let value = "resize-pane";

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
        let kind = "command";

        let native = built(|writer| {
            writer.bytes(b"History for ");
            writer.bytes(kind.as_bytes());
            writer.bytes(b":\n");
        });

        assert_eq!(native, b"History for command:\n");
    }

    #[test]
    fn terminal_summary_matches_c() {
        let term = "screen-256color";
        let client = "/dev/pts/7";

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
        let file = "/etc/tmux.conf";
        let printed = "set -g status on";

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
        let command = "echo hi";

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
        let message = build_bytes(|writer| {
            writer.bytes(b"head");
            writer.narrow_char(0);
            writer.bytes(b"tail");
        });

        assert_eq!(message, b"head\0tail");
        assert_eq!(c_string_bytes(&message), b"head");
    }

    /// The `"invalid option: %s"` family: one literal prefix and one raw string.
    /// This is the shape most of the migrated `cmdq_error` callers use.
    #[test]
    fn error_prefix_then_string_matches_c() {
        let argument = b"opt\xff";

        let native = built(|writer| {
            writer.bytes(b"invalid option: ");
            writer.bytes(argument);
        });

        assert_eq!(native, b"invalid option: opt\xff");
    }

    /// The `"%s: %s"` shape, as `cmd_source_file` and `cmd_load_buffer` build it
    /// from `strerror` and a path that need not be UTF-8.
    #[test]
    fn error_reason_and_path_match_c() {
        let reason = "No such file or directory";
        let path = b"/tmp/\xfe.conf";

        let native = built(|writer| {
            writer.bytes(reason.as_bytes());
            writer.bytes(b": ");
            writer.bytes(path);
        });

        assert_eq!(native, b"No such file or directory: /tmp/\xfe.conf");
    }

    /// Every errno Linux defines reads as its C-locale description.
    #[test]
    fn os_errors_use_the_c_library_descriptions() {
        let mut listing = Vec::new();
        // Linux leaves 41 and 58 unassigned.
        for errno in (1..=133).filter(|errno| !matches!(errno, 41 | 58)) {
            let error = io::Error::from_raw_os_error(errno);
            listing.extend_from_slice(&built(|writer| writer.os_error(&error)));
            listing.push(b'\n');
        }
        // FNV-1a over the listing, taken from glibc's strerror_r in the C locale.
        let digest = listing
            .iter()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            });
        assert_eq!(digest, 9_408_343_681_493_986_373, "listing:\n{}", String::from_utf8_lossy(&listing));
        let not_found = io::Error::from(io::ErrorKind::NotFound);
        assert_eq!(
            built(|writer| writer.os_error(&io::Error::from_raw_os_error(2))),
            b"No such file or directory"
        );
        assert_eq!(
            built(|writer| writer.os_error(&io::Error::from_raw_os_error(11))),
            b"Resource temporarily unavailable"
        );
        assert_eq!(
            built(|writer| writer.os_error(&not_found)),
            b"entity not found",
            "a non-OS error keeps its text"
        );
    }

    /// The `"%s %s not found"` shape from `cmd_server_access`, where both strings
    /// sit between literals rather than at the end.
    #[test]
    fn error_two_strings_between_literals_match_c() {
        let kind = "user";
        let name = "alice";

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

    /// The complete message still ends where `xvasprintf` would have ended it.
    #[test]
    fn built_bytes_stop_at_an_embedded_nul() {
        let message = built_bytes(|writer| {
            writer.bytes(b"head");
            writer.narrow_char(0);
            writer.bytes(b"tail");
        });

        assert_eq!(message.as_slice(), b"head");
        assert_eq!(c_string_bytes(&message), b"head");
    }

    /// An empty message remains empty for callers preparing a status line.
    #[test]
    fn empty_byte_build_has_no_terminator() {
        let message = built_bytes(|_| {});

        assert_eq!(message.as_slice(), b"");
    }

    /// The `"%s\n"` shape used by `file_print` / `file_error` callers in
    /// `server_client` and `cmd_queue`. C `%s` stops at the first NUL in the
    /// argument; the newline is still appended after that truncated view.
    #[test]
    fn file_print_string_then_newline_matches_c() {
        let value = b"hello\xff";

        let native = built(|writer| {
            writer.bytes(value);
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

    mod error_messages {
        use std::io;

        use crate::bytes::error_text;

        /// Given OS and non-OS errors, when formatted, then glibc's wording is kept and non-OS errors read as EINVAL.
        #[test]
        fn errors_keep_libc_wording() {
            use rustix::io as rustix_io;
            // Given
            let cases: &[(io::Error, &[u8])] = &[
                (io::Error::from(rustix_io::Errno::LOOP), b"Too many levels of symbolic links"),
                (io::Error::from(rustix_io::Errno::NOENT), b"No such file or directory"),
                (io::Error::other("not an OS error"), b"Invalid argument"),
            ];
            for (error, expected) in cases {
                // When
                let message = error_text(error);
                // Then
                assert_eq!(&message[..], *expected, "{error}");
            }
        }
    }
}
