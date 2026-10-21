use super::ServerBorrow;
use crate::client::ClientView;
use crate::kernel::model_key::ClientKey;
use soma_tmux_ipc::message;

/// Commits named client flags, resets affected control cursors, then publishes MSG_FLAGS.
/// Ports `server_client_set_flags()` without exposing control state to the client context.
pub fn set_flags(server: ServerBorrow<'_>, key: ClientKey, flags: &[u8]) {
    let client = ClientView::new(server.clients(), key);
    let (bits, reset_offsets) = client.commit_flags(flags);
    if reset_offsets {
        let store = server
            .control()
            .store();
        store
            .state_mut(key)
            .expect("control client missing state")
            .reset_offsets();
    }
    let _ = client.send(
        &message::Flags {
            flags: bits,
        }
        .encode(),
    );
}
