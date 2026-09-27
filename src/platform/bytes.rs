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

use core::ffi::c_char;
use std::collections::TryReserveError;
use std::ffi::{CStr, CString};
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

    /// Appends a NUL-terminated string's bytes, the old `%s`.
    ///
    /// # Safety
    /// `value` must point at a NUL-terminated string that stays valid and
    /// unmodified for this call.
    pub(crate) unsafe fn c_str(&mut self, value: *const c_char) {
        self.bytes(CStr::from_ptr(value).to_bytes());
    }

    /// Appends at most `precision` leading bytes of a NUL-terminated string,
    /// the old `%.*s`. C reads the precision as a signed `int` and ignores a
    /// negative one, which then prints the whole string.
    ///
    /// # Safety
    /// Same requirement on `value` as [`Self::c_str`].
    pub(crate) unsafe fn c_str_precision(&mut self, value: *const c_char, precision: i32) {
        let available = CStr::from_ptr(value).to_bytes();
        self.bytes_precision(available, precision);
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
    //! against the C library formatting the original format string with the
    //! original arguments.

    use core::ffi::{c_char, c_int, c_long};
    use std::ffi::{CStr, CString};

    use crate::platform::bytes::{c_string_bytes, try_build_bytes, try_build_c_string};
    use crate::platform::libc_bindings::snprintf;

    /// Formats with the C library exactly as the retired `cmdq_print` did.
    ///
    /// The reference is read back as a C string because `xvasprintf` produced one;
    /// tests that care about bytes past a NUL check the writer output directly.
    macro_rules! c_reference {
        ($format:expr $(, $argument:expr)* $(,)?) => {{
            let mut buffer = [0 as c_char; 512];
            let written = unsafe {
                snprintf(
                    buffer.as_mut_ptr(),
                    buffer.len(),
                    $format.as_ptr().cast::<c_char>()
                    $(, $argument)*
                )
            };
            assert!(
                written >= 0 && (written as usize) < buffer.len(),
                "C reference did not fit in the test buffer"
            );
            unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_bytes().to_vec()
        }};
    }

    /// Builds a message and returns it as the sink would see it.
    fn built(build: impl FnOnce(&mut crate::platform::bytes::ByteWriter)) -> Vec<u8> {
        let message = try_build_bytes(build).expect("message must fit");
        c_string_bytes(&message).to_vec()
    }

    #[test]
    fn plain_string_keeps_non_utf8_bytes() {
        let value = CString::new(b"caf\xe9 \xff".as_slice()).unwrap();

        let native = built(|writer| unsafe { writer.c_str(value.as_ptr()) });

        assert_eq!(native, c_reference!(b"%s\0", value.as_ptr()));
        assert_eq!(native, b"caf\xe9 \xff");
    }

    #[test]
    fn acl_entry_narrows_the_type_character() {
        let name = CString::new("alice").unwrap();

        for kind in [b'U' as c_int, b'G' as c_int, 0x141] {
            let native = built(|writer| unsafe {
                writer.c_str(name.as_ptr());
                writer.bytes(b" (");
                writer.narrow_char(kind);
                writer.bytes(b",R)");
            });

            assert_eq!(native, c_reference!(b"%s (%c,R)\0", name.as_ptr(), kind));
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
        for precision in [0, 3, 10, 20, -1] {
            let native = built(|writer| unsafe {
                writer.bytes(b"#");
                writer.c_str_precision(spaces.as_ptr(), precision);
                writer.c_str(text.as_ptr());
            });

            assert_eq!(
                native,
                c_reference!(b"#%.*s%s\0", precision, spaces.as_ptr(), text.as_ptr()),
                "precision {precision}"
            );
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

        let native = built(|writer| unsafe {
            writer.c_str(name.as_ptr());
            writer.bytes(b"=");
            writer.c_str(value.as_ptr());
        });

        assert_eq!(native, c_reference!(b"%s=%s\0", name.as_ptr(), value.as_ptr()));
    }

    #[test]
    fn shell_export_forms_match_c() {
        let name = CString::new("EDITOR").unwrap();
        let escaped = CString::new("vi\\ x").unwrap();

        let exported = built(|writer| unsafe {
            writer.c_str(name.as_ptr());
            writer.bytes(b"=\"");
            writer.c_str(escaped.as_ptr());
            writer.bytes(b"\"; export ");
            writer.c_str(name.as_ptr());
            writer.bytes(b";");
        });
        assert_eq!(
            exported,
            c_reference!(b"%s=\"%s\"; export %s;\0", name.as_ptr(), escaped.as_ptr(), name.as_ptr())
        );

        let removed = built(|writer| unsafe {
            writer.bytes(b"-");
            writer.c_str(name.as_ptr());
        });
        assert_eq!(removed, c_reference!(b"-%s\0", name.as_ptr()));

        let unset = built(|writer| unsafe {
            writer.bytes(b"unset ");
            writer.c_str(name.as_ptr());
            writer.bytes(b";");
        });
        assert_eq!(unset, c_reference!(b"unset %s;\0", name.as_ptr()));
    }

    #[test]
    fn prompt_history_index_matches_c() {
        let value = CString::new("resize-pane").unwrap();

        // The C call passed an unsigned index through `%d`, so the signed
        // reinterpretation at the top of the range has to survive.
        for index in [0u32, 1, u32::MAX] {
            let native = built(|writer| {
                write!(writer, "{}: ", index as c_int);
                unsafe { writer.c_str(value.as_ptr()) };
            });

            assert_eq!(native, c_reference!(b"%d: %s\0", index as c_int, value.as_ptr()), "index {index}");
        }
    }

    #[test]
    fn prompt_history_heading_matches_c() {
        let kind = CString::new("command").unwrap();

        let native = built(|writer| {
            writer.bytes(b"History for ");
            unsafe { writer.c_str(kind.as_ptr()) };
            writer.bytes(b":\n");
        });

        assert_eq!(native, c_reference!(b"History for %s:\n\0", kind.as_ptr()));
    }

    #[test]
    fn terminal_summary_matches_c() {
        let term = CString::new("screen-256color").unwrap();
        let client = CString::new("/dev/pts/7").unwrap();

        // Terminal flags are a signed `int` that `%x` reinterprets as unsigned.
        for flags in [0 as c_int, 0x42, -1] {
            let native = built(|writer| {
                write!(writer, "Terminal {}: ", 3u32);
                unsafe { writer.c_str(term.as_ptr()) };
                writer.bytes(b" for ");
                unsafe { writer.c_str(client.as_ptr()) };
                write!(writer, ", flags=0x{:x}:", flags as u32);
            });

            assert_eq!(
                native,
                c_reference!(
                    b"Terminal %u: %s for %s, flags=0x%x:\0",
                    3u32,
                    term.as_ptr(),
                    client.as_ptr(),
                    flags
                ),
                "flags {flags}"
            );
        }
    }

    #[test]
    fn parse_source_locations_match_c() {
        let file = CString::new("/etc/tmux.conf").unwrap();
        let printed = CString::new("set -g status on").unwrap();

        for line in [0u32, 17, u32::MAX] {
            let with_file = built(|writer| {
                unsafe { writer.c_str(file.as_ptr()) };
                write!(writer, ":{line}: ");
                unsafe { writer.c_str(printed.as_ptr()) };
            });
            assert_eq!(
                with_file,
                c_reference!(b"%s:%u: %s\0", file.as_ptr(), line, printed.as_ptr()),
                "line {line}"
            );

            let without_file = built(|writer| {
                write!(writer, "{line}: ");
                unsafe { writer.c_str(printed.as_ptr()) };
            });
            assert_eq!(without_file, c_reference!(b"%u: %s\0", line, printed.as_ptr()), "line {line}");
        }
    }

    #[test]
    fn job_summary_matches_c() {
        let command = CString::new("echo hi").unwrap();

        for (descriptor, pid, status) in
            [(-1 as c_int, 0 as c_long, 0 as c_int), (12, 4242, 256), (c_int::MAX, c_long::MIN, c_int::MIN)]
        {
            let native = built(|writer| {
                write!(writer, "Job {}: ", 5u32);
                writer.bytes(command.as_bytes());
                write!(writer, " [fd={descriptor}, pid={pid}, status={status}]");
            });

            assert_eq!(
                native,
                c_reference!(
                    b"Job %u: %s [fd=%d, pid=%ld, status=%d]\0",
                    5u32,
                    command.as_ptr(),
                    descriptor,
                    pid,
                    status
                ),
                "fd {descriptor}"
            );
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

        let native = built(|writer| unsafe {
            writer.bytes(b"invalid option: ");
            writer.c_str(argument.as_ptr());
        });

        assert_eq!(native, c_reference!(b"invalid option: %s\0", argument.as_ptr()));
    }

    /// The `"%s: %s"` shape, as `cmd_source_file` and `cmd_load_buffer` build it
    /// from `strerror` and a path that need not be UTF-8.
    #[test]
    fn error_reason_and_path_match_c() {
        let reason = CString::new("No such file or directory").unwrap();
        let path = CString::new(b"/tmp/\xfe.conf".as_slice()).unwrap();

        let native = built(|writer| unsafe {
            writer.c_str(reason.as_ptr());
            writer.bytes(b": ");
            writer.c_str(path.as_ptr());
        });

        assert_eq!(native, c_reference!(b"%s: %s\0", reason.as_ptr(), path.as_ptr()));
    }

    /// The `"%s %s not found"` shape from `cmd_server_access`, where both strings
    /// sit between literals rather than at the end.
    #[test]
    fn error_two_strings_between_literals_match_c() {
        let kind = CString::new("user").unwrap();
        let name = CString::new("alice").unwrap();

        let native = built(|writer| unsafe {
            writer.c_str(kind.as_ptr());
            writer.bytes(b" ");
            writer.c_str(name.as_ptr());
            writer.bytes(b" not found");
        });

        assert_eq!(native, c_reference!(b"%s %s not found\0", kind.as_ptr(), name.as_ptr()));
    }

    /// The one `%d` among the error formats, from `cmd_break_pane`. The index is a
    /// signed `int`, so the negative ends of the range are checked too.
    #[test]
    fn error_index_in_use_matches_c() {
        for index in [0 as c_int, 9, -1, c_int::MIN, c_int::MAX] {
            let native = built(|writer| write!(writer, "index in use: {index}"));

            assert_eq!(native, c_reference!(b"index in use: %d\0", index), "index {index}");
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
            unsafe {
                CStr::from_ptr(
                    message
                        .as_ptr()
                        .cast::<c_char>(),
                )
            }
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

        let native = built(|writer| unsafe {
            writer.c_str(value.as_ptr());
            writer.bytes(b"\n");
        });

        assert_eq!(native, c_reference!(b"%s\n\0", value.as_ptr()));
        assert_eq!(native, b"hello\xff\n");
    }

    #[test]
    fn file_print_string_then_newline_stops_at_argument_nul() {
        let value = b"head\0tail\0";

        let native = built(|writer| unsafe {
            writer.c_str(
                value
                    .as_ptr()
                    .cast(),
            );
            writer.bytes(b"\n");
        });

        assert_eq!(
            native,
            c_reference!(
                b"%s\n\0",
                value
                    .as_ptr()
                    .cast::<c_char>()
            )
        );
        assert_eq!(native, b"head\n");
    }

    /// The `"\n"` shape used by `cmd_capture_pane` after a raw buffer.
    #[test]
    fn file_print_newline_only_matches_c() {
        let native = built(|writer| writer.bytes(b"\n"));

        assert_eq!(native, c_reference!(b"\n\0"));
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
