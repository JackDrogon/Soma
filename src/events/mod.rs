//! Event subscribers and typed notification dispatch.

pub mod event_dispatch_state;
pub mod event_monitor_state;
mod event_registry;
mod events;
mod events_borrow;
pub mod hooks;
pub mod monitor;
pub mod payload;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_hooks {
    pub use super::event_monitor_state::test_hooks::registry;
    pub use super::event_registry::test_hooks::{dispatch_depth, is_dead, named_sink_count, sink_count};
    pub use super::hooks::test_hooks::{compile, insert, insert_event};
    pub use super::monitor::test_hooks::{for_session, last, window_history, with};
    pub use super::payload::test_hooks::{get_target, queue_item, set_hook_monitor};
}

pub use event_registry::SinkKind;
pub use event_registry::{EventDispatch, EventRegistry};
pub use events::probe;
pub use events::{Events, register_hook};
pub use events_borrow::EventsBorrow;
pub use payload::Notification;
pub use payload::NotificationData;
pub(crate) use payload::window_notifications::pane_notification_data;
pub use payload::window_notifications::{
    PaneModeNotification, PanePromptNotification, pane_mode_notification, pane_moved_notification,
    pane_prompt_notification, window_fire_pane_changed,
};
