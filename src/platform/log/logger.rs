use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use jiff::Timestamp;
use rustix::io::{FdFlags, fcntl_setfd};

use super::{LogBytes, LogMessage};
use crate::kernel::error::bytes::build_bytes;
use crate::text::vis::{VisFlags, strvisx_into};

/// Mutex-protected process logger owning at most one append-mode file and its verbosity level.
/// File replacement and closure update the separate enabled flag while this state is locked.
struct LoggerState {
    file: Option<File>,
    level: i32,
}

static LOGGER: Mutex<LoggerState> = Mutex::new(LoggerState {
    file: None,
    level: 0,
});

/// Mirrors `LOGGER.file.is_some()`, written only while the lock is held. Every
/// log macro asks whether the log is open, often several times per parsed
/// command, so the closed-log answer must not cost a lock; `log_write` still
/// checks the file under the lock, so a stale answer only formats a message.
static LOG_FILE_OPEN: AtomicBool = AtomicBool::new(false);

/// Borrows the process logger exclusively, recovering poisoned state rather than failing diagnostics.
fn lock_logger() -> MutexGuard<'static, LoggerState> {
    LOGGER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Port of `log_add_level()`: increments process verbosity without opening a file.
pub fn log_add_level() {
    lock_logger().level += 1;
}

/// Port of `log_get_level()`: current process verbosity; zero disables opening logs, not an existing file.
pub fn log_get_level() -> i32 {
    lock_logger().level
}

/// Port of `log_open()`: replaces the log with an append file in the current directory when enabled.
/// Open or fd-flag failures stay silent after closing the previous file; success clears close-on-exec.
pub fn log_open(name: &[u8]) {
    if log_get_level() == 0 {
        return;
    }
    install_facade_logger();
    super::log_close();
    // Failing to open the debug log stays silent: diagnostics must never
    // become the reason a session cannot start.
    let file = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o666)
        .open(log_file_path(name))
        .and_then(|file| {
            // Match fopen("a"): a forked child must not see O_CLOEXEC added by OpenOptions.
            fcntl_setfd(&file, FdFlags::empty())?;
            Ok(file)
        });
    if let Ok(file) = file {
        let old_file = {
            let mut logger = lock_logger();
            LOG_FILE_OPEN.store(true, Ordering::Relaxed);
            logger
                .file
                .replace(file)
        };
        drop(old_file);
    }
}

/// Carries `log` facade records (the standalone crates, which cannot reach these macros) into this logger, writing
/// exactly what `log_debug!` writes for the same text: same escaping, same record, same lock, so the order holds.
struct FacadeLogger;

static FACADE_LOGGER: FacadeLogger = FacadeLogger;

impl log::Log for FacadeLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Debug && log_enabled()
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let message = LogMessage::default();
        message.format(*record.args());
        log_write(b"", &message.into_bytes());
    }

    fn flush(&self) {}
}

/// The facade takes one logger per process; a later open finds it already installed, which is the only way
/// installation fails here.
fn install_facade_logger() {
    if log::set_logger(&FACADE_LOGGER).is_ok() {
        log::set_max_level(log::LevelFilter::Debug);
    }
}

/// `tmux-<name>-<pid>.log`, built over the caller's raw bytes because a
/// diagnostic name arrives as a C string and is not required to be UTF-8.
fn log_file_path(name: &[u8]) -> PathBuf {
    let path = build_bytes(|message| {
        message.bytes(b"tmux-");
        message.bytes(name);
        write!(message, "-{}.log", std::process::id());
    });
    PathBuf::from(OsString::from_vec(path))
}

/// Port of `log_toggle()`: enables level one and opens a file, or logs closure before disabling it.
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

/// Port of `log_close()`: disables formatting and releases the file owner without changing verbosity.
/// Records are unbuffered here, so there is no retained tail to flush; repeated calls are harmless.
pub fn log_close() {
    // Dropping the owner closes the descriptor exactly once; every record was
    // already written whole, so there is no buffered tail to flush.
    let file = {
        let mut logger = lock_logger();
        LOG_FILE_OPEN.store(false, Ordering::Relaxed);
        logger
            .file
            .take()
    };
    drop(file);
}
/// Flags the log has always escaped messages with.
const LOG_VIS_FLAGS: VisFlags = VisFlags::from_bits_retain(
    VisFlags::OCTAL.bits() | VisFlags::CSTYLE.bits() | VisFlags::TAB.bits() | VisFlags::NL.bits(),
);

/// Whether a logfile is open. Log macros test this before formatting anything.
#[inline]
pub fn log_enabled() -> bool {
    LOG_FILE_OPEN.load(Ordering::Relaxed)
}

/// Escapes `message` and appends one timestamped record to the logfile.
#[cold]
pub fn log_write(prefix: &[u8], message: &[u8]) {
    if !log_enabled() {
        return;
    }
    let now = Timestamp::now();
    let record = log_record(now, prefix, message);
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

/// Logs indexed raw-byte command words with a prefix without UTF-8 conversion, as `cmd_log_argv()` in `cmd.c`.
pub fn log_argv_bytes<'a>(words: impl IntoIterator<Item = &'a [u8]>, prefix: &str) {
    for (index, word) in words
        .into_iter()
        .enumerate()
    {
        crate::log_debug!("{}: argv[{}]={}", LogBytes::new(prefix.as_bytes()), index, LogBytes::new(word));
    }
}

/// `"%lld.%06d %s%s\n"` with the message vis-escaped.
fn log_record(time: Timestamp, prefix: &[u8], message: &[u8]) -> Vec<u8> {
    // Escaping is bounded by four bytes per input byte.
    let mut escaped = Vec::with_capacity(message.len() * 4);
    strvisx_into(&mut escaped, message, LOG_VIS_FLAGS);
    build_bytes(|record| {
        write!(record, "{}.{:06} ", time.as_second(), time.subsec_microsecond());
        record.bytes(prefix);
        record.bytes(&escaped);
        record.bytes(b"\n");
    })
}

/// Logs a debug message; arguments use `format!` syntax, raw bytes go through
/// `LogBytes`. Nothing is formatted while the log is closed.
///
/// Exported at the crate root as `crate::log_debug!`.
#[macro_export]
macro_rules! log_debug {
    ($($arg:tt)*) => {
        if $crate::platform::log::log_enabled() {
            $crate::platform::log::log_write(b"", &$crate::log_message!($($arg)*));
        }
    };
}

const FATALX_PREFIX: &[u8] = b"fatal: ";

/// `"fatal: %s: "` with the C library's text for `error`.
fn fatal_prefix(error: impl Into<std::io::Error>) -> Vec<u8> {
    build_bytes(|prefix| {
        prefix.bytes(FATALX_PREFIX);
        prefix.os_error(&error.into());
        prefix.bytes(b": ");
    })
}

/// Ends the process like C `exit(1)`, running `atexit` handlers.
#[cold]
fn exit_fatal() -> ! {
    std::process::exit(1)
}

/// Logs `"fatal: <error text>: <message>"` and exits 1; see [`fatal!`](crate::fatal).
#[cold]
#[inline(never)]
pub fn fatal_write(error: impl Into<std::io::Error>, message: &[u8]) -> ! {
    let prefix = fatal_prefix(error);
    log_write(&prefix, message);
    exit_fatal()
}

/// Logs `"fatal: <message>"` and exits 1; see [`fatalx!`](crate::fatalx).
#[cold]
#[inline(never)]
pub fn fatalx_write(message: &[u8]) -> ! {
    log_write(FATALX_PREFIX, message);
    exit_fatal()
}

/// Logs a fatal error with the text of `error` (anything that converts into an
/// `io::Error`) and exits 1: `crate::fatal!(error, "fmt", args...)`. The error
/// is passed explicitly rather than read from `errno` here; a caller that failed
/// in a raw libc call takes `io::Error::last_os_error()` right at that call. See
/// [`log_debug!`] for why the macro lives at the crate root.
#[macro_export]
macro_rules! fatal {
    ($error:expr, $($arg:tt)*) => {
        $crate::platform::log::fatal_write($error, &$crate::log_message!($($arg)*))
    };
}

/// Logs a fatal error and exits 1 (`crate::fatalx!`).
#[macro_export]
macro_rules! fatalx {
    ($($arg:tt)*) => {
        $crate::platform::log::fatalx_write(&$crate::log_message!($($arg)*))
    };
}

#[cfg(test)]
mod tests {
    //! The logger is process-global, so most cases re-run this test binary as a
    //! child in a private directory under `_ref/tmp` and inspect what it wrote.

    use super::{LOGGER, log_enabled, log_get_level};

    mod record_bytes {
        use super::super::*;

        /// Given raw control bytes, when a record is assembled, then the prefix, timestamp and escapes stay exact.
        #[test]
        fn records_keep_prefix_timestamp_and_escaped_bytes() {
            // Given
            let time = Timestamp::from_microsecond(1_234_567).unwrap();

            // When
            let record = log_record(time, b"prefix: ", b"a\0\n\xff");

            // Then
            assert_eq!(record, b"1.234567 prefix: a\\0\\n\\377\n");
        }
    }

    mod error_messages {
        use super::super::*;
        use std::io;

        /// Given libc errors, when a fatal prefix is built, then its wording and separators remain exact.
        #[test]
        fn fatal_prefix_keeps_libc_wording() {
            // Given
            let cases: [(io::Error, &[u8]); 3] = [
                (io::Error::from(rustix::io::Errno::LOOP), b"fatal: Too many levels of symbolic links: "),
                (io::Error::from(rustix::io::Errno::NOENT), b"fatal: No such file or directory: "),
                (io::Error::other("boundary failure"), b"fatal: boundary failure: "),
            ];
            for (error, expected) in cases {
                // When
                let prefix = fatal_prefix(error);
                // Then
                assert_eq!(prefix, expected);
            }
        }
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

    /// Ownership of the logfile (who opens it, how it is written, when its
    /// descriptor goes away) and the output of the native macro entries.
    mod ownership {
        use std::fs;
        use std::os::fd::AsRawFd;
        use std::os::unix::ffi::OsStrExt;
        use std::path::{Path, PathBuf};
        use std::process::{Command, Output};

        use rustix::io::{FdFlags, fcntl_getfd};
        use std::io;

        use super::super::{lock_logger, log_file_path};
        use crate::platform::log::{LogBytes, log_add_level, log_close, log_enabled, log_open};
        use std::fmt;

        const CHILD_ENV: &str = "SOMA_LOG_OWNERSHIP_CHILD";
        const CHILD_TEST: &str = "platform::log::logger::tests::ownership::scenario_child";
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

            assert_eq!(run.log_messages(), vec![b"fatal: No such file or directory: boom".to_vec()]);
        }

        #[test]
        fn log_macro_keeps_raw_argument_bytes_for_escaping() {
            let run = Scenario::run("macro-raw-bytes");
            run.assert_success();
            // Raw bytes reach vis unchanged.
            assert_eq!(run.log_messages(), vec![b"raw \\377 tail 42\\tx".to_vec()]);
        }

        /// Given repeated byte arguments and UTF-8 text, when formatted out of argument order,
        /// then every byte and the formatter's numeric padding reach the escape step in output order.
        #[test]
        fn reordered_arguments_keep_binary_bytes_and_formatting() {
            // Given / When
            let run = Scenario::run("macro-reordered");
            run.assert_success();
            // Then
            assert_eq!(run.log_messages(), vec![b"\\347\\225\\214 0007 \\377\\0|\\376\\t|\\377\\0".to_vec()]);
        }

        #[test]
        fn log_macro_formats_nothing_while_the_log_is_closed() {
            Scenario::run("macro-disabled").assert_success();
        }

        /// Given an open log, when both macros format the same text, then their escaped message bytes match.
        #[test]
        fn facade_records_match_the_log_macro() {
            let run = Scenario::run("facade-matches-macro");
            run.assert_success();
            let messages = run.log_messages();
            assert_eq!(messages.len(), 2);
            assert_eq!(messages[0], b"facade\\tvalue 0x2a");
            assert_eq!(messages[1], messages[0]);
        }

        /// Given an installed facade, when the log is closed, then later debug records append nothing.
        #[test]
        fn facade_writes_nothing_while_the_log_is_closed() {
            let run = Scenario::run("facade-closed");
            run.assert_success();
            assert_eq!(run.log_messages(), vec![b"before close".to_vec()]);
        }

        /// Given an open log, when trace and debug records are emitted, then only the debug record is written.
        #[test]
        fn facade_skips_trace_records() {
            let run = Scenario::run("facade-skips-trace");
            run.assert_success();
            assert_eq!(run.log_messages(), vec![b"debug record".to_vec()]);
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
            assert_eq!(fatal.log_messages(), vec![b"fatal: No such file or directory: boom 7".to_vec()]);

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
                b"macro-reordered" => child_macro_reordered(),
                b"macro-disabled" => child_macro_disabled(),
                b"facade-matches-macro" => child_facade_matches_macro(),
                b"facade-closed" => child_facade_closed(),
                b"facade-skips-trace" => child_facade_skips_trace(),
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
            let flags = fcntl_getfd(file).expect("failed to read the logfile fd flags");
            assert!(
                !flags.contains(FdFlags::CLOEXEC),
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
            crate::log_debug!("raw {} tail", LogBytes::new(b"\xff"));
        }

        fn child_fatal() {
            log_add_level();
            log_open(b"fatal");
            crate::fatal!(io::Error::from(rustix::io::Errno::NOENT), "boom");
        }

        fn child_macro_raw_bytes() {
            log_add_level();
            log_open(b"macro");
            crate::log_debug!("raw {} tail {}\t{}", LogBytes::new(b"\xff"), 42, LogBytes::new(b"x"));
        }

        fn child_macro_reordered() {
            log_add_level();
            log_open(b"reordered");
            crate::log_debug!("界 {2:04} {1}|{0}|{1}", LogBytes::new(b"\xfe\t"), LogBytes::new(b"\xff\0"), 7);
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
            assert_eq!(LogBytes::optional(None).to_string(), "(null)");
        }

        fn child_facade_matches_macro() {
            log_add_level();
            log_open(b"facade-matches-macro");
            crate::log_debug!("facade\tvalue {:#x}", 42_u32);
            log::debug!("facade\tvalue {:#x}", 42_u32);
        }

        fn child_facade_closed() {
            log_add_level();
            log_open(b"facade-closed");
            log::debug!("before close");
            log_close();
            log::debug!("after close");
        }

        fn child_facade_skips_trace() {
            log_add_level();
            log_open(b"facade-skips-trace");
            log::trace!("trace record");
            log::debug!("debug record");
        }

        fn child_macro_fatal() {
            log_add_level();
            log_open(b"macro-fatal");
            crate::fatal!(io::Error::from(rustix::io::Errno::NOENT), "boom {}", 7);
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
                let run_root = crate::test_support::repo_root()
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
    }
}
