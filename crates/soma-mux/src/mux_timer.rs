//! The model's timers (tmux's session `lock_timer`, window `alerts_timer` and `name_event`, pane scrollbar
//! `scrollbar_timer`, and the one-shot `alerts_callback` event), kept in the model's own table.

use soma_id::model_key::{PaneKey, SessionKey, WindowKey};
use soma_timer::deadlines::{DueDeadline, TimerKind};
use soma_timer::timer_table::{TimerTable, Timers};

/// One of the model's timers.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum MuxTimer {
    /// Checks whether session inactivity requires locking attached clients.
    SessionLock,
    /// Marks a monitored window as silent after its configured interval.
    WindowSilenceAlert,
    /// Ends the debounce interval for automatic window renaming.
    WindowName,
    /// Expires the pane's temporary scrollbar visibility.
    PaneScrollbar,
    /// Delivers queued window alerts to their linked sessions.
    AlertsDispatch,
}

/// What a model timer belongs to.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum MuxTimerOwner {
    /// A session whose inactivity controls automatic locking.
    Session(SessionKey),
    /// A window whose silence monitoring or automatic rename owns the timer.
    Window(WindowKey),
    /// A pane whose temporary scrollbar owns the timer.
    Pane(PaneKey),
    /// The role's queue of windows with pending alerts.
    AlertQueue,
}

impl TimerKind for MuxTimer {
    type Owner = MuxTimerOwner;

    /// Each kind belongs to one owner category.
    fn belongs_to(self, owner: MuxTimerOwner) -> bool {
        matches!(
            (self, owner),
            (Self::SessionLock, MuxTimerOwner::Session(_))
                | (Self::WindowSilenceAlert | Self::WindowName, MuxTimerOwner::Window(_))
                | (Self::PaneScrollbar, MuxTimerOwner::Pane(_))
                | (Self::AlertsDispatch, MuxTimerOwner::AlertQueue)
        )
    }
}

/// The model's timer records.
pub type MuxTimerTable = TimerTable<MuxTimer>;
/// The model's timer table paired with the role's rank issuer.
pub type MuxTimers<'a> = Timers<'a, MuxTimer>;
/// A due model timer.
pub type MuxDue = DueDeadline<MuxTimer>;
