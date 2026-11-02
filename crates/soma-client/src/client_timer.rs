//! A client's timers (tmux's `repeat_timer`, `click_timer`, the flush/exit timer, `status.timer`, `message_timer`
//! and the format-cycle redraw), kept in the clients' own table and owned by the client they serve.

use soma_id::model_key::ClientKey;
use soma_timer::deadlines::{DueDeadline, TimerKind};
use soma_timer::timer_table::{TimerTable, Timers};

/// One of a client's timers.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ClientTimer {
    /// Ends the client's repeat-key window.
    KeyRepeat,
    /// Resolves a pending mouse click after the multi-click interval.
    Click,
    /// Forces exit progress after a client's flush or disconnect timeout.
    Exit,
    /// Requests the client's periodic status-line refresh.
    Status,
    /// Clears the client's timed status message.
    Message,
    /// Advances time-dependent format cycles used by the client's status line.
    FormatCycle,
}

impl TimerKind for ClientTimer {
    type Owner = ClientKey;

    /// Every kind belongs to any client.
    fn belongs_to(self, _: ClientKey) -> bool {
        true
    }
}

/// The clients' timer records.
pub type ClientTimerTable = TimerTable<ClientTimer>;
/// The clients' timer table paired with the role's rank issuer.
pub type ClientTimers<'a> = Timers<'a, ClientTimer>;
/// A due client timer.
pub type ClientDue = DueDeadline<ClientTimer>;
