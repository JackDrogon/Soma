use std::io;

use rustix::io::Errno;
use rustix::process::{Signal, WaitOptions, wait};

/// A child's state change as `waitpid()` reports it.
/// The raw value is kept because tmux shows it to users and hands it to job owners unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitStatus(i32);

impl WaitStatus {
    /// Wraps a raw `waitpid()` status.
    pub fn from_raw(raw: i32) -> Self {
        Self(raw)
    }

    /// The raw `waitpid()` status.
    pub fn raw(self) -> i32 {
        self.0
    }

    /// The signal that stopped the child, or `None` when it did not stop (C `WIFSTOPPED`, `WSTOPSIG`).
    pub fn stop_signal(self) -> Option<i32> {
        (self.0 & 0xff == 0x7f).then_some((self.0 & 0xff00) >> 8)
    }

    /// Whether the child stopped for terminal input or output, which tmux leaves stopped.
    pub fn is_terminal_stop(self) -> bool {
        self.stop_signal()
            .is_some_and(|signal| signal == Signal::TTIN.as_raw() || signal == Signal::TTOU.as_raw())
    }

    /// The exit code of a child that exited (C `WIFEXITED`, `WEXITSTATUS`).
    pub fn exit_code(self) -> Option<i32> {
        (self.0 & 0x7f == 0).then_some((self.0 & 0xff00) >> 8)
    }

    /// The signal that killed the child (C `WIFSIGNALED`, `WTERMSIG`).
    pub fn term_signal(self) -> Option<i32> {
        // C `WIFSIGNALED`: truncate to i8 so bit 7 of the 7-bit status becomes the sign.
        let signaled = ((self.0 & 0x7f) + 1) as i8 as i32 >> 1 > 0;
        signaled.then_some(self.0 & 0x7f)
    }

    /// Whether the child exited or was killed by a signal (C `WIFEXITED || WIFSIGNALED`).
    pub fn has_ended(self) -> bool {
        self.exit_code()
            .is_some()
            || self
                .term_signal()
                .is_some()
    }
}

/// Collects one child that exited or stopped, without blocking.
/// `None` means no child changed state, including when there are no children at all.
///
/// # Errors
/// Any `waitpid()` failure other than having no children.
pub fn reap_child() -> io::Result<Option<(u32, WaitStatus)>> {
    match wait(WaitOptions::NOHANG | WaitOptions::UNTRACED) {
        Ok(Some((pid, status))) => Ok(Some((
            pid.as_raw_nonzero()
                .get()
                .unsigned_abs(),
            WaitStatus(status.as_raw()),
        ))),
        Ok(None) | Err(Errno::CHILD) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Raw statuses built the way the kernel encodes them.
    fn exited(code: i32) -> WaitStatus {
        WaitStatus::from_raw(code << 8)
    }

    fn killed(signal: Signal) -> WaitStatus {
        WaitStatus::from_raw(signal.as_raw())
    }

    fn stopped(signal: Signal) -> WaitStatus {
        WaitStatus::from_raw((signal.as_raw() << 8) | 0x7f)
    }

    #[test]
    fn exit_and_kill_have_ended_and_did_not_stop() {
        for status in [exited(0), exited(7), killed(Signal::TERM), killed(Signal::KILL)] {
            assert!(status.has_ended(), "{status:?}");
            assert_eq!(status.stop_signal(), None, "{status:?}");
        }
    }

    #[test]
    fn exit_reports_only_its_code_and_kill_only_its_signal() {
        assert_eq!(exited(7).exit_code(), Some(7));
        assert_eq!(exited(7).term_signal(), None);
        assert_eq!(exited(255).exit_code(), Some(255));
        assert_eq!(killed(Signal::TERM).exit_code(), None);
        assert_eq!(killed(Signal::TERM).term_signal(), Some(Signal::TERM.as_raw()));
        // A core dump sets bit 7 without changing the signal.
        let dumped = WaitStatus::from_raw(Signal::SEGV.as_raw() | 0x80);
        assert_eq!(dumped.term_signal(), Some(Signal::SEGV.as_raw()));
    }

    #[test]
    fn stops_neither_exit_nor_die() {
        let status = stopped(Signal::STOP);
        assert_eq!(status.exit_code(), None);
        assert_eq!(status.term_signal(), None);
    }

    #[test]
    fn stops_report_their_signal_and_have_not_ended() {
        let status = stopped(Signal::STOP);
        assert_eq!(status.stop_signal(), Some(Signal::STOP.as_raw()));
        assert!(!status.has_ended());
        assert!(!status.is_terminal_stop());
    }

    #[test]
    fn terminal_input_and_output_stops_are_terminal_stops() {
        assert!(stopped(Signal::TTIN).is_terminal_stop());
        assert!(stopped(Signal::TTOU).is_terminal_stop());
        assert!(!exited(0).is_terminal_stop());
    }

    /// `WIFCONTINUED` (0xffff) is neither a stop nor an end.
    #[test]
    fn continued_is_neither_stopped_nor_ended() {
        let status = WaitStatus::from_raw(0xffff);
        assert_eq!(status.stop_signal(), None);
        assert!(!status.has_ended());
    }
}
