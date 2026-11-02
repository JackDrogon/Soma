//! Presentation timers (tmux's window `offset_timer`, the clock and display-panes mode timers, and copy mode's
//! drag and refresh timers), kept in the presentation layer's own table.

use soma_id::model_key::WindowKey;
use soma_timer::deadlines::{DueDeadline, TimerKind};
use soma_timer::timer_table::{TimerTable, Timers};

use crate::mode::id::ModeId;

/// One of the presentation timers.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum UiTimer {
    /// Refreshes client viewports after window-offset deferral.
    WindowOffset,
    /// Closes the timed pane-number display.
    DisplayPanes,
    /// Refreshes the clock displayed by a clock-mode instance.
    WindowClock,
    /// Continues copy-mode selection scrolling while the mouse is dragged.
    CopyDrag,
    /// Refreshes copy-mode backing when live pane output has changed.
    CopyRefresh,
}

/// What a presentation timer belongs to.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum UiTimerOwner {
    /// A window whose client viewports follow its cursor.
    Window(WindowKey),
    /// One mode instance on a pane, distinct from later modes on that same pane.
    Mode(ModeId),
}

impl TimerKind for UiTimer {
    type Owner = UiTimerOwner;

    /// The offset timer belongs to windows and every mode timer to a mode instance.
    fn belongs_to(self, owner: UiTimerOwner) -> bool {
        matches!(
            (self, owner),
            (Self::WindowOffset, UiTimerOwner::Window(_))
                | (
                    Self::DisplayPanes | Self::WindowClock | Self::CopyDrag | Self::CopyRefresh,
                    UiTimerOwner::Mode(_)
                )
        )
    }
}

/// The presentation timer records.
pub type UiTimerTable = TimerTable<UiTimer>;
/// The presentation timer table paired with the role's rank issuer.
pub type UiTimers<'a> = Timers<'a, UiTimer>;
/// A due presentation timer.
pub type UiDue = DueDeadline<UiTimer>;
