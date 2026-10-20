use crate::client::ClientView;
use crate::client::file::{ClientFiles, FileScope};
use crate::emulator::input::input_cancel_requests;
use crate::events::{Notification, NotificationData};
use crate::format::FormatTree;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::model_key::ClientKey;
use crate::runtime::DeadlineOwner;
use crate::server::ServerBorrow;
use crate::server::client_terminal;
use crate::server::wait_release;
use crate::server::window_resizes::WindowResizes;
use crate::server::{ServerActions, ServerSocket, replace_lost_latest_client};
use crate::ui::status::view::StatusView;

/// Starts `server_client_lost()`, waiting for an open terminal's close barrier before teardown.
/// Sessions/panes remain independent; DEAD prevents new input while the terminal is restored.
pub fn server_client_lost(server: ServerBorrow<'_>, key: ClientKey) {
    if ClientView::new(server.clients(), key).prepare_loss() {
        client_terminal::free(server, key);
        return;
    }
    finish_client_loss(server, key);
}

/// Tears down a lost client once, preserving notification, peer-close and owner-barrier order.
pub(crate) fn finish_client_loss(server: ServerBorrow<'_>, key: ClientKey) {
    let clients = server.clients();
    let mux = server.mux();
    let client = ClientView::new(clients, key);
    if !client.begin_teardown() {
        return;
    }
    // Step 1: cancel config, timers, prompts and files before leaving the active client order.
    cfg_client_lost(server, key);
    mux.deadlines()
        .remove_owner(DeadlineOwner::Client(key));
    StatusView::new(server.ui()).clear_prompt(key);
    StatusView::new(server.ui()).clear_message(key);
    let files = ClientFiles::new(clients);
    for file in files.keys(FileScope::Client(key)) {
        files.fire_done(file, Err(std::io::Error::from(rustix::io::Errno::INTR)));
    }
    assert!(
        clients.with_clients_mut(|clients| clients.detach_client(key)),
        "lost client missing from active order"
    );
    // Step 2: unblock waits before synchronous notices can reach their former sinks.
    release_waits_and_notify(server, key);
    // Step 3: stop attached resources and retire format jobs before closing the peer.
    close_loss_resources(server, key);
    let peer = client.take_loss_peer();
    // The driver retires the socket at its next re-entry boundary after the sender is removed.
    peer.close();
    // Step 4: release the owner at its existing barrier, then refresh server attachment state.
    if !server
        .control()
        .store()
        .contains(key)
    {
        client.release_loss_owner();
    }
    WindowResizes::new(server).recalculate_all(false);
    ServerActions::new(server).check_unattached();
    ServerSocket::new(server.state(), mux.mux(), server.socket_path()).update();
}

/// Releases the matching initial client's startup wait, even before its barrier fires.
/// Port of `cfg_client_lost()`; only configuration and queue data change here.
pub(crate) fn cfg_client_lost(server: ServerBorrow<'_>, key: ClientKey) {
    let mux = server.mux();
    let clients = server.clients();
    // Step 1: only the initial client's loss clears the startup identity.
    if mux
        .globals()
        .cfg_client()
        != Some(key)
    {
        return;
    }
    mux.globals()
        .set_cfg_client(None);
    // Step 2: release its wait at most once without executing commands.
    if let Some(item) = clients
        .config()
        .take_wait_item()
    {
        clients
            .queue()
            .continue_item(item);
    }
}

/// Samples attachment before wait cleanup, then publishes detached and closed notices from live state.
fn release_waits_and_notify(server: ServerBorrow<'_>, key: ClientKey) {
    let client = ClientView::new(server.clients(), key);
    let attached = client.read(|client| {
        crate::log_debug!("lost client {client:p}");
        client
            .flags()
            .contains(ClientFlags::ATTACHED)
    });
    wait_release::client_lost(server, key);
    if attached {
        replace_lost_latest_client(server, key);
        let target = client.notification_target();
        crate::server::event_dispatch::fire(
            server,
            Notification::ClientDetached(NotificationData::for_client(
                server
                    .control()
                    .events(),
                key,
                target,
            )),
        );
    }
    let notify_closed = client.read(|client| {
        client
            .assigned_name()
            .is_some()
            && client
                .flags()
                .intersects(ClientFlags::CONTROL | ClientFlags::TERMINAL)
    });
    if notify_closed {
        let target = client.notification_target();
        crate::server::event_dispatch::fire(
            server,
            Notification::ClientClosed(NotificationData::for_client(
                server
                    .control()
                    .events(),
                key,
                target,
            )),
        );
    }
}

/// Clears attachment before control/TTY stop, then identity, input requests, key table and format jobs.
fn close_loss_resources(server: ServerBorrow<'_>, key: ClientKey) {
    let client = ClientView::new(server.clients(), key);
    client.update(|client| {
        client.set_session(None);
        client.set_last_session_key(None);
    });
    if client.read(|client| {
        client
            .flags()
            .contains(ClientFlags::CONTROL)
    }) {
        crate::control::ControlClients::new(server.control())
            .context(key)
            .stop();
    }
    if client.read(|client| {
        client
            .flags()
            .contains(ClientFlags::TERMINAL)
    }) {
        client_terminal::free(server, key);
    }
    client.clear_loss_terminal();
    server
        .ui()
        .with_client_and_view_mut(key, |client, view| {
            client.reset_status_entries();
            view.status_line_mut()
                .clear();
        })
        .expect("lost client view disappeared");
    server.with_input(None, |input| input_cancel_requests(input, key));
    let table = server
        .ui()
        .with_client_and_view_mut(key, |client, view| {
            view.clear_title();
            let table = client.clear_loss_state();
            view.clear_message();
            table
        })
        .expect("lost client view disappeared");
    if let Some(table) = table {
        table.release();
    }
    FormatTree::forget_client(server.formats(), key);
}
