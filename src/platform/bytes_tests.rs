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
fn name_value_pair_matches_c() {
    let name = CString::new("PATH").unwrap();
    let value = CString::new(b"/bin:\xc3\x28".as_slice()).unwrap();

    let native = built(|writer| unsafe {
        writer.c_str(name.as_ptr());
        writer.bytes(b"=");
        writer.c_str(value.as_ptr());
    });

    assert_eq!(
        native,
        c_reference!(b"%s=%s\0", name.as_ptr(), value.as_ptr())
    );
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
        c_reference!(
            b"%s=\"%s\"; export %s;\0",
            name.as_ptr(),
            escaped.as_ptr(),
            name.as_ptr()
        )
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

        assert_eq!(
            native,
            c_reference!(b"%d: %s\0", index as c_int, value.as_ptr()),
            "index {index}"
        );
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
        assert_eq!(
            without_file,
            c_reference!(b"%u: %s\0", line, printed.as_ptr()),
            "line {line}"
        );
    }
}

#[test]
fn job_summary_matches_c() {
    let command = CString::new("echo hi").unwrap();

    for (descriptor, pid, status) in [
        (-1 as c_int, 0 as c_long, 0 as c_int),
        (12, 4242, 256),
        (c_int::MAX, c_long::MIN, c_int::MIN),
    ] {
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

    assert_eq!(
        native,
        c_reference!(b"invalid option: %s\0", argument.as_ptr())
    );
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

    assert_eq!(
        native,
        c_reference!(b"%s: %s\0", reason.as_ptr(), path.as_ptr())
    );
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

    assert_eq!(
        native,
        c_reference!(b"%s %s not found\0", kind.as_ptr(), name.as_ptr())
    );
}

/// The one `%d` among the error formats, from `cmd_break_pane`. The index is a
/// signed `int`, so the negative ends of the range are checked too.
#[test]
fn error_index_in_use_matches_c() {
    for index in [0 as c_int, 9, -1, c_int::MIN, c_int::MAX] {
        let native = built(|writer| write!(writer, "index in use: {index}"));

        assert_eq!(
            native,
            c_reference!(b"index in use: %d\0", index),
            "index {index}"
        );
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
        unsafe { CStr::from_ptr(message.as_ptr().cast::<c_char>()) }.to_bytes(),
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

    assert!(
        failure.is_err(),
        "a failed allocation must not produce a message"
    );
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
        writer.c_str(value.as_ptr().cast());
        writer.bytes(b"\n");
    });

    assert_eq!(
        native,
        c_reference!(b"%s\n\0", value.as_ptr().cast::<c_char>())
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

    assert!(
        failure.is_err(),
        "a failed allocation must not produce a message"
    );
}
