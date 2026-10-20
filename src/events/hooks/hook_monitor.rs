//! `HookMonitor`: a registry-borrowed metadata view named by an option's lease.

use super::hook_monitor_registry::HookMonitorRegistry;
use super::hook_monitor_state::HookMonitorState;
use crate::config::option_monitor::OptionMonitor;
use crate::events::monitor::MonitorTargetKind;
use crate::kernel::model_key::MonitorKey;
use crate::platform::bytes::build_c_string;
use bstr::BString;
use std::cell::Ref;

/// Borrows concrete hook metadata without retaining another owner or controlling teardown.
pub struct HookMonitor<'a> {
    state: Ref<'a, HookMonitorState>,
}

impl<'a> HookMonitor<'a> {
    /// Borrows the live registration, returning no view after shutdown has drained it.
    pub fn new(registry: &'a HookMonitorRegistry, monitor: &OptionMonitor) -> Option<Self> {
        Some(Self {
            state: registry.get(monitor.key())?,
        })
    }

    /// Port of `hooks_monitor_get()`: borrows the configured kind, ID and raw format.
    /// The view holds the registry borrow only while its metadata is read.
    pub fn target(&self) -> (MonitorTargetKind, i32, &[u8]) {
        (
            self.state
                .r#type(),
            self.state
                .id(),
            self.state
                .format(),
        )
    }

    /// The live registered set, if this monitor has not been released.
    pub fn key(&self) -> Option<MonitorKey> {
        self.state
            .monitor()
    }

    /// Port of `hooks_monitor_to_string()`: owns the public `name:target:format` option spelling.
    /// Returns `None` for a target kind that has no hook-monitor spelling; raw format bytes survive.
    pub fn to_bytes(&self, name: &[u8]) -> Option<BString> {
        let monitor = &self.state;
        match monitor.r#type() {
            MonitorTargetKind::MONITOR_SESSION
            | MonitorTargetKind::MONITOR_PANE
            | MonitorTargetKind::MONITOR_ALL_PANES
            | MonitorTargetKind::MONITOR_WINDOW
            | MonitorTargetKind::MONITOR_ALL_WINDOWS => {}
            _ => return None,
        }
        let value = build_c_string(|out| {
            out.bytes(name);
            match monitor.r#type() {
                MonitorTargetKind::MONITOR_SESSION => out.bytes(b"::"),
                MonitorTargetKind::MONITOR_PANE => write!(out, ":%{}:", monitor.id()),
                MonitorTargetKind::MONITOR_ALL_PANES => out.bytes(b":%*:"),
                MonitorTargetKind::MONITOR_WINDOW => write!(out, ":@{}:", monitor.id()),
                MonitorTargetKind::MONITOR_ALL_WINDOWS => out.bytes(b":@*:"),
                _ => unreachable!(),
            }
            out.bytes(monitor.format());
        });
        Some(BString::from(value.into_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::{HookMonitor, HookMonitorRegistry, OptionMonitor};
    use crate::kernel::model_key::HookMonitorKey;
    use crate::kernel::slots::GenerationalKey;

    #[test]
    fn an_absent_generation_has_no_metadata_view() {
        let registry = HookMonitorRegistry::default();
        let monitor = OptionMonitor::new(HookMonitorKey::from_parts(1, 1).unwrap());
        assert!(HookMonitor::new(&registry, &monitor).is_none());
    }
}
