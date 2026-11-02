//! The server's timers (tmux's hourly `server_tidy_event`, the client loop's `server_client_redraw_timer`, and
//! each pane's `resize_timer`), kept in the server's own table.

use soma_id::model_key::PaneKey;
use soma_timer::deadlines::{DueDeadline, TimerKind};
use soma_timer::timer_table::{TimerTable, Timers};

/// One of the server's timers.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ServerTimer {
    /// Runs the hourly maintenance pass.
    Tidy,
    /// Wakes the loop to retry redraws deferred by blocked client output.
    Redraw,
    /// Ends the delay before a pane's next queued PTY resize is applied.
    PaneResize,
}

/// What a server timer belongs to.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ServerTimerOwner {
    /// The server role itself, which owns one tidy and one redraw timer.
    Server,
    /// A pane whose queued resizes are being applied.
    Pane(PaneKey),
}

impl TimerKind for ServerTimer {
    type Owner = ServerTimerOwner;

    /// Each kind belongs to one owner category.
    fn belongs_to(self, owner: ServerTimerOwner) -> bool {
        matches!(
            (self, owner),
            (Self::Tidy | Self::Redraw, ServerTimerOwner::Server)
                | (Self::PaneResize, ServerTimerOwner::Pane(_))
        )
    }
}

/// The server's timer records.
pub type ServerTimerTable = TimerTable<ServerTimer>;
/// The server's timer table paired with the role's rank issuer.
pub type ServerTimers<'a> = Timers<'a, ServerTimer>;
/// A due server timer.
pub type ServerDue = DueDeadline<ServerTimer>;
