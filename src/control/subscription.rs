use crate::app::core::CoreState;
use crate::events::monitor::{MonitorChange, MonitorSubscription, monitor_add, monitor_remove};
use crate::mux::model::ClientKey;

use super::reply::ControlReplies;

pub const MONITOR_NOTIFY_INITIAL: i32 = 0x1;

pub(super) fn control_sub_change(core: &CoreState, change: &MonitorChange) {
    let Some((client, session_id, target)) = core.with_registry(|registry| {
        let client = change.client_key()?;
        registry.client(client)?;
        let session = registry.session(change.session_key()?)?;
        let target = match change
            .winlink_key()
            .and_then(|key| registry.winlink(key))
        {
            Some(winlink) => {
                let window = registry.window_storage(winlink.window_key()?)?;
                let pane = change
                    .pane_key()
                    .and_then(|key| registry.pane(key))
                    .map(|pane| pane.id);
                Some((window.id, winlink.idx, pane))
            }
            None => None,
        };
        Some((client, session.id, target))
    }) else {
        return;
    };
    ControlReplies::new(core, client).notify_fmt(|line| {
        line.bytes(b"%subscription-changed ");
        line.bytes(change.name());
        write!(line, " {session_id} ");
        // The target is reported as far as it is known; the unknown parts of a
        // window/pane triple are held open with "-".
        match target {
            Some((window, index, Some(pane))) => write!(line, "{window} {index} {pane}"),
            Some((window, index, None)) => write!(line, "{window} {index} -"),
            None => {
                line.bytes(b"- - -");
            }
        }
        line.bytes(b" : ");
        line.bytes(change.value());
    });
}

/// Subscription operations over one control client's monitor set.
#[derive(Clone, Copy)]
pub(super) struct ControlSubscriptions<'a> {
    core: &'a CoreState,
    client: ClientKey,
}

impl<'a> ControlSubscriptions<'a> {
    /// Borrows the client's subscriptions without retaining its monitor.
    pub(super) fn new(core: &'a CoreState, client: ClientKey) -> Self {
        Self {
            core,
            client,
        }
    }

    /// Adds or replaces a monitor subscription for this control client.
    pub(crate) fn subscribe(&self, subscription: MonitorSubscription) {
        let monitor = self
            .core
            .with_registry(|registry| {
                registry
                    .client(self.client)?
                    .control_state()?
                    .subs
            });
        if let Some(monitor) = monitor {
            monitor_add(
                self.core,
                monitor,
                &subscription.name,
                subscription.r#type,
                subscription.id,
                &subscription.format,
                MONITOR_NOTIFY_INITIAL,
            );
        }
    }

    /// Removes a named monitor subscription from this control client.
    pub(crate) fn unsubscribe(&self, name: &[u8]) {
        let monitor = self
            .core
            .with_registry(|registry| {
                registry
                    .client(self.client)?
                    .control_state()?
                    .subs
            });
        if let Some(monitor) = monitor {
            monitor_remove(self.core, monitor, name);
        }
    }
}

#[cfg(test)]
mod tests {
    use bstr::BString;

    use super::*;
    use crate::app::core::CoreState;
    use crate::app::server_client::Client;
    use crate::control::state::ControlState;
    use crate::control::transport::ControlLifecycle;
    use crate::events::monitor::{MonitorTargetKind, monitor_create_client};
    use crate::mux::model::ClientKey;
    use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};

    fn subscribing_client(core: &CoreState) -> ClientKey {
        let model = core.handle();
        let mut owner = Box::new(Client::empty());
        owner.name = Some(BString::from(b"control-subs"));
        owner.core_handle = Some(model);
        owner.control_state = Some(ControlState::new());
        let key = core.with_registry_mut(|registry| {
            let key = registry
                .try_insert_client(owner)
                .unwrap_or_else(|_| panic!("control subscription client registry is full"));
            registry
                .client_mut(key)
                .expect("new subscription client")
                .model_key = Some(key);
            key
        });
        let monitor = monitor_create_client(core, key, control_sub_change);
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(key)
                .expect("subscription client");
            let state = client
                .control_state_mut()
                .expect("subscription test client lost its control state");
            state.subs = Some(monitor);
        });
        key
    }

    mod timing {
        use super::*;

        /// Given a subscribed client, when its final named subscription is removed, then its periodic scan is canceled.
        #[test]
        fn removing_the_last_subscription_cancels_the_scan() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("monitor runtime");
            let _entered = runtime.enter();
            let core = Box::new(CoreState::new());
            let client = subscribing_client(&core);
            let monitor = core.with_registry(|registry| {
                registry
                    .client(client)
                    .unwrap()
                    .control_state()
                    .unwrap()
                    .subs
                    .unwrap()
            });
            core.control_clients()
                .context(client)
                .subscribe(MonitorSubscription {
                    name: BString::from(b"@value"),
                    format: BString::from(b"value\xff"),
                    r#type: MonitorTargetKind::MONITOR_SESSION,
                    id: -1,
                });
            assert!(core.is_armed(DeadlineOwner::Monitor(monitor), DeadlineKind::MonitorSubscriptions));

            // When
            core.control_clients()
                .context(client)
                .unsubscribe(b"@value");

            // Then
            assert!(!core.is_armed(DeadlineOwner::Monitor(monitor), DeadlineKind::MonitorSubscriptions));
            core.control_clients()
                .context(client)
                .stop();
        }
    }

    #[test]
    fn control_stop_destroys_the_subscription_set_and_leaves_finalize_nothing() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("control subscription runtime");
        let core = Box::new(CoreState::new());
        let client = subscribing_client(&core);
        let key = core
            .with_registry(|registry| {
                registry
                    .client(client)?
                    .control_state()?
                    .subs
            })
            .expect("the client was given a subscription set");
        let armed = || core.is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions);

        {
            let _entered = runtime.enter();
            core.control_clients()
                .context(client)
                .subscribe(MonitorSubscription {
                    name: BString::from(b"@live"),
                    format: BString::from(b"#{session_name}"),
                    r#type: MonitorTargetKind::MONITOR_SESSION,
                    id: -1,
                });
        }
        assert!(armed(), "a subscribed set arms its own check");
        core.control_clients()
            .context(client)
            .stop();

        core.with_registry(|registry| {
            let state = registry
                .client(client)
                .and_then(Client::control_state)
                .expect("stopping control removed the control state");
            assert!(
                state
                    .subs
                    .is_none()
            );
            assert_eq!(state.lifecycle, ControlLifecycle::CloseUnopened);
        });
        assert!(!armed());

        let state = core.with_registry_mut(|registry| {
            registry
                .client_mut(client)
                .expect("subscription test client is registered")
                .control_state
                .take()
                .expect("subscription test client lost its control state")
        });
        drop(state);
        let owner = core.with_registry_mut(|registry| {
            assert!(registry.detach_client(client));
            registry
                .unpin_client(client)
                .expect("failed to unpin subscription test client");
            registry
                .remove_client(client)
                .expect("failed to remove subscription test client")
        });
        drop(owner);
    }
}
