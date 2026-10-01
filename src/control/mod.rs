mod clients;
mod context;
mod input;
mod notification;
mod output;
mod pane_output;
mod reply;
mod state;
mod subscription;
mod transport;

pub mod notify;

pub(crate) use clients::ControlClients;
pub(crate) use context::ControlCtx;

pub(crate) use reply::ControlGuard;
pub use state::ControlState;
pub(crate) use state::ControlWindowSize;
pub use transport::control_wait_exit;
pub(crate) use transport::{control_dispatch, control_endpoint_event, control_lifecycle_dispatch};

#[cfg(test)]
pub(crate) mod test_support {
    use crate::app::core::CoreState;
    use crate::app::server_client::Client;
    use crate::mux::model::ClientKey;

    use super::state::{ControlBlockKind, ControlState};

    /// A registered control client whose output waits behind one pane block.
    pub(crate) fn queued_client(core: &CoreState) -> ClientKey {
        let mut client = Box::new(Client::empty());
        client.name = Some(bstr::BString::from(b"control-ordering"));
        client.core_handle = Some(core.handle());
        let mut state = ControlState::new();
        state.append_block(ControlBlockKind::Output {
            remaining: 1,
        });
        client.control_state = Some(state);
        core.with_registry_mut(|registry| {
            let key = registry
                .try_insert_client(client)
                .unwrap_or_else(|_| panic!("control fixture registry full"));
            registry
                .client_mut(key)
                .expect("client just inserted")
                .model_key = Some(key);
            key
        })
    }

    /// Reply bytes still owned by the client, in public protocol production order.
    pub(crate) fn replies(core: &CoreState, client: ClientKey) -> Vec<Vec<u8>> {
        core.with_registry(|registry| {
            let state = registry
                .client(client)
                .and_then(Client::control_state)
                .expect("control fixture state");
            state
                .blocks
                .iter()
                .filter_map(|(_, block)| match &block.kind {
                    ControlBlockKind::Reply(line) => Some(
                        line.as_bytes()
                            .to_vec(),
                    ),
                    ControlBlockKind::Output {
                        ..
                    } => None,
                })
                .collect()
        })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use crate::app::server_client::Client;

    use super::state::ControlState;

    pub(super) fn control_client(state: Box<ControlState>) -> Box<Client> {
        let mut client = Box::new(Client::empty());
        client.name = Some(bstr::BString::from(b"control-alloc"));
        client.control_state = Some(state);
        client
    }

    pub(super) fn arm_deferred_reserve_fault() {
        if std::env::var("SOMA_CONTROL_ALLOC_SITE").as_deref() != Ok("reserve") {
            return;
        }
        crate::platform::alloc_failure_harness::arm_interposer();
    }
}
