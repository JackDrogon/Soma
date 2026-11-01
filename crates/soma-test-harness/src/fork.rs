use std::time::{Duration, Instant};
use std::{io, thread};

use nix::libc;
use nix::sys::signal::{SigSet, SigmaskHow, sigprocmask};
use rustix::io as rustix_io;
use rustix::process::{self, Pid, Signal, WaitOptions};

/// Maximum time to wait for a forked child to exit, stop or be reaped during cleanup.
pub const CHILD_DEADLINE: Duration = Duration::from_secs(2);

/// Owns a forked child, killing and reaping it on drop unless already reaped.
pub struct OwnedChild {
    pid: Pid,
    reaped: bool,
}

#[derive(Clone, Copy)]
enum WaitTarget {
    Exited,
    Stopped,
}

impl OwnedChild {
    /// Takes ownership of an unreaped child with the given process ID.
    pub fn new(pid: i32) -> Self {
        Self {
            pid: Pid::from_raw(pid).expect("an owned child has a positive pid"),
            reaped: false,
        }
    }

    /// Returns the owned child's process ID.
    pub fn pid(&self) -> i32 {
        self.pid
            .as_raw_pid()
    }

    /// Fails if the child has exited instead of remaining alive for its parent's release.
    pub fn assert_running(&mut self) {
        match process::waitpid(Some(self.pid), WaitOptions::NOHANG) {
            Ok(None) => {}
            Ok(Some((_, status))) => {
                self.reaped = true;
                panic!("child {} exited before parent release: {status:?}", self.pid);
            }
            Err(error) => panic!("waitpid({}, WNOHANG) failed: {error}", self.pid),
        }
    }

    /// Reaps the child within `CHILD_DEADLINE`, failing the test otherwise; returns the raw wait status.
    pub fn wait_exited(&mut self) -> i32 {
        self.wait_for(WaitTarget::Exited)
    }

    /// Waits for the child to stop within `CHILD_DEADLINE`, failing if it exits first.
    pub fn wait_stopped(&mut self) {
        self.wait_for(WaitTarget::Stopped);
    }

    fn wait_for(&mut self, target: WaitTarget) -> i32 {
        let deadline = Instant::now() + CHILD_DEADLINE;
        let options = WaitOptions::NOHANG
            | match target {
                WaitTarget::Exited => WaitOptions::empty(),
                WaitTarget::Stopped => WaitOptions::UNTRACED,
            };

        loop {
            let Some((_, status)) = process::waitpid(Some(self.pid), options).expect("child waitpid failed")
            else {
                assert!(Instant::now() < deadline, "child {} exceeded {CHILD_DEADLINE:?}", self.pid);
                thread::sleep(Duration::from_millis(5));
                continue;
            };
            if matches!(target, WaitTarget::Stopped) && status.stopped() {
                return status.as_raw();
            }
            self.reaped = true;
            assert!(
                matches!(target, WaitTarget::Exited),
                "child {} exited before stopping: {status:?}",
                self.pid
            );
            assert!(status.exited() || status.signaled(), "unexpected child status: {status:?}");
            return status.as_raw();
        }
    }
}

impl Drop for OwnedChild {
    fn drop(&mut self) {
        if self.reaped {
            return;
        }

        let deadline = Instant::now() + CHILD_DEADLINE;
        let pid = self.pid;
        let mut kill_sent = false;
        loop {
            match process::waitpid(Some(pid), WaitOptions::NOHANG).map_err(io::Error::from) {
                Ok(Some((_, status))) if status.exited() || status.signaled() => {
                    self.reaped = true;
                    return;
                }
                Err(error) if error.raw_os_error() == Some(rustix_io::Errno::CHILD.raw_os_error()) => {
                    self.reaped = true;
                    return;
                }
                Err(error) => {
                    eprintln!("[wp3 pipe] cleanup waitpid({pid}) failed: {error}");
                    return;
                }
                Ok(None) if Instant::now() < deadline => {
                    if !kill_sent {
                        if let Err(error) = process::kill_process(pid, Signal::KILL) {
                            eprintln!("[wp3 pipe] cleanup kill({pid}) failed: {error}");
                        }
                        kill_sent = true;
                    }
                    thread::sleep(Duration::from_millis(5));
                }
                Ok(None) => {
                    eprintln!("[wp3 pipe] cleanup could not reap child {pid} within {CHILD_DEADLINE:?}");
                    return;
                }
                Ok(status) => {
                    eprintln!("[wp3 pipe] cleanup waitpid({pid}) returned {status:?}");
                    return;
                }
            }
        }
    }
}

/// Blocks signals around a fork and restores the previous mask explicitly or on drop.
pub struct SignalMaskGuard {
    previous: SigSet,
    active: bool,
}

impl SignalMaskGuard {
    /// Blocks every blockable signal on this thread, retaining its previous mask.
    pub fn block_all() -> Self {
        let mut previous = SigSet::empty();
        sigprocmask(SigmaskHow::SIG_BLOCK, Some(&SigSet::all()), Some(&mut previous))
            .expect("failed to block signals");
        Self {
            previous,
            active: true,
        }
    }

    /// Returns the signal mask that was active before this guard blocked signals.
    pub fn previous(&self) -> SigSet {
        self.previous
    }

    /// Restores the previous signal mask once, failing the test if restoration fails.
    pub fn restore(&mut self) {
        if !self.active {
            return;
        }
        sigprocmask(SigmaskHow::SIG_SETMASK, Some(&self.previous), None).expect("failed to restore signal mask");
        self.active = false;
    }
}

impl Drop for SignalMaskGuard {
    fn drop(&mut self) {
        if self.active
            && let Err(error) = sigprocmask(SigmaskHow::SIG_SETMASK, Some(&self.previous), None)
        {
            eprintln!("[wp3 pipe] failed to restore signal mask during cleanup: {error}");
        }
    }
}

/// Ends a forked child at once: no atexit handlers, stdio flush or Rust destructors.
#[allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]
pub fn _exit(status: i32) -> ! {
    // SAFETY: `_exit` has no preconditions and is async-signal-safe, so it is sound
    // in any process state, including a child between fork and exec.
    unsafe { libc::_exit(status) }
}
