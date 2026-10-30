//! Typed event kinds and their owned notification data.

pub(super) mod notification;
mod notification_data;
pub mod window_notifications;

pub use notification::Notification;
pub use notification_data::NotificationData;

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    pub use super::notification_data::test_hooks::{get_target, queue_item, set_hook_monitor};
}
