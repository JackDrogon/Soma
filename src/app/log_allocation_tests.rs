//! Allocation failure of the native logfile path and record builders.
//!
//! Both builders used to grow a `Vec` with infallible appends, so a refused
//! reservation aborted the process. The path is the old `xasprintf`: the
//! logfile is already closed, and the failure has to `fatal` with exit 1. The
//! record is the old `vasprintf`/`stravis` neighbour: a refused build returns
//! without writing any of that message, and the next message still lands.
//!
//! Each case re-runs this test binary under the shared allocation interposer,
//! which refuses exactly one reservation of the size the builder actually
//! asks for. That size is the amortized `Vec` growth, not a stand-in, and it
//! is not a size `vasprintf` or `stravis` request for the same message — those
//! already return, so failing them would not exercise the native builder.

use std::ffi::CString;
use std::path::Path;
use std::process::Output;

use crate::platform::alloc_failure_harness::{
    arm_interposer, child_log, compile_interposer, new_run_root, run_child,
};

use super::*;

/// Name bytes between `tmux-` and `-<pid>.log`.
///
/// Both the infallible `extend_from_slice` and `ByteWriter::try_reserve` grow
/// the `tmux-` prefix to exactly `5 + PATH_NAME_LEN` once that exceeds 16.
/// The name stays inside `NAME_MAX` with a 7-digit pid (`pid_max` here is
/// 4194304), so the no-injection control can still create the file.
const PATH_NAME_LEN: usize = 230;
const PATH_GROWTH: usize = 5 + PATH_NAME_LEN;

/// Escaped message body. At or below 200 bytes this glibc `vasprintf` asks
/// for exactly `len + 1` (measured: 200 exact, 256 starts the 312/488/...
/// growth). `stravis` then `calloc`s `4 * (len + 1)` and `realloc`s `len + 1`.
/// The record growth is the 18-byte `"%lld.%06d "` prefix (10-digit seconds)
/// plus the body, which is none of those sizes.
const MESSAGE_LEN: usize = 181;
const RECORD_PREFIX_LEN: usize = 18;
const RECORD_GROWTH: usize = RECORD_PREFIX_LEN + MESSAGE_LEN;

const _: () = assert!(PATH_GROWTH > 16);
const _: () = assert!(PATH_GROWTH != 5 && PATH_GROWTH != 8);
const _: () = assert!(MESSAGE_LEN <= 200);
const _: () = assert!(RECORD_GROWTH != MESSAGE_LEN + 1);
const _: () = assert!(RECORD_GROWTH != 4 * (MESSAGE_LEN + 1));

const PATH_ENV: &str = "SOMA_LOG_ALLOC_PATH_CHILD";
const RECORD_ENV: &str = "SOMA_LOG_ALLOC_RECORD_CHILD";
const PATH_CHILD: &str = "app::log::log_allocation_tests::path_allocation_child";
const RECORD_CHILD: &str = "app::log::log_allocation_tests::record_allocation_child";
const PROCEEDED: &str = "proceeded";
const RECORD_LOG_PREFIX: &str = "tmux-record-alloc-";
const NEXT_MESSAGE: &str = "next-record-ok";

#[test]
fn path_growth_failure_exits_one_not_abort() {
    let run_root = fresh_root("log-path");
    let preload = compile_interposer(&run_root);

    let output = run_child(&run_root, PATH_ENV, PATH_CHILD, PATH_GROWTH, Some(&preload));

    assert_eq!(
        output.status.code(),
        Some(1),
        "path growth did not exit 1{}",
        diagnostics(&output, &run_root),
    );
    assert!(
        !stderr_text(&output).contains("memory allocation of"),
        "path growth aborted in the allocator instead of exiting 1{}",
        diagnostics(&output, &run_root),
    );
    assert!(
        !run_root.join(PROCEEDED).exists(),
        "path growth returned from log_open after a refused allocation{}",
        diagnostics(&output, &run_root),
    );
    assert!(
        long_log(&run_root).is_none(),
        "a refused path still created a logfile{}",
        diagnostics(&output, &run_root),
    );
    let seed = seed_log(&run_root);
    assert!(
        !seed.contains("fatal:") && !seed.contains("xvasprintf"),
        "fatal wrote a diagnostic after the logfile was already closed:\n{seed}",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean path allocation directory");
}

#[test]
fn record_growth_failure_drops_the_message_and_the_next_is_written() {
    let run_root = fresh_root("log-record");
    let preload = compile_interposer(&run_root);

    let output = run_child(
        &run_root,
        RECORD_ENV,
        RECORD_CHILD,
        RECORD_GROWTH,
        Some(&preload),
    );
    let log = child_log(&run_root, RECORD_LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(0),
        "record growth did not return normally{}",
        diagnostics(&output, &run_root),
    );
    assert!(
        !stderr_text(&output).contains("memory allocation of"),
        "record growth aborted instead of dropping the message{}",
        diagnostics(&output, &run_root),
    );
    assert!(
        run_root.join(PROCEEDED).is_file(),
        "record growth did not reach the following message{}",
        diagnostics(&output, &run_root),
    );
    let lines = record_lines(&log);
    assert_eq!(
        lines.len(),
        1,
        "a refused record left a partial or extra line:\n{log}",
    );
    assert_complete_record(&lines[0], NEXT_MESSAGE);
    assert!(
        !log.contains(&"x".repeat(MESSAGE_LEN)),
        "a refused record still wrote the message:\n{log}",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean record allocation directory");
}

/// Same children and payloads with nothing refused. The path file is created
/// and both record lines land, so the failures above are the injection.
#[test]
fn path_and_record_proceed_without_injection() {
    let path_root = fresh_root("log-path-proceeds");
    let path = run_child(&path_root, PATH_ENV, PATH_CHILD, PATH_GROWTH, None);
    assert_eq!(
        path.status.code(),
        Some(0),
        "path control did not finish normally{}",
        diagnostics(&path, &path_root),
    );
    assert!(
        path_root.join(PROCEEDED).is_file(),
        "path control never returned from log_open{}",
        diagnostics(&path, &path_root),
    );
    let created = long_log(&path_root).unwrap_or_else(|| {
        panic!(
            "path control did not create the logfile{}",
            diagnostics(&path, &path_root),
        )
    });
    let created_log = std::fs::read_to_string(&created).expect("failed to read path control log");
    assert!(
        created_log.contains("path-opened"),
        "path control opened a file but did not write:\n{created_log}",
    );
    std::fs::remove_dir_all(&path_root).expect("failed to clean path control directory");

    let record_root = fresh_root("log-record-proceeds");
    let record = run_child(&record_root, RECORD_ENV, RECORD_CHILD, RECORD_GROWTH, None);
    let log = child_log(&record_root, RECORD_LOG_PREFIX);
    assert_eq!(
        record.status.code(),
        Some(0),
        "record control did not finish normally{}",
        diagnostics(&record, &record_root),
    );
    let lines = record_lines(&log);
    assert_eq!(
        lines.len(),
        2,
        "record control did not write both lines:\n{log}"
    );
    assert_ten_digit_seconds(&lines[0]);
    assert!(
        lines[0].ends_with(&"x".repeat(MESSAGE_LEN)),
        "record control changed the message body:\n{log}",
    );
    assert_complete_record(&lines[1], NEXT_MESSAGE);
    std::fs::remove_dir_all(&record_root).expect("failed to clean record control directory");
}

#[test]
fn path_allocation_child() {
    if std::env::var_os(PATH_ENV).is_none() {
        return;
    }
    let name = CString::new(vec![b'n'; PATH_NAME_LEN]).unwrap();
    unsafe {
        log_add_level();
        log_open(c"path-seed".as_ptr());
        log_debug(c"seed-open".as_ptr());
        arm_interposer();
        log_open(name.as_ptr());
        log_debug(c"path-opened".as_ptr());
    }
    std::fs::write(PROCEEDED, b"1").expect("failed to record path allocation progress");
}

#[test]
fn record_allocation_child() {
    if std::env::var_os(RECORD_ENV).is_none() {
        return;
    }
    let payload = CString::new(vec![b'x'; MESSAGE_LEN]).unwrap();
    unsafe {
        log_add_level();
        log_open(c"record-alloc".as_ptr());
        arm_interposer();
        log_debug(c"%s".as_ptr(), payload.as_ptr());
        log_debug(c"next-record-ok".as_ptr());
    }
    std::fs::write(PROCEEDED, b"1").expect("failed to record record allocation progress");
}

fn fresh_root(case: &str) -> std::path::PathBuf {
    let run_root = new_run_root(case);
    // A reused pid would otherwise keep the previous run's logfile.
    std::fs::remove_dir_all(&run_root).ok();
    std::fs::create_dir_all(&run_root).expect("failed to create allocation-failure directory");
    run_root
}

fn stderr_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn diagnostics(output: &Output, run_root: &Path) -> String {
    format!(
        ": {}\nstdout:\n{}\nstderr:\n{}\nfiles:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        stderr_text(output),
        dir_listing(run_root),
    )
}

fn dir_listing(run_root: &Path) -> String {
    let mut names: Vec<String> = std::fs::read_dir(run_root)
        .expect("failed to inspect allocation-failure directory")
        .map(|entry| {
            entry
                .expect("failed to inspect an allocation artifact")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names.join("\n")
}

fn seed_log(run_root: &Path) -> String {
    std::fs::read_dir(run_root)
        .expect("failed to inspect path allocation directory")
        .map(|entry| entry.expect("failed to inspect a path artifact").path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("tmux-path-seed-"))
        })
        .map(|path| std::fs::read_to_string(path).expect("failed to read the seed logfile"))
        .unwrap_or_default()
}

fn long_log(run_root: &Path) -> Option<std::path::PathBuf> {
    let prefix = format!("tmux-{}", "n".repeat(PATH_NAME_LEN));
    std::fs::read_dir(run_root)
        .expect("failed to inspect path allocation directory")
        .map(|entry| entry.expect("failed to inspect a path artifact").path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(&prefix))
        })
}

fn record_lines(log: &str) -> Vec<&str> {
    log.lines().filter(|line| !line.is_empty()).collect()
}

fn assert_complete_record(line: &str, message: &str) {
    let (timestamp, text) = line
        .split_once(' ')
        .unwrap_or_else(|| panic!("record has no timestamp: {line:?}"));
    assert_timestamp_shape(timestamp);
    assert_eq!(text, message, "unexpected record text");
}

fn assert_ten_digit_seconds(line: &str) {
    let timestamp = line
        .split_once(' ')
        .unwrap_or_else(|| panic!("record has no timestamp: {line:?}"))
        .0;
    let seconds = timestamp
        .split_once('.')
        .unwrap_or_else(|| panic!("timestamp has no fractional part: {timestamp:?}"))
        .0;
    assert_eq!(
        seconds.len(),
        10,
        "record growth size assumes a 10-digit second, got {timestamp}",
    );
}

fn assert_timestamp_shape(timestamp: &str) {
    let (seconds, microseconds) = timestamp
        .split_once('.')
        .unwrap_or_else(|| panic!("timestamp is not seconds.microseconds: {timestamp:?}"));
    assert!(
        !seconds.is_empty() && seconds.bytes().all(|byte| byte.is_ascii_digit()),
        "timestamp has no seconds: {timestamp:?}",
    );
    assert!(
        microseconds.len() == 6 && microseconds.bytes().all(|byte| byte.is_ascii_digit()),
        "timestamp has no six-digit microseconds: {timestamp:?}",
    );
}
