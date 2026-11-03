use std::fs;
use std::os::fd::BorrowedFd;
use std::os::unix::ffi::OsStrExt;
use std::time::Duration;

use bstr::BString;
use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use rustix::time::{ClockId, DynamicClockId, clock_gettime_dynamic};

// Keep the fixed Linux baseline's path-byte limit when reading process directories.
const PATH_MAX: usize = 4096;

/// Reads a process's cwd link as owned bytes, capped at the fixed Linux path limit.
/// Implements the readlink steps of `osdep_get_cwd()`; unreadable or empty links return `None`.
fn process_cwd(pid: u32) -> Option<BString> {
    let path = fs::read_link(format!("/proc/{pid}/cwd")).ok()?;
    let bytes = path
        .as_os_str()
        .as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let length = bytes
        .len()
        .min(PATH_MAX);
    Some(BString::from(&bytes[..length]))
}

/// Returns the foreground process's `argv[0]` bytes; Linux does not need the tty name.
/// Port of `osdep_get_name()`; absent process groups, failed reads and empty names return `None`.
pub fn osdep_get_name(pgrp: Option<u32>, _tty: &[u8]) -> Option<BString> {
    let pgrp = pgrp?;
    let mut name = fs::read(format!("/proc/{pgrp}/cmdline")).ok()?;
    if let Some(end) = name
        .iter()
        .position(|byte| *byte == 0)
    {
        name.truncate(end);
    }
    if name.is_empty() {
        return None;
    }
    Some(BString::from(name))
}

/// Returns the foreground process group's current directory as owned bytes.
/// Port of `osdep_get_cwd()`; tries the terminal session leader if the group cwd cannot be read.
/// The session leader is queried only after the foreground group's cwd lookup fails.
pub fn osdep_get_cwd(pgrp: Option<u32>, session_leader: impl FnOnce() -> Option<u32>) -> Option<BString> {
    let pgrp = pgrp?;

    if let Some(cwd) = process_cwd(pgrp) {
        return Some(cwd);
    }

    process_cwd(session_leader()?)
}

/// Changes only nonblocking status, retaining tmux's best-effort handling of fcntl failures.
/// Port of `setblocking()`; borrows the descriptor without taking ownership or changing inheritance.
pub fn set_blocking(fd: BorrowedFd<'_>, blocking: bool) {
    let Ok(mut mode) = fcntl_getfl(fd) else { return };
    mode.set(OFlags::NONBLOCK, !blocking);
    let _ = fcntl_setfl(fd, mode);
}

/// Port of `get_timer()`: samples milliseconds from the monotonic clock, falling back to realtime.
/// Returns zero if both clock reads fail; a successful clock before its epoch is an invariant failure.
pub fn get_timer() -> u64 {
    let ts = match clock_gettime_dynamic(DynamicClockId::Known(ClockId::Monotonic)) {
        Ok(ts) => ts,
        Err(_) => match clock_gettime_dynamic(DynamicClockId::Known(ClockId::Realtime)) {
            Ok(ts) => ts,
            Err(_) => return 0,
        },
    };
    let elapsed = Duration::try_from(ts).expect("timer clock is before its epoch");
    elapsed.as_millis() as u64
}

#[cfg(test)]
mod tests {
    use std::os::fd::OwnedFd;
    use std::os::unix::ffi::OsStrExt;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::pty::open_pty;

    mod descriptor_flags {
        use std::os::fd::AsFd;

        use rustix::fs::{OFlags, fcntl_getfl};
        use rustix::io::fcntl_getfd;

        use super::super::set_blocking;

        /// Given a pipe, when blocking is toggled repeatedly, then other status and descriptor flags survive.
        #[test]
        fn blocking_changes_only_nonblocking_status() {
            use rustix::pipe;
            // Given
            let (reader, _writer) = pipe::pipe().unwrap();
            let original = fcntl_getfl(&reader).unwrap();
            let descriptor_flags = fcntl_getfd(&reader).unwrap();
            // When / Then
            for blocking in [false, false, true, true] {
                set_blocking(reader.as_fd(), blocking);
                let actual = fcntl_getfl(&reader).unwrap();
                assert_eq!(actual & !OFlags::NONBLOCK, original, "unrelated status flags");
                assert_eq!(!actual.contains(OFlags::NONBLOCK), blocking, "blocking mode");
                assert_eq!(fcntl_getfd(&reader).unwrap(), descriptor_flags, "inheritance flags");
            }
        }
    }

    mod clock {
        use std::time::Duration;

        use super::super::get_timer;

        /// Given Linux's monotonic clock, when the timer is sampled, then it reports milliseconds of that clock.
        #[test]
        fn timer_uses_monotonic_milliseconds() {
            use rustix::time;
            use rustix::time::ClockId;
            // Given
            let before = time::clock_gettime(ClockId::Monotonic);
            // When
            let sampled = get_timer();
            let after = time::clock_gettime(ClockId::Monotonic);
            // Then
            let lower = Duration::try_from(before)
                .unwrap()
                .as_millis() as u64;
            let upper = Duration::try_from(after)
                .unwrap()
                .as_millis() as u64;
            assert!((lower..=upper).contains(&sampled), "timer {sampled} outside {lower}..={upper}");
        }
    }

    mod foreground_process {
        use std::{ffi, fs, thread};

        use super::*;

        /// A real controlling PTY with a foreground cat process and a byte-preserving argv[0].
        struct Foreground {
            _master: OwnedFd,
            child: Child,
        }

        impl Foreground {
            fn cat(name: &[u8]) -> Self {
                let pty = open_pty(None, None).expect("foreground PTY");
                let (master, slave) = pty.into_parts();
                let child = Command::new("/usr/bin/setsid")
                    .args(["--ctty", "/bin/bash", "-c", "exec -a \"$1\" /bin/cat -u", "bash"])
                    .arg(ffi::OsStr::from_bytes(name))
                    .current_dir("/")
                    .stdin(Stdio::from(
                        slave
                            .try_clone()
                            .expect("child stdin"),
                    ))
                    .stdout(Stdio::from(
                        slave
                            .try_clone()
                            .expect("child stdout"),
                    ))
                    .stderr(Stdio::from(slave))
                    .spawn()
                    .expect("foreground child");
                let foreground = Self {
                    _master: master,
                    child,
                };
                // The process name changes during exec before the new argv is available to /proc readers.
                let path = format!(
                    "/proc/{}/cmdline",
                    foreground
                        .child
                        .id()
                );
                let expected = [name, b"\0-u\0"].concat();
                let deadline = Instant::now() + Duration::from_secs(5);
                while fs::read(&path)
                    .ok()
                    .as_deref()
                    != Some(expected.as_slice())
                {
                    assert!(Instant::now() < deadline, "foreground child did not exec cat");
                    thread::yield_now();
                }
                foreground
            }
        }

        impl Drop for Foreground {
            fn drop(&mut self) {
                let _ = self
                    .child
                    .kill();
                let _ = self
                    .child
                    .wait();
            }
        }

        /// Given non-UTF-8 argv[0] and later arguments, when probed, then only argv[0] is returned unchanged.
        #[test]
        fn name_stops_at_nul_and_preserves_bytes() {
            // Given
            let foreground = Foreground::cat(b"foreground-\xff");
            // When
            let name = osdep_get_name(
                Some(
                    foreground
                        .child
                        .id(),
                ),
                b"unused tty",
            );
            // Then
            assert_eq!(name, Some(BString::from(b"foreground-\xff")));
        }

        /// Given an empty argv[0], when probed, then later command-line arguments do not become the name.
        #[test]
        fn empty_name_returns_none() {
            // Given
            let foreground = Foreground::cat(b"");
            // When / Then
            assert_eq!(
                osdep_get_name(
                    Some(
                        foreground
                            .child
                            .id()
                    ),
                    b""
                ),
                None
            );
        }

        /// Given a foreground process in /, when its cwd is probed, then the process group's cwd is returned.
        #[test]
        fn cwd_comes_from_foreground_process() {
            // Given
            let foreground = Foreground::cat(b"foreground cwd");
            // When / Then
            assert_eq!(
                osdep_get_cwd(
                    Some(
                        foreground
                            .child
                            .id()
                    ),
                    || panic!("foreground cwd needs no session lookup")
                ),
                Some(BString::from("/"))
            );
        }

        /// Missing and unknown process groups have no name or cwd.
        #[test]
        fn absent_and_unknown_processes_have_no_process() {
            for group in [None, Some(u32::MAX)] {
                assert_eq!(osdep_get_name(group, b""), None);
                assert_eq!(osdep_get_cwd(group, || None), None);
            }
        }

        /// A missing group must not invoke tcgetsid; an unreadable group cwd must do so lazily.
        #[test]
        fn session_leader_is_only_queried_for_an_unreadable_group_cwd() {
            assert_eq!(osdep_get_cwd(None, || panic!("no foreground group")), None);

            let foreground = Foreground::cat(b"session cwd");
            let cwd = osdep_get_cwd(Some(u32::MAX), || {
                Some(
                    foreground
                        .child
                        .id(),
                )
            });

            assert_eq!(cwd, Some(BString::from("/")));
        }
    }
}
