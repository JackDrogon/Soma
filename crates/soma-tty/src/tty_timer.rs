use soma_runtime::identity::{IoEpoch, ResourceId};
use soma_timer::deadlines::{DueDeadline, TimerKind};
use soma_timer::timer_table::{TimerTable, Timers};

/// A client terminal's timers (tmux's `tty` key, start, clipboard and block `evtimer`s).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TtyTimer {
    /// Resolves an incomplete terminal key sequence after its wait interval.
    Key,
    /// Finishes terminal startup queries, applying fallback features when needed.
    Start,
    /// Clears the outstanding OSC 52 clipboard-query wait.
    Clipboard,
    /// Rechecks terminal output after a backpressure blocking interval.
    Block,
}

impl TtyTimer {
    /// Every kind, in the order their dispatch ranks are allocated.
    pub const ALL: [Self; 4] = [Self::Key, Self::Start, Self::Clipboard, Self::Block];
}

/// One terminal resource incarnation, independent of later descriptor reuse.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TtyTimerOwner {
    /// Runtime resource identity used to find the live terminal.
    pub resource: ResourceId,
    /// I/O generation that rejects deadlines from an earlier terminal incarnation.
    pub epoch: IoEpoch,
}

impl TimerKind for TtyTimer {
    type Owner = TtyTimerOwner;

    /// Every terminal kind belongs to any terminal incarnation.
    fn belongs_to(self, _: TtyTimerOwner) -> bool {
        true
    }
}

/// The role's terminal timer records.
pub type TtyTimerTable = TimerTable<TtyTimer>;
/// The terminal timer table paired with the role's rank issuer.
pub type TtyTimers<'a> = Timers<'a, TtyTimer>;
/// A due terminal timer.
pub type TtyDue = DueDeadline<TtyTimer>;
