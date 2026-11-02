//! A pane's OSC 133 shell-integration state (tmux's `last_prompt_time`, `cmd_start_time`, `cmd_end_time` and
//! `cmd_status` on `struct window_pane`), written only by the pane's input parser.

/// What the pane's shell last reported through OSC 133 prompt and command marks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShellMarks {
    last_prompt_time: i64,
    command_start_time: i64,
    command_end_time: i64,
    /// Absent while a command runs and before the first completed command, as tmux's `-1`.
    command_status: Option<u8>,
    command_running: bool,
}

impl ShellMarks {
    /// Unix seconds of the most recent OSC 133 prompt; zero before the first prompt.
    pub fn last_prompt_time(&self) -> i64 {
        self.last_prompt_time
    }

    /// OSC 133 command-start Unix seconds; zero before a start has been recorded.
    pub fn command_start_time(&self) -> i64 {
        self.command_start_time
    }

    /// OSC 133 command-end Unix seconds; zero while running or before the first completed command.
    pub fn command_end_time(&self) -> i64 {
        self.command_end_time
    }

    /// OSC 133 result byte; `None` while running or before the first completed command.
    pub fn command_status(&self) -> Option<u8> {
        self.command_status
    }

    /// Whether OSC 133 has started a command without a subsequent completion mark.
    pub fn command_running(&self) -> bool {
        self.command_running
    }

    /// OSC 133 `A`: a shell prompt was shown.
    pub(crate) fn mark_prompt(&mut self, now: i64) {
        self.last_prompt_time = now;
    }

    /// OSC 133 `C`: starts a command and forgets the previous end time and status.
    pub(crate) fn start_command(&mut self, now: i64) {
        self.command_start_time = now;
        self.command_end_time = 0;
        self.command_running = true;
        self.command_status = None;
    }

    /// OSC 133 `D`: completes the command before its notice and output-end mark.
    pub(crate) fn finish_command(&mut self, now: i64, status: u8) {
        self.command_end_time = now;
        self.command_running = false;
        self.command_status = Some(status);
    }
}

#[cfg(test)]
mod tests {
    use super::ShellMarks;

    /// Given a finished command, when another starts, then its end time and status are forgotten.
    #[test]
    fn starting_a_command_forgets_the_previous_result() {
        let mut marks = ShellMarks::default();
        assert_eq!(marks.command_status(), None, "a new pane has no command result");
        marks.mark_prompt(124);
        marks.start_command(125);
        marks.finish_command(126, 42);
        assert_eq!(
            (marks.last_prompt_time(), marks.command_start_time(), marks.command_end_time()),
            (124, 125, 126)
        );
        assert_eq!(marks.command_status(), Some(42));
        assert!(!marks.command_running());

        marks.start_command(127);

        assert_eq!((marks.command_start_time(), marks.command_end_time()), (127, 0));
        assert_eq!(marks.command_status(), None);
        assert!(marks.command_running());
        assert_eq!(marks.last_prompt_time(), 124, "a command start keeps the prompt time");
    }
}
