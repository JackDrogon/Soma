use super::ServerBorrow;
use crate::client;
use crate::kernel::model_key::ClientKey;
use crate::process::ProcessIo;
use crate::tmux_transport::{AcceptedConnection, Peers};

/// Creates client storage and its presentation companion before the accepted peer can be dispatched.
/// Port of `server_client_create()`; registration does not perform terminal I/O.
pub fn create(
    server: ServerBorrow<'_>,
    connection: AcceptedConnection,
    peers: &mut Peers,
    io: &mut ProcessIo<'_>,
) -> ClientKey {
    let key = client::create_client(server.clients(), connection, peers, io);
    initialize_view(server, key);
    key
}

/// Finishes client creation for accepted and inherited peers with the same ordered presentation setup.
pub fn initialize_view(server: ServerBorrow<'_>, key: ClientKey) {
    let mux = server.mux();
    let ui = server.ui();
    // Step 1: finish the six-token creation sequence after repeat, click and exit.
    let [status, message, cycle] = [(); 3].map(|()| {
        mux.deadlines()
            .new_deadline_order()
    });
    ui.views()
        .register(key);
    // Step 2: initialize the companion before any peer frame or status redraw can run.
    ui.with_client_and_view_mut(key, |client, view| {
        view.set_status_deadline_order(status);
        view.set_message_deadline_order(message);
        client.set_format_cycle_deadline_order(cycle);
        client.reset_status_entries();
        view.status_line_mut()
            .init(
                ui,
                client
                    .tty()
                    .size()
                    .width,
            );
    })
    .expect("new client and view are registered");
}

/// Reclaims unpinned client storage at the driver's deferred-free boundary.
/// Port of `server_client_free()`: scene, queue, client owners, then presentation owners.
pub fn free_deferred(server: ServerBorrow<'_>, key: ClientKey) {
    let clients = server.clients();
    let ui = server.ui();
    // Step 1: release the cached scene outside storage borrows, before the command queue.
    let scene = clients.with_clients(|clients| {
        let references = clients
            .client_pins(key)
            .expect("client model registration missing");
        let client = clients
            .client(key)
            .expect("deferred client disappeared");
        crate::log_debug!("free client {client:p} ({references} references)");
        ui.with_client_view_mut(key, |view| view.take_redraw_scene())
            .expect("deferred client view disappeared")
    });
    drop(scene);
    clients
        .queue()
        .remove_client_queue(key);
    // Step 2: release terminal/input owners before taking the companion, never from Drop.
    let owner = clients.with_clients_mut(|clients| clients.remove_client(key));
    if let Some(owner) = owner {
        drop(
            server
                .control()
                .store()
                .take(key),
        );
        owner.release_owner(clients.tty());
        let view = ui
            .views()
            .take(key);
        drop(view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::ClientView;
    use crate::kernel::DeferredFree;
    use crate::ui::prompt::{
        Prompt, PromptContinuation, PromptResult, continuation::probe::PromptProbe, options::PromptOptions,
    };
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn loss_releases_prompt_once_and_keeps_view_until_deferred_owner_release() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = crate::app::core::test_support::test_core();
        let core = owner.shared_state();
        crate::command::test_support::initialize_options(&core);
        let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
        let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
        let (mut io, peers) = driver.io_context_and_peers();
        let key = create(core.server_borrow(), AcceptedConnection::new(socket), peers, io.process_io());
        let freed = Rc::new(Cell::new(0));
        let observed = Rc::clone(&freed);
        let callback_core = std::sync::Arc::downgrade(&core);
        let ui = core.ui_borrow();
        let clients = core.client_borrow();
        let prompt = Prompt::new(
            ui.prompt(),
            PromptOptions {
                continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                    Box::new(|_, _, _, _| PromptResult::PROMPT_CONTINUE),
                    Some(Box::new(move || {
                        let core = callback_core
                            .upgrade()
                            .unwrap();
                        assert!(
                            core.client_borrow()
                                .with_clients(|clients| {
                                    clients
                                        .client(key)
                                        .is_some()
                                })
                        );
                        assert_eq!(
                            core.ui_borrow()
                                .with_client_view(key, |view| view
                                    .prompt()
                                    .is_none()),
                            Some(true)
                        );
                        observed.set(observed.get() + 1);
                    })),
                ))),
                ..PromptOptions::default()
            },
        );
        ui.with_client_view_mut(key, |view| view.install_prompt(prompt))
            .unwrap();
        ClientView::new(clients, key).retain();

        let server = core.server_borrow();
        crate::server::client_loss::server_client_lost(server, key);
        crate::server::client_loss::server_client_lost(server, key);
        assert_eq!(freed.get(), 1);
        assert_eq!(ui.with_client_view(key, |_| ()), Some(()));
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
        ClientView::new(clients, key).release();
        let mut cutoff = core.deferred_free_turn_cutoff(64);
        assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(key)));
        assert_eq!(core.pop_deferred_free(&mut cutoff), None);

        free_deferred(server, key);
        assert!(!clients.with_clients(|clients| {
            clients
                .client(key)
                .is_some()
        }));
        assert_eq!(ui.with_client_view(key, |_| ()), None);
        assert!(
            ui.views()
                .take(key)
                .is_none()
        );
        assert_eq!(freed.get(), 1);
        runtime
            .block_on(driver.shutdown())
            .unwrap();
    }
}
