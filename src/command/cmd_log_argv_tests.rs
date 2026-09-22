//! Captured `cmd_log_argv` lines: prefix, indices, and raw argv bytes.
//!
//! Logging writes a timestamped file rather than a return value, so the case
//! re-runs this binary as a child in a private directory and reads that file.

use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::app::log::{log_add_level, log_open};
use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB, free, stravis};

use super::cmd_log_argv;

const CHILD_ENV: &str = "SOMA_CMD_LOG_ARGV_CHILD";
const CHILD_TEST: &str = "command::cmd::cmd_log_argv_tests::capture_child";
const LOG_PREFIX: &str = "tmux-cmd-log-argv-";

#[test]
fn captured_log_prefix_indices_and_raw_bytes() {
    let run_root = new_run_root();
    let output = run_child(&run_root);
    let log = child_log_bytes(&run_root);

    assert_eq!(
        output.status.code(),
        Some(0),
        "capture child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&log),
    );
    assert_eq!(log_messages(&log), expected_messages());

    std::fs::remove_dir_all(&run_root).expect("failed to clean cmd_log_argv capture directory");
}

#[test]
fn capture_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    unsafe {
        log_add_level();
        log_open(c"cmd-log-argv".as_ptr());
        log_fixture_argv();
    }
}

unsafe fn log_fixture_argv() {
    let ascii = CString::new("foo").unwrap();
    let raw = CString::new(b"caf\xe9 \xff".as_slice()).unwrap();
    let mut argv = [ascii.as_ptr().cast_mut(), raw.as_ptr().cast_mut()];
    cmd_log_argv(2, argv.as_mut_ptr(), c"cmd_pack_argv");
    cmd_log_argv(2, argv.as_mut_ptr(), c"job_run:");
    cmd_log_argv(0, argv.as_mut_ptr(), c"args_copy");
}

fn expected_messages() -> Vec<Vec<u8>> {
    let ascii = b"foo".as_slice();
    let raw = b"caf\xe9 \xff".as_slice();
    [
        vis_line(b"cmd_pack_argv", 0, ascii),
        vis_line(b"cmd_pack_argv", 1, raw),
        vis_line(b"job_run:", 0, ascii),
        vis_line(b"job_run:", 1, raw),
    ]
    .into()
}

fn vis_line(prefix: &[u8], index: i32, value: &[u8]) -> Vec<u8> {
    let mut formatted = prefix.to_vec();
    formatted.extend_from_slice(b": argv[");
    formatted.extend_from_slice(index.to_string().as_bytes());
    formatted.extend_from_slice(b"]=");
    formatted.extend_from_slice(value);
    vis_bytes(&formatted)
}

fn vis_bytes(src: &[u8]) -> Vec<u8> {
    let cstr = CString::new(src).expect("fixture bytes must not contain NUL");
    let mut out = std::ptr::null_mut::<::core::ffi::c_char>();
    unsafe {
        let written = stravis(
            &raw mut out,
            cstr.as_ptr(),
            VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL,
        );
        assert!(written != -1, "stravis failed");
        let bytes = CStr::from_ptr(out).to_bytes().to_vec();
        free(out.cast());
        bytes
    }
}

fn log_messages(log: &[u8]) -> Vec<Vec<u8>> {
    log.split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| {
            let space = line
                .iter()
                .position(|&byte| byte == b' ')
                .expect("log line has no timestamp");
            line[space + 1..].to_vec()
        })
        .collect()
}

fn new_run_root() -> PathBuf {
    let run_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("_ref/tmp")
        .join(format!("cmd-log-argv-{}", std::process::id()));
    std::fs::create_dir_all(&run_root).expect("failed to create cmd_log_argv capture directory");
    run_root
}

fn run_child(run_root: &Path) -> std::process::Output {
    let executable = std::env::current_exe().expect("missing current unit-test executable");
    Command::new("/usr/bin/timeout")
        .args(["--signal=TERM", "--kill-after=1s", "5s"])
        .arg(executable)
        .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, "1")
        .env("LC_ALL", "C")
        .current_dir(run_root)
        .output()
        .expect("failed to launch cmd_log_argv capture child")
}

fn child_log_bytes(run_root: &Path) -> Vec<u8> {
    std::fs::read_dir(run_root)
        .expect("failed to inspect cmd_log_argv capture directory")
        .map(|entry| {
            entry
                .expect("failed to inspect cmd_log_argv capture artifact")
                .path()
        })
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(LOG_PREFIX))
        })
        .map(|path| std::fs::read(path).expect("failed to read cmd_log_argv capture log"))
        .unwrap_or_default()
}
