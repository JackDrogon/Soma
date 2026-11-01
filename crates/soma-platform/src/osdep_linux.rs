use std::os::fd::BorrowedFd;
use std::os::unix::ffi::OsStrExt;
use std::time::Duration;
use std::{fs, io};

use bstr::BString;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use rustix::io as rustix_io;
use rustix::termios::{Winsize, tcgetpgrp, tcgetsid, tcsetwinsize};
use rustix::time::{ClockId, DynamicClockId, clock_gettime_dynamic};
use soma_kernel::geometry::Size;

// Keep the fixed Linux baseline's path-byte limit when reading process directories.
const PATH_MAX: usize = 4096;

/// Reads a process's cwd link as owned bytes, capped at the fixed Linux path limit.
/// Implements the readlink steps of `osdep_get_cwd()`; unreadable or empty links return `None`.
fn process_cwd(pid: i32) -> Option<BString> {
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
/// Port of `osdep_get_name()`; absent/non-terminal fds, failed reads and empty names return `None`.
pub fn osdep_get_name(fd: Option<BorrowedFd<'_>>, _tty: &[u8]) -> Option<BString> {
    let pgrp = tcgetpgrp(fd?)
        .ok()?
        .as_raw_pid();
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
/// Absent/non-terminal fds or failure of both process probes return `None`.
pub fn osdep_get_cwd(fd: Option<BorrowedFd<'_>>) -> Option<BString> {
    let fd = fd?;
    let pgrp = tcgetpgrp(fd)
        .ok()?
        .as_raw_pid();
    if let Some(cwd) = process_cwd(pgrp) {
        return Some(cwd);
    }
    let sid = tcgetsid(fd)
        .ok()?
        .as_raw_pid();
    process_cwd(sid)
}

/// Applies the kernel's 16-bit size representation, including tmux's truncated pixel products.
/// Updates the borrowed terminal descriptor's window size and propagates the OS error on failure.
pub fn set_terminal_size(fd: BorrowedFd<'_>, size: Size, pixels: Size) -> io::Result<()> {
    let columns = size.width as u16;
    let rows = size.height as u16;
    let size = Winsize {
        ws_row: rows,
        ws_col: columns,
        ws_xpixel: (u64::from(pixels.width) * u64::from(columns)) as u16,
        ws_ypixel: (u64::from(pixels.height) * u64::from(rows)) as u16,
    };
    tcsetwinsize(fd, size).map_err(io::Error::from)
}

/// Whether the descriptor has unread input: pane destruction's check once the child has been reaped.
/// FIONREAD counts only what a tty's line discipline holds, and a PTY slave's writes reach the master's
/// from a kernel workqueue (`pty_write` only queues that push), so the output a child wrote just before
/// exiting can still be in flight; a pane destroyed then loses it. A zero-timeout poll first runs the
/// push to completion (`n_tty_poll` flushes before answering), after which FIONREAD counts everything.
/// The poll is for that side effect alone: if it fails, FIONREAD answers as it did without it.
/// Failed FIONREAD and EOF both mean no pending bytes, as in pane destruction's original predicate.
pub fn has_pending_data(fd: BorrowedFd<'_>) -> bool {
    let _ = poll(&mut [PollFd::new(&fd, PollFlags::IN)], Some(&Timespec::default()));
    rustix_io::ioctl_fionread(fd).is_ok_and(|bytes| bytes > 0)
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
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::fd::{AsFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::net::UnixStream;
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
            master: OwnedFd,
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
                    master,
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
                        .master
                        .as_fd(),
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
                            .master
                            .as_fd()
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
                osdep_get_cwd(Some(
                    foreground
                        .master
                        .as_fd()
                )),
                Some(BString::from("/"))
            );
        }

        /// Given no descriptor or a non-terminal, when probed, then both probes return None.
        #[test]
        fn absent_and_non_terminal_descriptors_have_no_process() {
            // Given
            let file = File::open("/dev/null").expect("non-terminal descriptor");
            // When / Then
            for fd in [None, Some(file.as_fd())] {
                assert_eq!(osdep_get_name(fd, b""), None);
                assert_eq!(osdep_get_cwd(fd), None);
            }
        }
    }

    mod terminal_dimensions {
        use super::*;

        /// Given cell and pixel sizes, when set, then zero and 16-bit truncation match the kernel representation.
        #[test]
        fn size_and_pixel_products_keep_their_16_bit_representation() {
            use rustix::termios;
            // Given
            let (master, slave) = open_pty(None, None)
                .expect("sizing PTY")
                .into_parts();
            let cases = [
                (
                    Size {
                        width: 120,
                        height: 40,
                    },
                    Size {
                        width: 9,
                        height: 18,
                    },
                    (120, 40, 1080, 720),
                ),
                (
                    Size::default(),
                    Size {
                        width: 9,
                        height: 18,
                    },
                    (0, 0, 0, 0),
                ),
                (
                    Size {
                        width: 65537,
                        height: 65538,
                    },
                    Size {
                        width: 65537,
                        height: 32769,
                    },
                    (1, 2, 1, 2),
                ),
            ];
            for (size, pixels, expected) in cases {
                // When
                set_terminal_size(master.as_fd(), size, pixels).expect("set PTY size");
                let actual = termios::tcgetwinsize(slave.as_fd()).expect("read PTY size");
                // Then
                assert_eq!(
                    (actual.ws_col, actual.ws_row, actual.ws_xpixel, actual.ws_ypixel),
                    expected,
                    "size={size:?}, pixels={pixels:?}"
                );
            }
        }

        /// Given a non-terminal descriptor, when resized, then ENOTTY is propagated.
        #[test]
        fn non_terminal_resize_keeps_the_os_error() {
            use rustix::io;
            // Given
            let file = File::open("/dev/null").expect("non-terminal descriptor");
            // When / Then
            let error = set_terminal_size(file.as_fd(), Size::default(), Size::default()).unwrap_err();
            assert_eq!(error.raw_os_error(), Some(io::Errno::NOTTY.raw_os_error()));
        }
    }

    mod pending_data {
        use super::*;

        /// Given a real stream, when bytes arrive, drain and reach EOF, then only unread bytes count as pending.
        #[test]
        fn unread_bytes_are_pending_but_empty_and_eof_are_not() {
            // Given
            let (mut reader, mut writer) = UnixStream::pair().expect("pending data stream");
            assert!(!has_pending_data(reader.as_fd()));
            // When
            writer
                .write_all(b"pending-\xff")
                .expect("write stream");
            // Then
            assert!(has_pending_data(reader.as_fd()));
            let mut bytes = [0; 9];
            reader
                .read_exact(&mut bytes)
                .expect("drain stream");
            assert_eq!(&bytes, b"pending-\xff");
            assert!(!has_pending_data(reader.as_fd()));
            drop(writer);
            assert!(!has_pending_data(reader.as_fd()));
        }

        /// Given bytes just written to a PTY slave, when the master is probed at once, then they are pending.
        #[test]
        fn pty_bytes_still_in_flight_are_pending() {
            // The kernel pushes slave writes to the master from a workqueue, so right after the write the
            // master's line discipline usually does not hold them yet (FIONREAD alone saw 0 in 1951 of 2000
            // such probes). This is the window between a pane's last output and the reaping of its child.
            for round in 0..20 {
                // Given
                let (master, slave) = open_pty(None, None)
                    .expect("pending data PTY")
                    .into_parts();
                let mut slave = File::from(slave);
                slave
                    .write_all(b"\x1b]11;gray\x07")
                    .expect("write PTY slave");
                // When / Then
                assert!(has_pending_data(master.as_fd()), "round {round}");
            }
        }

        /// Given an unsupported descriptor, when FIONREAD fails, then no data is reported.
        #[test]
        fn failed_probe_returns_false() {
            // Given
            let file = File::open("/dev/null").expect("unsupported descriptor");
            // When / Then
            assert!(!has_pending_data(file.as_fd()));
        }
    }
}
