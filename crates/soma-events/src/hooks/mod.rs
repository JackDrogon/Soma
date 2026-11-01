//! Hooks: option-driven command insertion on events (tmux `hooks.c`).

pub mod hook_monitor;
pub mod hook_monitor_registry;
pub mod hook_monitor_state;
mod hook_options;
pub mod hooks;
