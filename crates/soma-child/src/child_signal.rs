use std::io;

use rustix::process::{Pid, Signal, kill_process, kill_process_group};

/// A signal a parent sends to a child it started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildSignal {
    /// `SIGTERM`: ask the child to exit.
    Terminate,
    /// `SIGCONT`: resume a stopped child.
    Continue,
}

impl ChildSignal {
    fn signal(self) -> Signal {
        match self {
            Self::Terminate => Signal::TERM,
            Self::Continue => Signal::CONT,
        }
    }
}

/// Sends `signal` to the child `pid`.
///
/// # Errors
/// `kill()` failures, including a child that no longer exists.
pub fn signal_child(pid: u32, signal: ChildSignal) -> io::Result<()> {
    kill_process(raw_pid(pid)?, signal.signal()).map_err(io::Error::from)
}

/// Sends `signal` to the process group led by the child `pid`.
///
/// # Errors
/// `killpg()` failures, including a group that no longer exists.
pub fn signal_child_group(pid: u32, signal: ChildSignal) -> io::Result<()> {
    kill_process_group(raw_pid(pid)?, signal.signal()).map_err(io::Error::from)
}

/// Rejects 0 and values beyond `pid_t`, which `kill()` would read as "every process" or a group.
fn raw_pid(pid: u32) -> io::Result<Pid> {
    i32::try_from(pid)
        .ok()
        .and_then(Pid::from_raw)
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;
    use crate::wait_status::WaitStatus;

    #[test]
    fn zero_and_out_of_range_pids_are_rejected_before_kill() {
        for pid in [0, u32::MAX] {
            let error = signal_child(pid, ChildSignal::Terminate).expect_err("invalid pid was signalled");
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "pid={pid}");
        }
    }

    #[test]
    fn terminate_kills_the_child() {
        use std::os::unix::process::ExitStatusExt;

        let mut child = Command::new("/bin/sh")
            .args(["-c", "sleep 30"])
            .stdin(Stdio::null())
            .spawn()
            .expect("spawn sleeper");
        signal_child(child.id(), ChildSignal::Terminate).expect("signal sleeper");
        let status = child
            .wait()
            .expect("wait sleeper");
        let status = WaitStatus::from_raw(status.into_raw());
        assert!(status.has_ended());
        assert_eq!(status.raw() & 0x7f, Signal::TERM.as_raw());
    }
}
