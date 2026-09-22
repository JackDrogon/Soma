//! Message shapes and allocation failure of [`super::format_log`].
//!
//! The helper replaced a C varargs `xvasprintf`, so the checks are whether the
//! builder emits the same bytes, whether a disabled log skips the builder, and
//! whether a refused reservation ends the process the way `fatal` did.

use core::cell::Cell;
use core::ffi::{c_char, c_int};
use std::ffi::{CStr, CString};
use std::mem::zeroed;

use crate::app::log::{log_add_level, log_get_level, log_open};
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};
use crate::platform::bytes::{c_string_bytes, try_build_bytes, try_build_c_string};
use crate::platform::libc_bindings::snprintf;

use super::*;

/// Bytes the child's message carries. Odd and unused by the other allocation
/// harnesses so no unrelated reservation matches it.
const MESSAGE_SIZE: usize = 6181;

const CHILD_ENV: &str = "SOMA_FORMAT_LOG_ALLOC_FAILURE_CHILD";
const CHILD_TEST: &str = "format::log_tests::allocation_failure_child";
const LOG_PREFIX: &str = "tmux-format-log-allocation-";
const PROCEEDED: &str = "proceeded";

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

fn built(build: impl FnOnce(&mut crate::platform::bytes::ByteWriter)) -> Vec<u8> {
    let message = try_build_bytes(build).expect("message must fit");
    c_string_bytes(&message).to_vec()
}

unsafe fn with_expand_state(flags: c_int, body: impl FnOnce(*mut format_expand_state)) {
    let ft = format_create_no_jobs(::core::ptr::null_mut(), ::core::ptr::null_mut(), 0, flags);
    let mut es: format_expand_state = zeroed();
    es.ft = ft;
    body(&raw mut es);
    format_free(ft);
}

/// `format_log1` evaluated its arguments and then returned without formatting
/// them. The closure must not run either, including side effects.
#[test]
fn logging_disabled_does_not_run_the_builder() {
    assert_eq!(
        unsafe { log_get_level() },
        0,
        "another test left logging enabled"
    );
    let called = Cell::new(false);
    unsafe {
        with_expand_state(0, |es| {
            format_log(es, c"format_log".as_ptr(), |_| called.set(true));
        });
    }
    assert!(
        !called.get(),
        "a disabled log still ran the message builder"
    );
}

#[test]
fn verbose_flag_runs_the_builder_without_a_cmdq_item() {
    let called = Cell::new(false);
    unsafe {
        with_expand_state(FORMAT_VERBOSE, |es| {
            format_log(es, c"format_log".as_ptr(), |message| {
                called.set(true);
                message.bytes(b"hi");
            });
        });
    }
    assert!(
        called.get(),
        "FORMAT_VERBOSE must still assemble the message"
    );
}

#[test]
fn raw_bytes_and_first_nul_match_c() {
    let value = CString::new(b"caf\xe9 \xff".as_slice()).unwrap();
    let native = built(|writer| unsafe {
        writer.bytes(b"format '");
        writer.c_str(value.as_ptr());
        writer.bytes(b"' found: ");
        writer.c_str(value.as_ptr());
    });
    assert_eq!(
        native,
        c_reference!(b"format '%s' found: %s\0", value.as_ptr(), value.as_ptr())
    );

    let terminated = try_build_c_string(|writer| {
        writer.bytes(b"head");
        writer.narrow_char(0);
        writer.bytes(b"tail");
    })
    .expect("message must fit");
    assert_eq!(terminated, b"head\0");
}

#[test]
fn literal_percent_numeric_and_precision_match_c() {
    let id = 7u32;
    let idx = -1 as c_int;
    let limit = -3 as c_int;
    let n: usize = 4;
    let ch = b'H' as c_int;
    let text = CString::new("host").unwrap();
    let spaces = CString::new("          ").unwrap();

    let percent = built(|writer| write!(writer, "pane loop: %{id}"));
    assert_eq!(percent, c_reference!(b"pane loop: %%%u\0", id));

    let unsigned = built(|writer| {
        write!(writer, "window loop: {} @{}", idx as u32, id);
    });
    assert_eq!(
        unsigned,
        c_reference!(b"window loop: %u @%u\0", idx as u32, id)
    );

    let signed = built(|writer| {
        write!(writer, "applied length limit {limit}: ");
        unsafe { writer.c_str(text.as_ptr()) };
    });
    assert_eq!(
        signed,
        c_reference!(b"applied length limit %d: %s\0", limit, text.as_ptr())
    );

    let size = built(|writer| write!(writer, "found #*{n}["));
    assert_eq!(size, c_reference!(b"found #*%zu[\0", n));

    let narrow = built(|writer| {
        writer.bytes(b"found #");
        writer.narrow_char(ch);
        writer.bytes(b": ");
        unsafe { writer.c_str(text.as_ptr()) };
    });
    assert_eq!(narrow, c_reference!(b"found #%c: %s\0", ch, text.as_ptr()));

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

    let key = CString::new("inner{key}").unwrap();
    let precision_arg = built(|writer| unsafe {
        writer.bytes(b"found #{}: ");
        writer.c_str_precision(key.as_ptr(), n as c_int);
    });
    assert_eq!(
        precision_arg,
        c_reference!(b"found #{}: %.*s\0", n as c_int, key.as_ptr())
    );
}

#[test]
fn fixed_float_appender_matches_c_snprintf() {
    let mut values = vec![
        0.0,
        -0.0,
        0.5,
        -0.5,
        1.5,
        -1.5,
        2.5,
        -2.5,
        1.25,
        -1.25,
        f64::from_bits(1),
        f64::from_bits(1 | (1 << 63)),
        f64::from_bits(0x000f_ffff_ffff_ffff),
        f64::MIN_POSITIVE,
        f64::EPSILON,
        f64::MAX,
        f64::MIN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::from_bits(0x7ff8_0000_0000_0000),
        f64::from_bits(0xfff8_0000_0000_0000),
        f64::from_bits(0x7ff0_0000_0000_0001),
        f64::from_bits(0xfff0_0000_0000_0001),
    ];

    let mut bits = 0x4d59_5df4_d0f3_3173u64;
    let mut random_finite = 0;
    while random_finite < 512 {
        bits = bits
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let value = f64::from_bits(bits);
        if value.is_finite() {
            values.push(value);
            random_finite += 1;
        }
    }

    for precision in [-100, -1, 0, 1, 2, 6, 100] {
        for &value in &values {
            let native = built(|writer| {
                append_fixed_float(writer, precision as u_int, value);
            });
            let reference = c_reference!(b"%.*f\0", precision, value);
            assert_eq!(
                native,
                reference,
                "precision {precision}, value bits {:#018x}",
                value.to_bits(),
            );
        }
    }
}

#[test]
fn message_allocation_failure_exits_like_fatal() {
    prove_fatal(
        "format-log-message",
        MESSAGE_SIZE,
        "fatal: Cannot allocate memory: xvasprintf",
    );
}

/// `try_build_c_string` copies the assembled bytes into a second buffer. That
/// reservation is a different allocation from the ByteWriter itself.
#[test]
fn terminated_buffer_allocation_failure_exits_like_fatal() {
    prove_fatal(
        "format-log-terminated",
        MESSAGE_SIZE + 1,
        "fatal: Cannot allocate memory: xvasprintf",
    );
}

#[test]
fn logging_succeeds_without_the_injected_failure() {
    let run_root = new_run_root("format-log-proceeds");

    let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, MESSAGE_SIZE, None);
    let log = child_log(&run_root, LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(0),
        "proceeds child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        !log.contains("fatal:"),
        "proceeds child reported a fatal without an injected failure:\n{log}",
    );
    assert!(
        run_root.join(PROCEEDED).is_file(),
        "proceeds child never finished format_log",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean format-log allocation directory");
}

fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
    let run_root = new_run_root(case);
    let preload = compile_interposer(&run_root);

    let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
    let log = child_log(&run_root, LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(1),
        "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("memory allocation of"),
        "{case} aborted in the allocator instead of exiting like fatal:\n{stderr}",
    );
    assert_timestamped_fatal(&log, expected_fatal);
    assert!(
        !run_root.join(PROCEEDED).exists(),
        "{case} finished format_log after a refused allocation",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean format-log allocation directory");
}

#[test]
fn allocation_failure_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    unsafe {
        log_add_level();
        log_open(c"format-log-allocation".as_ptr());
    }

    let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
    text.resize(MESSAGE_SIZE, b'x');

    unsafe {
        with_expand_state(FORMAT_VERBOSE, |es| {
            arm_interposer();
            format_log(es, c"format_log".as_ptr(), |message| message.bytes(&text));
        });
    }

    std::fs::write(PROCEEDED, b"1").expect("failed to record format-log allocation progress");
}
