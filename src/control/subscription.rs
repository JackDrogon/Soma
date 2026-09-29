use crate::app::core::CoreState;
use crate::events::monitor::{MonitorChange, MonitorSubscription, monitor_add, monitor_remove};

use super::ControlCtx;

pub const MONITOR_NOTIFY_INITIAL: i32 = 0x1;

pub(super) unsafe fn control_sub_change(core: &CoreState, change: &MonitorChange) {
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
    core.control(client)
        .notify_fmt(|line| {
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

impl ControlCtx<'_> {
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
                self.core
                    .handle(),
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
            monitor_remove(
                self.core
                    .handle(),
                monitor,
                name,
            );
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
        let client = owner.as_mut() as *mut Client;
        unsafe {
            let key = model
                .with_registry(|registry| registry.try_insert_client(owner))
                .unwrap_or_else(|_| panic!("control subscription client registry is full"));
            (*client).model_key = Some(key);
            let state = (*client)
                .control_state_mut()
                .expect("subscription test client lost its control state");
            state.subs = Some(monitor_create_client(client, |core, change| control_sub_change(core, change)));
            key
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
        let armed = || unsafe {
            core.handle()
                .is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions)
        };

        {
            let _entered = runtime.enter();
            core.control(client)
                .subscribe(MonitorSubscription {
                    name: BString::from(b"@live"),
                    format: BString::from(b"#{session_name}"),
                    r#type: MonitorTargetKind::MONITOR_SESSION,
                    id: -1,
                });
        }
        assert!(armed(), "a subscribed set arms its own check");
        core.control(client)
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
