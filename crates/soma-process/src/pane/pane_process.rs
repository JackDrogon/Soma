use bstr::{BStr, BString};
use rustix::process::Pid;
use soma_kernel::queue_item::QueueItemId;

use super::editor_file::EditorFile;

/// Process identity and exit/shell state retained alongside pane storage across respawn and detach.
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
    /// Command queue item waiting for this pane's exit.
    wait_item: Option<QueueItemId>,
    /// Temporary file retained until editor delivery or final storage reclamation.
    editor: Option<Box<EditorFile>>,
    /// Child attached to the pane's pipe endpoint.
    pipe_pid: Option<Pid>,
    /// Most recent OSC 133 prompt timestamp.
    last_prompt_time: i64,
    /// OSC 133 command start timestamp.
    cmd_start_time: i64,
    /// OSC 133 command end timestamp, zero while running.
    cmd_end_time: i64,
    /// OSC 133 command result, absent while running or before the first production command.
    command_status: Option<u8>,
    command_running: bool,
}

impl Default for PaneProcess {
    fn default() -> Self {
        Self {
            argv: Vec::new(),
            shell: None,
            cwd: None,
            pid: None,
            tty: BString::default(),
            status: 0,
            dead_time: None,
            wait_item: None,
            editor: None,
            pipe_pid: None,
            last_prompt_time: 0,
            cmd_start_time: 0,
            cmd_end_time: 0,
            command_status: Some(0),
            command_running: false,
        }
    }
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

    /// Queue item awaiting pane exit, if any; observation does not resume it.
    pub fn wait_item(&self) -> Option<QueueItemId> {
        self.wait_item
    }

    /// Clears and transfers the exit waiter so the caller can resume it exactly once.
    pub fn take_wait_item(&mut self) -> Option<QueueItemId> {
        self.wait_item
            .take()
    }

    /// Replaces the exit waiter identity; queue execution remains the caller's responsibility.
    pub fn set_wait_item(&mut self, item: Option<QueueItemId>) {
        self.wait_item = item;
    }

    /// Whether an editor temporary-file owner still awaits delivery or final reclamation.
    pub fn editor_pending(&self) -> bool {
        self.editor
            .is_some()
    }

    /// Transfers the editor owner once for delivery and unlink outside the companion borrow.
    pub fn take_editor(&mut self) -> Option<Box<EditorFile>> {
        self.editor
            .take()
    }

    /// Installs file ownership, returning any replaced owner for cleanup outside the store borrow.
    pub fn install_editor(&mut self, editor: Box<EditorFile>) -> Option<Box<EditorFile>> {
        self.editor
            .replace(editor)
    }

    /// Identity of the pipe-pane child, absent when no child is recorded.
    pub fn pipe_pid(&self) -> Option<Pid> {
        self.pipe_pid
    }

    /// Records or clears the pipe child identity without sending signals or reaping it.
    pub fn set_pipe_pid(&mut self, pid: Option<Pid>) {
        self.pipe_pid = pid;
    }

    /// Unix seconds of the most recent OSC 133 prompt; zero before the first prompt.
    pub fn last_prompt_time(&self) -> i64 {
        self.last_prompt_time
    }

    /// OSC 133 `A`: a shell prompt was shown.
    pub fn mark_prompt(&mut self, now: i64) {
        self.last_prompt_time = now;
    }

    /// OSC 133 command-start Unix seconds; zero before a start has been recorded.
    pub fn command_start_time(&self) -> i64 {
        self.cmd_start_time
    }

    /// Whether OSC 133 has started a command without a subsequent completion mark.
    pub fn command_running(&self) -> bool {
        self.command_running
    }

    /// OSC 133 `C`: starts a command and forgets the previous end time and status.
    pub fn start_command(&mut self, now: i64) {
        self.cmd_start_time = now;
        self.cmd_end_time = 0;
        self.command_running = true;
        self.command_status = None;
    }

    /// OSC 133 `D`: completes the command before its notice and output-end mark.
    pub fn finish_command(&mut self, now: i64, status: u8) {
        self.cmd_end_time = now;
        self.command_running = false;
        self.command_status = Some(status);
    }

    /// OSC 133 command-end Unix seconds; zero while running or before the first completed command.
    pub fn command_end_time(&self) -> i64 {
        self.cmd_end_time
    }

    /// OSC 133 result byte; `None` while running, with the empty pane initially reporting zero.
    pub fn command_status(&self) -> Option<u8> {
        self.command_status
    }

    /// Stores an OSC 133 result byte or clears it while a command is running.
    pub fn set_command_status(&mut self, status: Option<u8>) {
        self.command_status = status;
    }
}

#[cfg(test)]
mod tests {
    use super::{EditorFile, PaneProcess, QueueItemId};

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

    /// Empty-pane defaults and one-shot wait ownership remain independent of model flags.
    #[test]
    fn process_state_keeps_empty_pane_defaults_and_transfers_wait_once() {
        use std::num;
        let mut process = PaneProcess::default();
        assert_eq!(process.pid(), None);
        assert_eq!(process.exit_status(), 0);
        assert_eq!(process.dead_time(), None);
        assert_eq!(process.wait_item(), None);
        assert_eq!(process.pipe_pid(), None);
        assert_eq!(process.last_prompt_time(), 0);
        assert_eq!(process.command_start_time(), 0);
        assert_eq!(process.command_end_time(), 0);
        assert_eq!(process.command_status(), Some(0));
        assert!(!process.command_running());
        let wait = QueueItemId::from_raw(num::NonZeroU64::new(7).unwrap());
        process.set_wait_item(Some(wait));
        assert_eq!(process.take_wait_item(), Some(wait));
        assert_eq!(process.take_wait_item(), None);
    }

    /// Editor ownership transfers once, retaining the existing Box and process identity.
    #[test]
    fn editor_file_transfers_once_without_reallocating() {
        use std::ptr;
        let mut process = PaneProcess::default();
        assert!(!process.editor_pending());
        let file = Box::new(EditorFile::new(None, Some(42)));
        let owner = ptr::from_ref(file.as_ref());
        assert!(
            process
                .install_editor(file)
                .is_none()
        );
        assert!(process.editor_pending());
        let file = process
            .take_editor()
            .unwrap();
        assert_eq!(ptr::from_ref(file.as_ref()), owner);
        assert_eq!(file.pid(), Some(42));
        assert!(!process.editor_pending());
        assert!(
            process
                .take_editor()
                .is_none()
        );
    }
}
