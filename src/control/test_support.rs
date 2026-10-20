use crate::app::core::CoreState;
use crate::client::test_support::register_test_client;
use crate::kernel::model_key::ClientKey;

use super::ControlState;
use super::control_state::ControlBlockKind;

/// A registered control client whose output waits behind one pane block.
pub(crate) fn queued_client(core: &CoreState) -> ClientKey {
    let key = register_test_client(core, b"control-ordering");
    let mut state = ControlState::new();
    state.append_block(ControlBlockKind::Output {
        remaining: 1,
    });
    core.control_borrow()
        .store()
        .install(key, state);
    key
}

/// Reply bytes still owned by the client, in public protocol production order.
pub(crate) fn replies(core: &CoreState, client: ClientKey) -> Vec<Vec<u8>> {
    reply_lines(
        core.client_borrow(),
        core.control_borrow()
            .store(),
        client,
    )
}

/// Reads queued replies from the same client/control stores available during synchronous dispatch.
pub(crate) fn reply_lines(
    inputs: crate::client::ClientBorrow<'_>,
    controls: &crate::control::ControlStore,
    client: ClientKey,
) -> Vec<Vec<u8>> {
    inputs.with_clients(|clients| {
        let state = clients
            .client(client)
            .and_then(|_| controls.state(client))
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
