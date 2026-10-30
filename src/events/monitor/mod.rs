//! Owned monitor subscriptions, ordered observation history and keyed registration.

mod monitor_borrow;
pub(super) mod monitor_item;
mod monitor_ref;
mod monitor_set;
mod monitor_targets;
mod subscription;

pub use monitor_borrow::MonitorBorrow;
pub use monitor_ref::MonitorChange;
pub use monitor_ref::MonitorRef;
pub use monitor_set::MonitorSet;
pub use monitor_set::{MonitorRecipient, monitor_create_client};
pub use subscription::MonitorNotifyFlags;
pub use subscription::{MonitorSubscription, MonitorTargetKind, monitor_parse};

#[cfg(test)]
pub(super) mod test_support;

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    pub use super::monitor_ref::test_hooks::{last, with};
    pub use super::monitor_set::test_hooks::{for_session, window_history};
}
