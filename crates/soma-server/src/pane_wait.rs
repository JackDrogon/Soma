use soma_kernel::model_key::PaneKey;

use super::server_borrow::ServerBorrow;

/// Port of `window_pane_wait_finish()`: completes the current waiting command with the pane's exit status.
/// Detaches the wait item before queue/client access; only unattached clients receive the result.
pub fn finish_wait(server: ServerBorrow<'_>, pane: PaneKey) {
    let mux = server.mux();
    let clients = server.clients();
    // Step 1: take the wait item and final status in one mux/process borrow.
    let Some((item, retval)) = soma_mux::window::panes::Panes::new(mux).take_wait_completion(pane) else {
        return;
    };
    let queues = clients.queue();
    if !queues.is_current(item, |client| {
        clients.with_clients(|clients| {
            clients
                .active_client(client)
                .is_some()
        })
    }) {
        return;
    }
    // Step 2: publish an unattached client's result before releasing the item's wait.
    let client = queues.with_item(item, |item| item.client());
    if let Some(client) = client {
        clients.with_registry_and_clients_mut(|models, clients| {
            let session = clients
                .client(client)
                .expect("waiting client disappeared")
                .session_key();
            if session.is_none_or(|key| {
                models
                    .session(key)
                    .is_none()
            }) {
                clients
                    .client_mut(client)
                    .expect("waiting client disappeared")
                    .set_exit_status(retval);
            }
        });
    }
    queues.continue_item(item);
}
