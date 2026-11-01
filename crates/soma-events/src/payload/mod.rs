//! Typed event kinds and their owned notification data.

/// Fixed upstream event names and custom events with owned payloads.
pub mod notification;
pub mod notification_data;
/// Payload construction for pane, window, session-group and alert notifications.
pub mod window_notifications;
