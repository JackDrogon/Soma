use core::cell::RefCell;
use core::ffi::{CStr, c_char};
use core::fmt;
use std::collections::TryReserveError;
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use nix::errno::Errno;
use nix::fcntl::{FcntlArg, FdFlag, fcntl};

use crate::platform::bytes::try_build_bytes;
use crate::platform::compat::vis::strvisx_into;
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::timeval;
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB};
use crate::platform::libc_bindings::{gettimeofday, strerror};

struct LoggerState {
    file: Option<File>,
    level: i32,
}

static LOGGER: Mutex<LoggerState> = Mutex::new(LoggerState {
    file: None,
    level: 0,
});

fn lock_logger() -> MutexGuard<'static, LoggerState> {
    LOGGER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

pub fn log_add_level() {
    lock_logger().level += 1;
}

pub fn log_get_level() -> i32 {
    lock_logger().level
}

pub fn log_open(name: &[u8]) {
    if log_get_level() == 0 {
        return;
    }
    log_close();
    // Failing to open the debug log stays silent: diagnostics must never
    // become the reason a session cannot start.
    if let Ok(file) = log_file_open(&log_file_path(name)) {
        let old_file = lock_logger()
            .file
            .replace(file);
        drop(old_file);
    }
}

/// `tmux-<name>-<pid>.log`, built over the caller's raw bytes because a
/// diagnostic name arrives as a C string and is not required to be UTF-8.
///
/// A refused allocation is the old `xasprintf` failure. `log_open` has already
/// closed the logfile, so `fatal` exits 1 and its own line may be absent.
fn log_file_path(name: &[u8]) -> PathBuf {
    let path = try_build_bytes(|message| {
        message.bytes(b"tmux-");
        message.bytes(name);
        write!(message, "-{}.log", std::process::id());
    })
    .unwrap_or_else(|_| crate::fatal!(Errno::ENOMEM, "xvasprintf"));
    PathBuf::from(OsString::from_vec(path))
}

/// Reproduces `fopen(path, "a")`: append to an existing file, else create it
/// with mode 0666 before umask. `OpenOptions` always adds `O_CLOEXEC`, which
/// `fopen` does not, so clear the flag again to keep the descriptor a forked
/// child observes identical to the C base.
fn log_file_open(path: &Path) -> std::io::Result<File> {
    let file = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o666)
        .open(path)?;
    fcntl(file.as_fd(), FcntlArg::F_SETFD(FdFlag::empty()))?;
    Ok(file)
}
pub fn log_toggle(name: &[u8]) {
    if log_get_level() == 0 {
        lock_logger().level = 1;
        log_open(name);
        crate::log_debug!("log opened");
    } else {
        crate::log_debug!("log closed");
        lock_logger().level = 0;
        log_close();
    };
}

pub fn log_close() {
    // Dropping the owner closes the descriptor exactly once; every record was
    // already written whole, so there is no buffered tail to flush.
    let file = lock_logger()
        .file
        .take();
    drop(file);
}
/// Flags the log has always escaped messages with.
const LOG_VIS_FLAGS: i32 = VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL;

/// Whether a logfile is open. Log macros test this before formatting anything.
#[inline]
pub(crate) fn log_enabled() -> bool {
    lock_logger()
        .file
        .is_some()
}

/// Raw bytes for a log argument, the old `%s` of a C string.
///
/// Inside a log message the bytes reach the escape step unchanged, so
/// non-UTF-8 input is escaped octally exactly as C did. Formatted anywhere
/// else it falls back to a lossy rendering.
pub(crate) struct LogBytes<'a>(pub(crate) &'a [u8]);

impl<'a> LogBytes<'a> {
    /// Borrows raw bytes for one log argument without requiring UTF-8.
    #[inline]
    pub(crate) const fn new(value: &'a [u8]) -> Self {
        Self(value)
    }

    /// A C string argument; null prints as `(null)`, as glibc's `%s` did (a
    /// client's name is null until it identifies).
    ///
    /// # Safety
    /// `value` must be null or point at a NUL-terminated string that outlives the log call.
    #[inline]
    pub(crate) unsafe fn c_str(value: *const c_char) -> Self {
        if value.is_null() {
            return Self::new(b"(null)");
        }
        // SAFETY: guaranteed by the caller.
        Self::new(unsafe { CStr::from_ptr(value) }.to_bytes())
    }
}

thread_local! {
    /// Message being formatted by [`log_write`] on this thread, if any. Both
    /// the formatter output and [`LogBytes`] append here, which keeps their
    /// order while letting raw bytes bypass `fmt`'s UTF-8-only channel.
    static LOG_MESSAGE: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

impl fmt::Display for LogBytes<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let captured = LOG_MESSAGE.with_borrow_mut(|message| match message {
            Some(message) => {
                message.extend_from_slice(self.0);
                true
            }
            None => false,
        });
        if captured {
            Ok(())
        } else {
            fmt::Display::fmt(bstr::BStr::new(self.0), f)
        }
    }
}

/// Collects formatter output into the thread's current log message.
struct LogMessageSink;

impl fmt::Write for LogMessageSink {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        LOG_MESSAGE.with_borrow_mut(|message| {
            if let Some(message) = message {
                message.extend_from_slice(text.as_bytes());
            }
        });
        Ok(())
    }
}

/// Formats one message through [`LogBytes`]-aware capture and writes it.
///
/// Called by the log macros after [`log_enabled`]; kept out of line so the
/// disabled path stays small.
#[cold]
#[inline(never)]
pub(crate) fn log_write(prefix: &[u8], args: fmt::Arguments<'_>) {
    let reentered = LOG_MESSAGE.with_borrow_mut(|message| {
        if message.is_some() {
            return true;
        }
        *message = Some(Vec::new());
        false
    });
    if reentered {
        // A Display impl logged while a message was being formatted; C could
        // not do this, and interleaving would corrupt the outer message.
        return;
    }
    let _ = fmt::write(&mut LogMessageSink, args);
    let message = LOG_MESSAGE
        .with_borrow_mut(Option::take)
        .unwrap_or_default();
    log_write_bytes(prefix, &message);
}

/// Escapes `message` and appends one timestamped record to the logfile.
fn log_write_bytes(prefix: &[u8], message: &[u8]) {
    if !log_enabled() {
        return;
    }
    let mut tv = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    // SAFETY: `tv` is a valid out-parameter and the timezone argument is null.
    unsafe { gettimeofday(&raw mut tv, NULL) };
    let Ok(record) = log_record(&tv, prefix, message) else {
        return;
    };
    // The record is one complete buffer, so a prefix is not split from its
    // body on purpose. write_all may still issue more than one syscall and is
    // not atomic; a short or failed write stays best effort, as fprintf was.
    if let Some(file) = lock_logger()
        .file
        .as_mut()
    {
        let _ = file.write_all(&record);
    }
}

/// `"%lld.%06d %s%s\n"` with the message vis-escaped. A refused allocation
/// abandons the whole record; nothing partial is returned for the sink to write.
fn log_record(tv: &timeval, prefix: &[u8], message: &[u8]) -> Result<Vec<u8>, TryReserveError> {
    // Escaping is bounded by 4 bytes per input byte; reserve it up front so a
    // refused allocation abandons the record instead of aborting.
    let mut escaped = Vec::new();
    escaped.try_reserve(message.len() * 4)?;
    strvisx_into(&mut escaped, message, LOG_VIS_FLAGS);
    try_build_bytes(|record| {
        write!(record, "{}.{:06} ", tv.tv_sec, tv.tv_usec);
        record.bytes(prefix);
        record.bytes(&escaped);
        record.bytes(b"\n");
    })
}

/// Logs a debug message; arguments use `format!` syntax, raw bytes go through
/// [`LogBytes`]. Nothing is formatted while the log is closed.
///
/// Exported at the crate root as `crate::log_debug!`.
#[macro_export]
macro_rules! log_debug {
    ($($arg:tt)*) => {
        if $crate::app::log::log_enabled() {
            $crate::app::log::log_write(b"", ::core::format_args!($($arg)*));
        }
    };
}
const FATALX_PREFIX: &[u8] = b"fatal: ";

/// `"fatal: %s: "` with the glibc text for `error`. C used a 256-byte buffer;
/// the glibc messages all fit.
fn fatal_prefix(error: Errno) -> Vec<u8> {
    // SAFETY: `strerror` returns a NUL-terminated string valid until the next
    // call on this thread.
    let reason = unsafe { CStr::from_ptr(strerror(error as i32)) };
    let mut prefix = FATALX_PREFIX.to_vec();
    prefix.extend_from_slice(reason.to_bytes());
    prefix.extend_from_slice(b": ");
    prefix
}

/// Ends the process like C `exit(1)`, running `atexit` handlers.
#[cold]
fn exit_fatal() -> ! {
    std::process::exit(1)
}

/// Logs `"fatal: <error text>: <message>"` and exits 1; see [`fatal!`].
#[cold]
#[inline(never)]
pub(crate) fn fatal_write(error: Errno, args: fmt::Arguments<'_>) -> ! {
    let prefix = fatal_prefix(error);
    log_write(&prefix, args);
    exit_fatal()
}

/// Logs `"fatal: <message>"` and exits 1; see [`fatalx!`].
#[cold]
#[inline(never)]
pub(crate) fn fatalx_write(args: fmt::Arguments<'_>) -> ! {
    log_write(FATALX_PREFIX, args);
    exit_fatal()
}

/// Logs a fatal error with the text of `error` (a `nix::errno::Errno`) and
/// exits 1: `crate::fatal!(error, "fmt", args...)`. The error is passed
/// explicitly rather than read from `errno` here; a caller that failed in libc
/// takes `Errno::last()` right at that call. See [`log_debug!`] for why the
/// macro lives at the crate root.
#[macro_export]
macro_rules! fatal {
    ($error:expr, $($arg:tt)*) => {
        $crate::app::log::fatal_write($error, ::core::format_args!($($arg)*))
    };
}

/// Logs a fatal error and exits 1 (`crate::fatalx!`).
#[macro_export]
macro_rules! fatalx {
    ($($arg:tt)*) => {
        $crate::app::log::fatalx_write(::core::format_args!($($arg)*))
    };
}

#[cfg(test)]
mod tests {
    //! The logger is process-global, so most cases re-run this test binary as a
    //! child in a private directory under `_ref/tmp` and inspect what it wrote.

    use crate::app::log::{LOGGER, LogBytes, log_enabled, log_get_level};

    #[test]
    fn byte_argument_borrows_all_input_bytes() {
        for value in [&b""[..], b"caf\xe9", b"head\0tail"] {
            assert_eq!(LogBytes::new(value).0, value);
        }
    }

    #[test]
    fn old_null_c_string_entry_keeps_its_placeholder() {
        assert_eq!(unsafe { LogBytes::c_str(core::ptr::null()) }.0, b"(null)");
    }

    #[test]
    fn a_poisoned_mutex_does_not_panic_the_logger() {
        let panic = std::panic::catch_unwind(|| {
            let _logger = LOGGER
                .lock()
                .expect("the logger should start unpoisoned");
            panic!("poison the logger");
        });
        assert!(panic.is_err());
        let _ = log_get_level();
        let _ = log_enabled();
    }

    /// Allocation failure of the logfile path and record builders.
    ///
    /// The path is the old `xasprintf`: the logfile is already closed, and the
    /// failure has to `fatal` with exit 1. A refused record build returns without
    /// writing any of that message, and the next message still lands. Each case
    /// refuses exactly one reservation of the size the builder asks for under the
    /// shared allocation interposer.
    mod allocation {
        use std::ffi::CString;
        use std::path::Path;
        use std::process::Output;

        use crate::app::log::*;
        use crate::platform::alloc_failure_harness::{
            arm_interposer, child_log, compile_interposer, new_run_root, run_child,
        };

        /// Name bytes between `tmux-` and `-<pid>.log`. The builder grows the
        /// `tmux-` prefix to exactly `5 + PATH_NAME_LEN` once that exceeds 16; the
        /// name stays inside `NAME_MAX` with a 7-digit pid.
        const PATH_NAME_LEN: usize = 230;
        const PATH_GROWTH: usize = 5 + PATH_NAME_LEN;

        /// Message body. Escaping reserves `4 * len`. The record growth is the
        /// 18-byte `"%lld.%06d "` prefix (10-digit seconds) plus the body, which is
        /// a different size.
        const MESSAGE_LEN: usize = 181;
        const RECORD_PREFIX_LEN: usize = 18;
        const RECORD_GROWTH: usize = RECORD_PREFIX_LEN + MESSAGE_LEN;

        const _: () = assert!(PATH_GROWTH > 16);
        const _: () = assert!(PATH_GROWTH != 5 && PATH_GROWTH != 8);
        const _: () = assert!(MESSAGE_LEN <= 200);
        const _: () = assert!(RECORD_GROWTH != 4 * MESSAGE_LEN);

        const PATH_ENV: &str = "SOMA_LOG_ALLOC_PATH_CHILD";
        const RECORD_ENV: &str = "SOMA_LOG_ALLOC_RECORD_CHILD";
        const PATH_CHILD: &str = "app::log::tests::allocation::path_allocation_child";
        const RECORD_CHILD: &str = "app::log::tests::allocation::record_allocation_child";
        const PROCEEDED: &str = "proceeded";
        const RECORD_LOG_PREFIX: &str = "tmux-record-alloc-";
        const NEXT_MESSAGE: &str = "next-record-ok";

        #[test]
        fn path_growth_failure_exits_one_not_abort() {
            let run_root = fresh_root("log-path");
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, PATH_ENV, PATH_CHILD, PATH_GROWTH, Some(&preload));

            assert_eq!(
                output
                    .status
                    .code(),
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
                !run_root
                    .join(PROCEEDED)
                    .exists(),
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

            let output = run_child(&run_root, RECORD_ENV, RECORD_CHILD, RECORD_GROWTH, Some(&preload));
            let log = child_log(&run_root, RECORD_LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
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
                run_root
                    .join(PROCEEDED)
                    .is_file(),
                "record growth did not reach the following message{}",
                diagnostics(&output, &run_root),
            );
            let lines = record_lines(&log);
            assert_eq!(lines.len(), 1, "a refused record left a partial or extra line:\n{log}",);
            assert_complete_record(lines[0], NEXT_MESSAGE);
            assert!(!log.contains(&"x".repeat(MESSAGE_LEN)), "a refused record still wrote the message:\n{log}",);

            std::fs::remove_dir_all(&run_root).expect("failed to clean record allocation directory");
        }

        /// Same children and payloads with nothing refused, so the failures
        /// above are the injection.
        #[test]
        fn path_and_record_proceed_without_injection() {
            let path_root = fresh_root("log-path-proceeds");
            let path = run_child(&path_root, PATH_ENV, PATH_CHILD, PATH_GROWTH, None);
            assert_eq!(
                path.status
                    .code(),
                Some(0),
                "path control did not finish normally{}",
                diagnostics(&path, &path_root),
            );
            assert!(
                path_root
                    .join(PROCEEDED)
                    .is_file(),
                "path control never returned from log_open{}",
                diagnostics(&path, &path_root),
            );
            let created = long_log(&path_root).unwrap_or_else(|| {
                panic!("path control did not create the logfile{}", diagnostics(&path, &path_root),)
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
                record
                    .status
                    .code(),
                Some(0),
                "record control did not finish normally{}",
                diagnostics(&record, &record_root),
            );
            let lines = record_lines(&log);
            assert_eq!(lines.len(), 2, "record control did not write both lines:\n{log}");
            assert_ten_digit_seconds(lines[0]);
            assert!(
                lines[0].ends_with(&"x".repeat(MESSAGE_LEN)),
                "record control changed the message body:\n{log}",
            );
            assert_complete_record(lines[1], NEXT_MESSAGE);
            std::fs::remove_dir_all(&record_root).expect("failed to clean record control directory");
        }

        #[test]
        fn path_allocation_child() {
            if std::env::var_os(PATH_ENV).is_none() {
                return;
            }
            let name = CString::new(vec![b'n'; PATH_NAME_LEN]).unwrap();
            log_add_level();
            log_open(b"path-seed");
            crate::log_debug!("seed-open");
            arm_interposer();
            log_open(name.as_bytes());
            crate::log_debug!("path-opened");
            std::fs::write(PROCEEDED, b"1").expect("failed to record path allocation progress");
        }

        #[test]
        fn record_allocation_child() {
            if std::env::var_os(RECORD_ENV).is_none() {
                return;
            }
            let payload = vec![b'x'; MESSAGE_LEN];
            log_add_level();
            log_open(b"record-alloc");
            arm_interposer();
            crate::log_debug!("{}", LogBytes(&payload));
            crate::log_debug!("next-record-ok");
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
                .map(|entry| {
                    entry
                        .expect("failed to inspect a path artifact")
                        .path()
                })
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
                .map(|entry| {
                    entry
                        .expect("failed to inspect a path artifact")
                        .path()
                })
                .find(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with(&prefix))
                })
        }

        fn record_lines(log: &str) -> Vec<&str> {
            log.lines()
                .filter(|line| !line.is_empty())
                .collect()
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
            assert_eq!(seconds.len(), 10, "record growth size assumes a 10-digit second, got {timestamp}",);
        }

        fn assert_timestamp_shape(timestamp: &str) {
            let (seconds, microseconds) = timestamp
                .split_once('.')
                .unwrap_or_else(|| panic!("timestamp is not seconds.microseconds: {timestamp:?}"));
            assert!(
                !seconds.is_empty()
                    && seconds
                        .bytes()
                        .all(|byte| byte.is_ascii_digit()),
                "timestamp has no seconds: {timestamp:?}",
            );
            assert!(
                microseconds.len() == 6
                    && microseconds
                        .bytes()
                        .all(|byte| byte.is_ascii_digit()),
                "timestamp has no six-digit microseconds: {timestamp:?}",
            );
        }
    }

    /// Ownership of the logfile (who opens it, how it is written, when its
    /// descriptor goes away) and the output of the native macro entries.
    mod ownership {
        use std::ffi::CStr;
        use std::fs;
        use std::os::fd::AsRawFd;
        use std::os::unix::ffi::OsStrExt;
        use std::path::{Path, PathBuf};
        use std::process::{Command, Output};
        use std::ptr;

        use nix::errno::Errno;
        use nix::fcntl::{FcntlArg, FdFlag, fcntl};

        use crate::app::log::*;
        use crate::platform::libc_bindings::{ENOENT, strerror};

        const CHILD_ENV: &str = "SOMA_LOG_OWNERSHIP_CHILD";
        const CHILD_TEST: &str = "app::log::tests::ownership::scenario_child";
        const LOG_PREFIX: &[u8] = b"tmux-";

        // -- Cases --------------------------------------------------------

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
                !pid.is_empty()
                    && pid
                        .iter()
                        .all(u8::is_ascii_digit),
                "logfile name carries no pid: {}",
                String::from_utf8_lossy(&name),
            );

            let log = run.log_bytes();
            let (timestamp, message) = split_record(&log);
            assert_timestamp_shape(timestamp);
            assert_eq!(
                message,
                // VIS_OCTAL|VIS_CSTYLE renders the non-UTF-8 bytes octally.
                b"raw \\377 tail".as_slice(),
                "escaping changed: {}",
                String::from_utf8_lossy(message),
            );
        }

        #[test]
        fn fatal_reports_the_errno_prefix_and_exits_one() {
            let run = Scenario::run("fatal");
            assert_eq!(
                run.output
                    .status
                    .code(),
                Some(1),
                "fatal did not exit 1{}",
                run.diagnostics(),
            );

            let mut expected = b"fatal: ".to_vec();
            expected.extend_from_slice(errno_text(ENOENT).as_bytes());
            expected.extend_from_slice(b": boom");
            assert_eq!(run.log_messages(), vec![expected]);
        }

        #[test]
        fn log_macro_keeps_raw_argument_bytes_for_escaping() {
            let run = Scenario::run("macro-raw-bytes");
            run.assert_success();
            // Raw bytes reach vis unchanged.
            assert_eq!(run.log_messages(), vec![b"raw \\377 tail 42\\tx".to_vec()]);
        }

        #[test]
        fn log_macro_formats_nothing_while_the_log_is_closed() {
            Scenario::run("macro-disabled").assert_success();
        }

        #[test]
        fn fatal_macros_log_their_prefix_and_exit_one() {
            let fatal = Scenario::run("macro-fatal");
            assert_eq!(
                fatal
                    .output
                    .status
                    .code(),
                Some(1),
                "{}",
                fatal.diagnostics()
            );
            let mut expected = b"fatal: ".to_vec();
            expected.extend_from_slice(errno_text(ENOENT).as_bytes());
            expected.extend_from_slice(b": boom 7");
            assert_eq!(fatal.log_messages(), vec![expected]);

            let fatalx = Scenario::run("macro-fatalx");
            assert_eq!(
                fatalx
                    .output
                    .status
                    .code(),
                Some(1),
                "{}",
                fatalx.diagnostics()
            );
            assert_eq!(fatalx.log_messages(), vec![b"fatal: bad \\377".to_vec()]);
        }

        // -- Child side ---------------------------------------------------

        #[test]
        fn scenario_child() {
            let Some(scenario) = std::env::var_os(CHILD_ENV) else {
                return;
            };
            match scenario
                .as_os_str()
                .as_bytes()
            {
                b"reopen" => child_reopen(),
                b"append" => child_append(),
                b"cloexec" => child_cloexec(),
                b"disabled" => child_disabled(),
                b"failed-open" => child_failed_open(),
                b"raw-bytes" => child_raw_bytes(),
                b"fatal" => child_fatal(),
                b"macro-raw-bytes" => child_macro_raw_bytes(),
                b"macro-disabled" => child_macro_disabled(),
                b"macro-fatal" => child_macro_fatal(),
                b"macro-fatalx" => child_macro_fatalx(),
                other => panic!("unknown scenario {}", String::from_utf8_lossy(other)),
            }
        }

        fn child_reopen() {
            let name = b"reopen";
            let path = log_file_path(name);

            log_add_level();
            log_open(name);
            assert_eq!(
                open_descriptors_for(&path),
                vec![log_descriptor()],
                "the first open should leave exactly one descriptor on the logfile",
            );
            crate::log_debug!("before reopen");

            log_open(name);
            assert_eq!(
                open_descriptors_for(&path),
                vec![log_descriptor()],
                "reopening should have closed the previous descriptor",
            );
            crate::log_debug!("after reopen");

            log_close();
            assert!(!log_enabled(), "closing should drop the owner");
            assert_eq!(
                open_descriptors_for(&path),
                Vec::<i32>::new(),
                "closing should have released the descriptor",
            );

            // A second close must stay a no-op rather than a double release.
            log_close();
        }

        fn child_append() {
            let name = b"append";
            fs::write(log_file_path(name), b"seed line\n").expect("failed to seed the logfile");

            log_add_level();
            log_open(name);
            crate::log_debug!("appended");
        }

        fn child_cloexec() {
            log_add_level();
            log_open(b"cloexec");

            let logger = lock_logger();
            let file = logger
                .file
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

        fn child_disabled() {
            log_open(b"disabled");
            assert!(!log_enabled(), "log level 0 must not open a logfile");
            crate::log_debug!("dropped");
        }

        fn child_failed_open() {
            let name = b"failed-open";
            fs::create_dir(log_file_path(name)).expect("failed to block the logfile path");

            log_add_level();
            log_open(name);
            assert!(!log_enabled(), "a failed open must leave no owner");
            crate::log_debug!("dropped");
        }

        fn child_raw_bytes() {
            log_add_level();
            log_open(b"raw-caf\xe9");
            crate::log_debug!("raw {} tail", LogBytes(b"\xff"));
        }

        fn child_fatal() {
            log_add_level();
            log_open(b"fatal");
            crate::fatal!(Errno::ENOENT, "boom");
        }

        fn child_macro_raw_bytes() {
            log_add_level();
            log_open(b"macro");
            crate::log_debug!("raw {} tail {}\t{}", LogBytes::new(b"\xff"), 42, LogBytes::new(b"x"));
        }

        fn child_macro_disabled() {
            struct Panics;
            impl fmt::Display for Panics {
                fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
                    panic!("a closed log must not format its arguments");
                }
            }
            crate::log_debug!("{}", Panics);
            // Outside a log message the wrapper falls back to a lossy rendering.
            assert_eq!(LogBytes::new(b"a\xffb").to_string(), "a\u{fffd}b");
            // A null C string prints like glibc's `%s`: an unidentified client has no name yet.
            assert_eq!(unsafe { LogBytes::c_str(ptr::null()) }.to_string(), "(null)");
        }

        fn child_macro_fatal() {
            log_add_level();
            log_open(b"macro-fatal");
            crate::fatal!(Errno::ENOENT, "boom {}", 7);
        }

        fn child_macro_fatalx() {
            log_add_level();
            log_open(b"macro-fatalx");
            crate::fatalx!("bad {}", LogBytes::new(b"\xff"));
        }

        // -- Child observation --------------------------------------------

        fn log_descriptor() -> i32 {
            let logger = lock_logger();
            logger
                .file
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
                    let number = entry
                        .file_name()
                        .to_str()?
                        .parse()
                        .ok()?;
                    (fs::read_link(entry.path()).ok()? == target).then_some(number)
                })
                .collect();
            descriptors.sort_unstable();
            descriptors
        }

        // -- Parent side --------------------------------------------------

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
                    self.output
                        .status
                        .code(),
                    Some(0),
                    "scenario {} did not finish normally{}",
                    self.name,
                    self.diagnostics(),
                );
            }

            fn diagnostics(&self) -> String {
                format!(
                    ": {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{}",
                    self.output
                        .status,
                    String::from_utf8_lossy(
                        &self
                            .output
                            .stdout
                    ),
                    String::from_utf8_lossy(
                        &self
                            .output
                            .stderr
                    ),
                    String::from_utf8_lossy(&self.log_bytes()),
                )
            }

            fn log_files(&self) -> Vec<PathBuf> {
                let mut files: Vec<PathBuf> = fs::read_dir(&self.run_root)
                    .expect("failed to inspect the scenario directory")
                    .map(|entry| {
                        entry
                            .expect("failed to inspect a scenario artifact")
                            .path()
                    })
                    .filter(|path| {
                        path.file_name()
                            .is_some_and(|name| {
                                name.as_bytes()
                                    .starts_with(LOG_PREFIX)
                            })
                    })
                    .collect();
                files.sort();
                files
            }

            fn log_file_name(&self) -> Vec<u8> {
                let files = self.log_files();
                assert_eq!(files.len(), 1, "scenario {} left {} logfiles", self.name, files.len(),);
                files[0]
                    .file_name()
                    .expect("the scenario logfile has no name")
                    .as_bytes()
                    .to_vec()
            }

            fn log_bytes(&self) -> Vec<u8> {
                match self
                    .log_files()
                    .first()
                {
                    Some(path) => fs::read(path).expect("failed to read the scenario logfile"),
                    None => Vec::new(),
                }
            }

            /// The records without their timestamps, which vary per run. The
            /// `append` scenario's seed line is not a record.
            fn log_messages(&self) -> Vec<Vec<u8>> {
                let log = self.log_bytes();
                log.split(|&byte| byte == b'\n')
                    .filter(|line| !line.is_empty() && line != b"seed line")
                    .map(|line| {
                        split_record(line)
                            .1
                            .to_vec()
                    })
                    .collect()
            }
        }

        impl Drop for Scenario {
            fn drop(&mut self) {
                fs::remove_dir_all(&self.run_root).ok();
            }
        }

        fn split_record(record: &[u8]) -> (&[u8], &[u8]) {
            let line = record
                .split(|&byte| byte == b'\n')
                .next()
                .unwrap_or(record);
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
                !seconds.is_empty()
                    && seconds
                        .bytes()
                        .all(|byte| byte.is_ascii_digit()),
                "timestamp {rendered} has no whole seconds",
            );
            assert!(
                microseconds.len() == 6
                    && microseconds
                        .bytes()
                        .all(|byte| byte.is_ascii_digit()),
                "timestamp {rendered} is not zero-padded to six digits",
            );
        }

        fn errno_text(errno: i32) -> String {
            // SAFETY: `strerror` returns a static C string for this thread.
            unsafe { CStr::from_ptr(strerror(errno)) }
                .to_str()
                .expect("strerror text should be ASCII under LC_ALL=C")
                .to_owned()
        }
    }
}
