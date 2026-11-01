use bstr::BString;
use soma_format::syntax::format_true;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::log_debug;

use super::monitor_targets::{MonitorTargetKey, MonitorTargets};
use super::subscription::{MonitorNotifyFlags, MonitorTargetKind};

/// One owned subscription mirroring `struct monitor_item`: scope, raw format and firing history.
/// Session values live here; pane/window history is stored separately per `(id, idx)` target.
pub(crate) struct MonitorItem {
    name: BString,
    format: BString,
    r#type: MonitorTargetKind,
    id: i32,
    flags: MonitorNotifyFlags,
    /// Value a session subscription last reported. The pane and window kinds
    /// keep one of these per target instead, because they expand the format
    /// once for each.
    last: Option<BString>,
    panes: MonitorTargets,
    windows: MonitorTargets,
    fire_count: u32,
    fire_time: i64,
}

/// History slot to update for one expansion; only all-target scans supply a sweep generation.
/// Pane/window keys use public IDs and winlink indices, not generational registry keys.
#[derive(Clone, Copy)]
pub(super) enum MonitorObservation {
    Session,
    Pane(MonitorTargetKey, Option<u32>),
    Window(MonitorTargetKey, Option<u32>),
}

impl MonitorItem {
    /// Creates a subscription with empty target history and no recorded reports.
    pub(crate) fn new(
        name: BString,
        format: BString,
        r#type: MonitorTargetKind,
        id: i32,
        flags: MonitorNotifyFlags,
    ) -> Self {
        Self {
            name,
            format,
            r#type,
            id,
            flags,
            last: None,
            panes: MonitorTargets::default(),
            windows: MonitorTargets::default(),
            fire_count: 0,
            fire_time: 0,
        }
    }

    /// Borrows the subscription name used for bytewise ordering.
    pub(crate) fn name(&self) -> &BString {
        &self.name
    }

    /// Borrows the raw format expanded for this subscription.
    pub(crate) fn format(&self) -> &BString {
        &self.format
    }

    /// Returns the scope selected for this subscription.
    pub(crate) fn r#type(&self) -> MonitorTargetKind {
        self.r#type
    }

    /// Returns the explicit target ID or the scope's sentinel value.
    pub(crate) fn id(&self) -> i32 {
        self.id
    }

    /// Mutably borrows per-pane history for observation and sweeping.
    pub(super) fn panes_mut(&mut self) -> &mut MonitorTargets {
        &mut self.panes
    }

    /// Mutably borrows per-window history for sweeping.
    pub(super) fn windows_mut(&mut self) -> &mut MonitorTargets {
        &mut self.windows
    }

    /// Returns the number of reports emitted by this subscription.
    pub(crate) fn fire_count(&self) -> u32 {
        self.fire_count
    }

    /// Returns the server time of this subscription's last report.
    pub(crate) fn fire_time(&self) -> i64 {
        self.fire_time
    }

    /// Refreshes history and report statistics, returning reportable current and previous values.
    pub(super) fn check_value(
        &mut self,
        name: &[u8],
        observation: MonitorObservation,
        value: BString,
        now: i64,
    ) -> Option<(&BString, Option<BString>)> {
        let flags = self.flags;
        let last_value = match observation {
            MonitorObservation::Session => &mut self.last,
            MonitorObservation::Pane(target_key, generation) => {
                let observed = self
                    .panes
                    .observe(target_key);
                if let Some(generation) = generation {
                    observed.generation = generation;
                }
                &mut observed.last
            }
            MonitorObservation::Window(target_key, generation) => {
                let observed = self
                    .windows
                    .observe(target_key);
                if let Some(generation) = generation {
                    observed.generation = generation;
                }
                &mut observed.last
            }
        };
        let stored_bytes = last_value
            .as_ref()
            .map(|last| last.as_slice());
        if stored_bytes == Some(value.as_slice()) {
            return None;
        }

        let previous_value = last_value.replace(value);
        let current_value = last_value
            .as_ref()
            .expect("the expansion was just stored");
        if previous_value.is_none() && !flags.contains(MonitorNotifyFlags::INITIAL) {
            return None;
        }
        if flags.contains(MonitorNotifyFlags::TRUE_ONLY) && !format_true(current_value) {
            return None;
        }

        log_debug!("monitor_report: {} changed to {}", LogBytes::new(name), LogBytes::new(current_value),);
        self.fire_count += 1;
        self.fire_time = now;
        Some((current_value, previous_value))
    }
}
