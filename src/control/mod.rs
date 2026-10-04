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
pub(crate) use transport::{control_endpoint_event, control_lifecycle_dispatch};

#[cfg(test)]
pub(crate) mod test_support {
    use crate::app::core::CoreState;
    use crate::app::server_client::Client;
    use crate::mux::model::ClientKey;

    use super::state::{ControlBlockKind, ControlState};

    /// A registered control client whose output waits behind one pane block.
    pub(crate) fn queued_client(core: &CoreState) -> ClientKey {
        let key = crate::app::server_client::test_support::register_test_client(core, b"control-ordering");
        let mut state = ControlState::new();
        state.append_block(ControlBlockKind::Output {
            remaining: 1,
        });
        core.with_registry_mut(|registry| {
            registry
                .client_mut(key)
                .expect("client just inserted")
                .install_control_state(state);
        });
        key
    }

    /// Reply bytes still owned by the client, in public protocol production order.
    pub(crate) fn replies(core: &CoreState, client: ClientKey) -> Vec<Vec<u8>> {
        core.with_registry(|registry| {
            let state = registry
                .client(client)
                .and_then(Client::control_state)
                .expect("control fixture state");
            let replies = state
                .reply_blocks()
                .flatten();
            replies
                .map(|line| {
                    line.as_bytes()
                        .to_vec()
                })
                .collect()
        })
    }
}
