//! Ownership of the diagnostic logfile: who opens it, how it is written, and
//! when its descriptor goes away.
//!
//! The logger is a process-global, so every case runs in a fresh child of this
//! test binary with a private directory under `_ref/tmp`; the parent process
//! keeps its own logger untouched and only inspects what the child left behind.

use std::ffi::{CStr, CString};
use std::fs;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use nix::fcntl::{FcntlArg, FdFlag, fcntl};

use crate::platform::libc_bindings::{__errno_location, ENOENT, strerror};

use super::*;

const CHILD_ENV: &str = "SOMA_LOG_OWNERSHIP_CHILD";
const CHILD_TEST: &str = "app::log::log_ownership_tests::scenario_child";
const LOG_PREFIX: &[u8] = b"tmux-";

// -- Cases ----------------------------------------------------------------

#[test]
fn reopening_replaces_the_descriptor_and_closing_releases_it() {
    let run = Scenario::run("reopen");
    run.assert_success();
    assert_eq!(
        run.log_messages(),
        vec![b"before reopen".to_vec(), b"after reopen".to_vec()],
        "the reopened logfile should append to the same path",
    );
}

#[test]
fn opening_appends_to_an_existing_file() {
    let run = Scenario::run("append");
    run.assert_success();
    let log = run.log_bytes();
    assert!(
        log.starts_with(b"seed line\n"),
        "existing content was not preserved: {}",
        String::from_utf8_lossy(&log),
    );
    assert_eq!(run.log_messages(), vec![b"appended".to_vec()]);
}

#[test]
fn the_descriptor_keeps_the_c_base_close_on_exec_flag() {
    Scenario::run("cloexec").assert_success();
}

#[test]
fn a_zero_log_level_opens_nothing() {
    let run = Scenario::run("disabled");
    run.assert_success();
    assert_eq!(run.log_files(), Vec::<PathBuf>::new());
}

#[test]
fn a_failed_open_is_silent_rather_than_fatal() {
    // The child turns the log path into a directory first, so the open fails.
    Scenario::run("failed-open").assert_success();
}

#[test]
fn raw_name_and_message_bytes_survive_the_native_path_and_write() {
    let run = Scenario::run("raw-bytes");
    run.assert_success();

    let name = run.log_file_name();
    assert!(
        name.starts_with(b"tmux-raw-caf\xe9-") && name.ends_with(b".log"),
        "unexpected logfile name: {}",
        String::from_utf8_lossy(&name),
    );
    let pid = &name[b"tmux-raw-caf\xe9-".len()..name.len() - b".log".len()];
    assert!(
        !pid.is_empty() && pid.iter().all(u8::is_ascii_digit),
        "logfile name carries no pid: {}",
        String::from_utf8_lossy(&name),
    );

    let log = run.log_bytes();
    let (timestamp, message) = split_record(&log);
    assert_timestamp_shape(timestamp);
    assert_eq!(
        message,
        // stravis(VIS_OCTAL|VIS_CSTYLE) renders the non-UTF-8 bytes octally.
        b"raw \\377 tail".as_slice(),
        "escaping changed: {}",
        String::from_utf8_lossy(message),
    );
}

#[test]
fn fatal_reports_the_errno_prefix_and_exits_one() {
    let run = Scenario::run("fatal");
    assert_eq!(
        run.output.status.code(),
        Some(1),
        "fatal did not exit 1{}",
        run.diagnostics(),
    );

    let mut expected = b"fatal: ".to_vec();
    expected.extend_from_slice(errno_text(ENOENT).as_bytes());
    expected.extend_from_slice(b": boom");
    assert_eq!(run.log_messages(), vec![expected]);
}

// -- Child side -----------------------------------------------------------

#[test]
fn scenario_child() {
    let Some(scenario) = std::env::var_os(CHILD_ENV) else {
        return;
    };
    unsafe {
        match scenario.as_os_str().as_bytes() {
            b"reopen" => child_reopen(),
            b"append" => child_append(),
            b"cloexec" => child_cloexec(),
            b"disabled" => child_disabled(),
            b"failed-open" => child_failed_open(),
            b"raw-bytes" => child_raw_bytes(),
            b"fatal" => child_fatal(),
            other => panic!("unknown scenario {}", String::from_utf8_lossy(other)),
        }
    }
}

unsafe fn child_reopen() {
    let name = c"reopen";
    let path = log_file_path(name.as_ptr());

    log_add_level();
    log_open(name.as_ptr());
    assert_eq!(
        open_descriptors_for(&path),
        vec![log_descriptor()],
        "the first open should leave exactly one descriptor on the logfile",
    );
    log_debug(c"before reopen".as_ptr());

    log_open(name.as_ptr());
    assert_eq!(
        open_descriptors_for(&path),
        vec![log_descriptor()],
        "reopening should have closed the previous descriptor",
    );
    log_debug(c"after reopen".as_ptr());

    log_close();
    assert!(
        (*(&raw const LOG_FILE)).is_none(),
        "closing should drop the owner",
    );
    assert_eq!(
        open_descriptors_for(&path),
        Vec::<i32>::new(),
        "closing should have released the descriptor",
    );

    // A second close must stay a no-op rather than a double release.
    log_close();
}

unsafe fn child_append() {
    let name = c"append";
    fs::write(log_file_path(name.as_ptr()), b"seed line\n").expect("failed to seed the logfile");

    log_add_level();
    log_open(name.as_ptr());
    log_debug(c"appended".as_ptr());
}

unsafe fn child_cloexec() {
    log_add_level();
    log_open(c"cloexec".as_ptr());

    let file = (*(&raw const LOG_FILE))
        .as_ref()
        .expect("the logfile should be open");
    let flags = FdFlag::from_bits_retain(
        fcntl(file.as_fd(), FcntlArg::F_GETFD).expect("failed to read the logfile fd flags"),
    );
    assert!(
        !flags.contains(FdFlag::FD_CLOEXEC),
        "fopen(\"a\") leaves FD_CLOEXEC clear, so the native owner must too",
    );
}

unsafe fn child_disabled() {
    log_open(c"disabled".as_ptr());
    assert!(
        (*(&raw const LOG_FILE)).is_none(),
        "log level 0 must not open a logfile",
    );
    log_debug(c"dropped".as_ptr());
}

unsafe fn child_failed_open() {
    let name = c"failed-open";
    fs::create_dir(log_file_path(name.as_ptr())).expect("failed to block the logfile path");

    log_add_level();
    log_open(name.as_ptr());
    assert!(
        (*(&raw const LOG_FILE)).is_none(),
        "a failed open must leave no owner",
    );
    log_debug(c"dropped".as_ptr());
}

unsafe fn child_raw_bytes() {
    let name = CString::new(b"raw-caf\xe9".as_slice()).unwrap();
    log_add_level();
    log_open(name.as_ptr());
    log_debug(
        c"raw %s tail".as_ptr(),
        CString::new(b"\xff".as_slice()).unwrap().as_ptr(),
    );
}

unsafe fn child_fatal() {
    log_add_level();
    log_open(c"fatal".as_ptr());
    *__errno_location() = ENOENT;
    fatal(c"boom".as_ptr());
}

// -- Child observation ----------------------------------------------------

unsafe fn log_descriptor() -> i32 {
    (*(&raw const LOG_FILE))
        .as_ref()
        .expect("the logfile should be open")
        .as_raw_fd()
}

/// Every descriptor this process still holds on `path`, read back from
/// `/proc/self/fd` so a leaked duplicate would show up as an extra entry.
fn open_descriptors_for(path: &Path) -> Vec<i32> {
    let Ok(target) = path.canonicalize() else {
        return Vec::new();
    };
    let mut descriptors: Vec<i32> = fs::read_dir("/proc/self/fd")
        .expect("failed to inspect the process descriptor table")
        .filter_map(|entry| {
            let entry = entry.expect("failed to inspect a process descriptor");
            let number = entry.file_name().to_str()?.parse().ok()?;
            (fs::read_link(entry.path()).ok()? == target).then_some(number)
        })
        .collect();
    descriptors.sort_unstable();
    descriptors
}

// -- Parent side ----------------------------------------------------------

struct Scenario {
    name: &'static str,
    run_root: PathBuf,
    output: Output,
}

impl Scenario {
    fn run(name: &'static str) -> Self {
        let run_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("_ref/tmp")
            .join(format!("log-ownership-{name}-{}", std::process::id()));
        fs::remove_dir_all(&run_root).ok();
        fs::create_dir_all(&run_root).expect("failed to create the scenario directory");

        let executable = std::env::current_exe().expect("missing current unit-test executable");
        let output = Command::new("/usr/bin/timeout")
            .args(["--signal=TERM", "--kill-after=1s", "5s"])
            .arg(executable)
            .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
            .env(CHILD_ENV, name)
            .env("LC_ALL", "C")
            .current_dir(&run_root)
            .output()
            .expect("failed to launch the scenario child");

        Self {
            name,
            run_root,
            output,
        }
    }

    fn assert_success(&self) {
        assert_eq!(
            self.output.status.code(),
            Some(0),
            "scenario {} did not finish normally{}",
            self.name,
            self.diagnostics(),
        );
    }

    fn diagnostics(&self) -> String {
        format!(
            ": {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{}",
            self.output.status,
            String::from_utf8_lossy(&self.output.stdout),
            String::from_utf8_lossy(&self.output.stderr),
            String::from_utf8_lossy(&self.log_bytes()),
        )
    }

    fn log_files(&self) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = fs::read_dir(&self.run_root)
            .expect("failed to inspect the scenario directory")
            .map(|entry| entry.expect("failed to inspect a scenario artifact").path())
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.as_bytes().starts_with(LOG_PREFIX))
            })
            .collect();
        files.sort();
        files
    }

    fn log_file_name(&self) -> Vec<u8> {
        let path = self.log_file();
        path.file_name()
            .expect("the scenario logfile has no name")
            .as_bytes()
            .to_vec()
    }

    fn log_file(&self) -> PathBuf {
        let files = self.log_files();
        assert_eq!(
            files.len(),
            1,
            "scenario {} left {} logfiles",
            self.name,
            files.len(),
        );
        files.into_iter().next().unwrap()
    }

    fn log_bytes(&self) -> Vec<u8> {
        match self.log_files().first() {
            Some(path) => fs::read(path).expect("failed to read the scenario logfile"),
            None => Vec::new(),
        }
    }

    /// The records without their timestamps, which vary per run. The `append`
    /// scenario's seed line is not a record and is checked separately.
    fn log_messages(&self) -> Vec<Vec<u8>> {
        let log = self.log_bytes();
        log.split(|&byte| byte == b'\n')
            .filter(|line| !line.is_empty() && line != b"seed line")
            .map(|line| split_record(line).1.to_vec())
            .collect()
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.run_root).ok();
    }
}

fn split_record(record: &[u8]) -> (&[u8], &[u8]) {
    let line = record.split(|&byte| byte == b'\n').next().unwrap_or(record);
    let space = line
        .iter()
        .position(|&byte| byte == b' ')
        .expect("a record carries no timestamp");
    (&line[..space], &line[space + 1..])
}

/// `<seconds>.<6 digits>`, as the C `"%lld.%06d"` produced.
fn assert_timestamp_shape(timestamp: &[u8]) {
    let rendered = String::from_utf8_lossy(timestamp);
    let (seconds, microseconds) = rendered
        .split_once('.')
        .unwrap_or_else(|| panic!("timestamp {rendered} has no fractional part"));
    assert!(
        !seconds.is_empty() && seconds.bytes().all(|byte| byte.is_ascii_digit()),
        "timestamp {rendered} has no whole seconds",
    );
    assert!(
        microseconds.len() == 6 && microseconds.bytes().all(|byte| byte.is_ascii_digit()),
        "timestamp {rendered} is not zero-padded to six digits",
    );
}

fn errno_text(errno: ::core::ffi::c_int) -> String {
    unsafe {
        CStr::from_ptr(strerror(errno))
            .to_str()
            .expect("strerror text should be ASCII under LC_ALL=C")
            .to_owned()
    }
}
