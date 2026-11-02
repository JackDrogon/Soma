use bstr::{BStr, BString};

/// Process identity and exit/shell state retained alongside pane storage across respawn and detach.
#[derive(Default)]
pub struct PaneProcess {
    argv: Vec<BString>,
    shell: Option<BString>,
    cwd: Option<BString>,
    pid: Option<u32>,
    tty: BString,
    /// Raw child wait status, available before exit handlers run.
    status: i32,
    /// First remain-on-exit draw time, independent of child status arrival.
    dead_time: Option<i64>,
    /// Child attached to the pane's pipe endpoint.
    pipe_pid: Option<u32>,
}

impl PaneProcess {
    /// Spawn argument bytes retained across detach and exit; empty before command preparation.
    pub fn argv(&self) -> &[BString] {
        &self.argv
    }

    /// Selected shell bytes, absent until spawn chooses a shell.
    pub fn shell(&self) -> Option<&BStr> {
        self.shell
            .as_ref()
            .map(|shell| BStr::new(shell.as_slice()))
    }

    /// Requested spawn directory bytes, not a fresh query of the child's current directory.
    pub fn cwd(&self) -> Option<&BStr> {
        self.cwd
            .as_ref()
            .map(|cwd| BStr::new(cwd.as_slice()))
    }

    /// Spawn PID, absent before launch or after fork failure; not a child-liveness probe.
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Borrows the owned PTY device-name bytes recorded by spawn, empty before a name is installed.
    pub fn tty(&self) -> &BStr {
        BStr::new(
            self.tty
                .as_slice(),
        )
    }

    // Spawn commits process data in the order C's `spawn_pane` assigns it: command and cwd while
    // preparing, the shell once chosen, the pid right after fork (absent on failure), the tty name last.
    /// Takes the prepared command arguments before spawning, preserving their raw bytes.
    pub fn set_argv(&mut self, argv: Vec<BString>) {
        self.argv = argv;
    }

    /// Takes the directory chosen during spawn preparation; does not change the process cwd.
    pub fn set_cwd(&mut self, cwd: BString) {
        self.cwd = Some(cwd);
    }

    /// Retains the shell selected for this spawn attempt before fork.
    pub fn set_shell(&mut self, shell: BString) {
        self.shell = Some(shell);
    }

    /// Records fork's child PID or clears it on failure; does not take responsibility for reaping.
    pub fn set_pid(&mut self, pid: Option<u32>) {
        self.pid = pid;
    }

    /// Retains the PTY device-name bytes once spawn has obtained them.
    pub fn set_tty(&mut self, tty: BString) {
        self.tty = tty;
    }

    /// Raw wait status, initially zero; callers decode exit versus signal termination.
    pub fn exit_status(&self) -> i32 {
        self.status
    }

    /// Records raw wait status before exit handlers observe the pane.
    pub fn record_exit_status(&mut self, status: i32) {
        self.status = status;
    }

    /// Unix seconds of the remain-on-exit draw, absent until the pane is marked dead.
    pub fn dead_time(&self) -> Option<i64> {
        self.dead_time
    }

    /// Records the remain-on-exit draw time in Unix seconds without changing model flags.
    pub fn mark_dead(&mut self, now: i64) {
        self.dead_time = Some(now);
    }

    /// Identity of the pipe-pane child, absent when no child is recorded.
    pub fn pipe_pid(&self) -> Option<u32> {
        self.pipe_pid
    }

    /// Records or clears the pipe child identity without sending signals or reaping it.
    pub fn set_pipe_pid(&mut self, pid: Option<u32>) {
        self.pipe_pid = pid;
    }
}

#[cfg(test)]
mod tests {
    use super::PaneProcess;

    #[test]
    fn process_identity_can_be_recorded_and_cleared_without_changing_exit_status() {
        let mut process = PaneProcess::default();
        assert_eq!(process.pid(), None);
        process.record_exit_status(7 << 8);
        process.set_pid(Some(42));
        assert_eq!(process.pid(), Some(42));
        process.set_pid(None);
        assert_eq!(process.pid(), None);
        assert_eq!(process.exit_status(), 7 << 8);
    }

    /// An empty pane has no identity, exit status, dead time or pipe child.
    #[test]
    fn process_state_keeps_empty_pane_defaults() {
        let process = PaneProcess::default();
        assert_eq!(process.pid(), None);
        assert_eq!(process.exit_status(), 0);
        assert_eq!(process.dead_time(), None);
        assert_eq!(process.pipe_pid(), None);
    }
}
