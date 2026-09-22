//! [`super::paste_make_sample`] against the C body it replaced.
//!
//! Most cases build the sample twice from the same bytes: once with the
//! function, once with a reference that still allocates the C way and calls the
//! same `utf8_strvis` and `strlcpy`. The two have to agree byte for byte,
//! including where a long or heavily escaped sample is cut, so the change of
//! owner cannot quietly change the escaped text or the cut position.

use std::ffi::CStr;
use std::path::Path;

use crate::app::log::{log_add_level, log_open};
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};
use crate::platform::libc_bindings::strlcpy;

use super::*;

unsafe extern "C" {
    unsafe fn xreallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
}

/// A paste buffer over borrowed bytes. `paste_make_sample` reads only the data
/// and the size, so no buffer has to be registered with the server.
fn buffer_over(data: &[u8]) -> paste_buffer {
    let mut pb: paste_buffer = unsafe { ::core::mem::zeroed() };
    pb.data = data.as_ptr() as *mut ::core::ffi::c_char;
    pb.size = data.len() as size_t;
    pb
}

/// The C body of `paste_make_sample`: one `xreallocarray` of eight bytes per
/// source byte, one `utf8_strvis`, and `strlcpy` of the mark at the width.
///
/// # Safety
/// `pb` must hold at least one byte; `xreallocarray` ends the process on a zero
/// size, which is what made the empty case worth stating separately.
unsafe fn reference_sample(pb: *mut paste_buffer) -> Vec<u8> {
    let width: size_t = 200 as size_t;
    let mut len = (*pb).size;
    if len > width {
        len = width;
    }
    let buf = xreallocarray(::core::ptr::null_mut(), len, 8 as size_t) as *mut ::core::ffi::c_char;
    let used = utf8_strvis(
        buf,
        (*pb).data,
        len,
        VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL,
    );
    if (*pb).size > width || used > width {
        strlcpy(buf.offset(width as isize), c"...".as_ptr(), 4 as size_t);
    }
    let bytes = CStr::from_ptr(buf).to_bytes().to_vec();
    free(buf as *mut ::core::ffi::c_void);
    bytes
}

fn sample_of(data: &[u8]) -> Vec<u8> {
    let mut pb = buffer_over(data);
    unsafe { paste_make_sample(&raw mut pb) }.into_bytes()
}

fn assert_matches_reference(case: &str, data: &[u8]) {
    let mut pb = buffer_over(data);
    let reference = unsafe { reference_sample(&raw mut pb) };
    assert_eq!(
        sample_of(data),
        reference,
        "{case}: the sample no longer matches the C reference",
    );
}

/// Bytes whose escape crosses the width: the 200th source byte opens a
/// multi-byte character that `utf8_strvis` cannot complete, so it is escaped
/// octally and the cut lands inside that escape.
fn utf8_across_the_cut() -> Vec<u8> {
    let mut data = vec![b'a'; 199];
    data.extend_from_slice("ééé".as_bytes());
    data
}

#[test]
fn escaped_samples_match_the_c_reference() {
    for (case, data) in [
        ("one byte", vec![b'a']),
        ("nul, control and high bytes", vec![0, 1, 0x7f, 0x80, 0xff]),
        ("tab, newline and escape", b"a\tb\nc\r\x1bd".to_vec()),
        ("just below the width", vec![b'a'; 199]),
        ("exactly the width", vec![b'a'; 200]),
        ("one past the width", vec![b'a'; 201]),
        ("escapes grown past the width", vec![0xff; 60]),
        ("whole multi-byte characters", "→→→→→".as_bytes().to_vec()),
        ("multi-byte character across the cut", utf8_across_the_cut()),
    ] {
        assert_matches_reference(case, &data);
    }
}

#[test]
fn a_sample_at_or_below_the_width_is_not_marked() {
    assert_eq!(sample_of(&vec![b'a'; 199]), vec![b'a'; 199]);
    assert_eq!(sample_of(&vec![b'a'; 200]), vec![b'a'; 200]);
}

#[test]
fn a_longer_buffer_is_cut_at_the_width_and_marked() {
    let mut expected = vec![b'a'; 200];
    expected.extend_from_slice(b"...");
    assert_eq!(sample_of(&vec![b'a'; 201]), expected);
}

/// Escaping alone can pass the width even when the buffer does not: sixty high
/// bytes become four octal digits each.
#[test]
fn an_escape_past_the_width_is_cut_at_the_same_place() {
    let sample = sample_of(&vec![0xff; 60]);
    let mut expected = b"\\377".repeat(50);
    expected.truncate(200);
    expected.extend_from_slice(b"...");
    assert_eq!(sample, expected);
}

/// The cut is a byte position, so it may fall inside an escape.
#[test]
fn the_cut_ignores_character_boundaries() {
    let sample = sample_of(&utf8_across_the_cut());
    let mut expected = vec![b'a'; 199];
    expected.extend_from_slice(b"\\...");
    assert_eq!(sample, expected);
}

/// `paste_add`, `paste_set` and the one `paste_replace` call site all refuse a
/// zero-length buffer, so an empty sample is unreachable in the server. Asking
/// anyway is still the old `xreallocarray` error, not a one-byte overrun and
/// not an empty sample: a zero count ends the process under `fatalx` before
/// any allocation. No interposer is involved; nothing is reserved to refuse.
#[test]
fn a_zero_length_buffer_exits_like_fatalx() {
    let run_root = new_run_root("paste-sample-zero-size");

    let output = run_child(&run_root, ZERO_ENV, ZERO_TEST, 0, None);
    let log = child_log(&run_root, ZERO_LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(1),
        "a zero-length sample did not exit like fatalx: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert_timestamped_fatal(&log, "fatal: xreallocarray: zero size");
    assert!(
        !run_root.join(PROCEEDED).exists(),
        "the child finished a sample of a zero-length buffer",
    );

    std::fs::remove_dir_all(&run_root)
        .expect("failed to clean the paste sample zero-size directory");
}

const CHILD_ENV: &str = "SOMA_PASTE_SAMPLE_ALLOC_FAILURE_CHILD";
const CHILD_TEST: &str = "app::paste::paste_sample_tests::allocation_failure_child";
const LOG_PREFIX: &str = "tmux-paste-sample-allocation-";
const PROCEEDED: &str = "proceeded";

const ZERO_ENV: &str = "SOMA_PASTE_SAMPLE_ZERO_SIZE_CHILD";
const ZERO_TEST: &str = "app::paste::paste_sample_tests::zero_length_child";
const ZERO_LOG_PREFIX: &str = "tmux-paste-sample-zero-";

/// Bytes the refused reservation asks for: the widest sample, eight per source
/// byte, the count C passed to `xreallocarray`. The terminator `utf8_strvis`
/// writes fits in that reservation, so the diagnostic quotes 1600, not 1601.
/// No other allocation in the child has that size.
const FAIL_SIZE: usize = SAMPLE_WIDTH * 8;

/// Source bytes the child samples. Longer than the width so the reservation is
/// the largest one, and allocated before the interposer is armed.
const CHILD_SIZE: usize = 300;

#[test]
fn sample_allocation_failure_exits_like_fatal() {
    let run_root = new_run_root("paste-sample-buffer");
    let preload = compile_interposer(&run_root);

    let output = spawn(&run_root, Some(&preload));
    let log = child_log(&run_root, LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(1),
        "refused sample allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("memory allocation of"),
        "the sample aborted in the allocator instead of exiting like fatal:\n{stderr}",
    );
    assert_timestamped_fatal(
        &log,
        &format!("fatal: Cannot allocate memory: xreallocarray: allocating {FAIL_SIZE} bytes"),
    );
    assert!(
        !run_root.join(PROCEEDED).exists(),
        "the child finished a sample after a refused allocation",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean the paste sample failure directory");
}

/// Negative control: the same child and the same bytes with only the
/// interposer removed, so the fatal above is attributable to the injected
/// failure rather than to the sample or the harness.
#[test]
fn sampling_proceeds_without_the_injected_failure() {
    let run_root = new_run_root("paste-sample-proceeds");

    let output = spawn(&run_root, None);
    let log = child_log(&run_root, LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(0),
        "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        !log.contains("fatal:"),
        "control child reported a fatal without an injected failure:\n{log}",
    );
    assert!(
        run_root.join(PROCEEDED).is_file(),
        "control child never finished a sample",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean the paste sample control directory");
}

fn spawn(run_root: &Path, preload: Option<&Path>) -> std::process::Output {
    run_child(run_root, CHILD_ENV, CHILD_TEST, FAIL_SIZE, preload)
}

#[test]
fn allocation_failure_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    unsafe {
        log_add_level();
        log_open(c"paste-sample-allocation".as_ptr());
    }

    // Built with spare capacity before arming, so neither the source bytes nor
    // their length can be confused with the reservation under test.
    let mut data = Vec::with_capacity(2 * CHILD_SIZE);
    data.resize(CHILD_SIZE, b'a');
    let mut pb = buffer_over(&data);

    arm_interposer();
    let sample = unsafe { paste_make_sample(&raw mut pb) };

    std::fs::write(PROCEEDED, sample.as_bytes()).expect("failed to record paste sample progress");
}

#[test]
fn zero_length_child() {
    if std::env::var_os(ZERO_ENV).is_none() {
        return;
    }
    unsafe {
        log_add_level();
        log_open(c"paste-sample-zero".as_ptr());
    }

    let mut pb = buffer_over(b"");
    let sample = unsafe { paste_make_sample(&raw mut pb) };

    std::fs::write(PROCEEDED, sample.as_bytes()).expect("failed to record paste sample progress");
}
