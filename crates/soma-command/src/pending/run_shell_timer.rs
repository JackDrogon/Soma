//! The delay timer of a `run-shell -d` request (tmux's `cmd_run_shell_data` timer), kept in the run-shell store's
//! own table.

use soma_id::model_key::RunShellKey;
use soma_timer::deadlines::{DueDeadline, TimerKind};
use soma_timer::timer_table::{TimerTable, Timers};

/// The run-shell requests' only timer kind.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum RunShellTimer {
    /// Starts a delayed or repeating run-shell operation.
    Start,
}

impl TimerKind for RunShellTimer {
    type Owner = RunShellKey;

    /// The start timer belongs to any run-shell request.
    fn belongs_to(self, _: RunShellKey) -> bool {
        true
    }
}

/// The run-shell timer records.
pub type RunShellTimerTable = TimerTable<RunShellTimer>;
/// The run-shell timer table paired with the role's rank issuer.
pub type RunShellTimers<'a> = Timers<'a, RunShellTimer>;
/// A due run-shell timer.
pub type RunShellDue = DueDeadline<RunShellTimer>;
