//! A monitor's one-second subscription scan timer (tmux's `monitor_timer`), kept in the monitors' own table.

use soma_id::model_key::MonitorKey;
use soma_timer::deadlines::{DueDeadline, TimerKind};
use soma_timer::timer_table::{TimerTable, Timers};

/// The monitors' only timer kind.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum MonitorTimer {
    /// Scans a monitor's subscriptions for changed format values.
    Subscriptions,
}

impl TimerKind for MonitorTimer {
    type Owner = MonitorKey;

    /// The scan timer belongs to any monitor.
    fn belongs_to(self, _: MonitorKey) -> bool {
        true
    }
}

/// The monitors' timer records.
pub type MonitorTimerTable = TimerTable<MonitorTimer>;
/// The monitors' timer table paired with the role's rank issuer.
pub type MonitorTimers<'a> = Timers<'a, MonitorTimer>;
/// A due monitor timer.
pub type MonitorDue = DueDeadline<MonitorTimer>;
