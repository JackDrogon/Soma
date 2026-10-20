//! Event subscribers and typed notification dispatch.

pub mod event_dispatch_state;
pub mod event_monitor_state;
mod event_registry;
mod events;
mod events_borrow;
pub mod hooks;
pub mod monitor;
pub mod payload;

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
