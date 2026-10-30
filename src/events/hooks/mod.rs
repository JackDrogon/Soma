//! Hooks: option-driven command insertion on events (tmux `hooks.c`).

mod hook_monitor;
mod hook_monitor_registry;
mod hook_monitor_state;
mod hook_options;
pub(crate) mod hooks;

pub use hook_monitor::HookMonitor;
pub use hook_monitor_registry::HookMonitorRegistry;
pub use hook_monitor_state::{hooks_monitor_hook, hooks_monitor_notification, release_hook_monitor};
pub use hooks::{HookInvocation, HookMonitorSpec, HookStep, Hooks, hooks_event, hooks_valid_event_name};

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    pub use super::hooks::test_hooks::{compile, insert, insert_event};
}
