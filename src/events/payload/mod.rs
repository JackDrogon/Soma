//! Typed event kinds and their owned notification data.

pub(super) mod notification;
mod notification_data;
pub mod window_notifications;

pub use notification::Notification;
pub use notification_data::NotificationData;
