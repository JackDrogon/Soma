use super::{Client, ClientBorrow};
use crate::config::key_bindings::KeyTableRef;
use crate::kernel::colour::{Colour, ThemeColour};
use crate::kernel::model_key::ClientKey;
use crate::kernel::theme::ClientTheme;
use crate::process::ProcessIo;
use crate::tmux_transport::{AcceptedConnection, PeerSender, Peers};
use jiff::Timestamp;
use std::os::fd::OwnedFd;

/// Registers the inherited socket as a nonblocking peer before creating its client state.
pub fn create_client_from_fd(
    core: ClientBorrow<'_>,
    fd: OwnedFd,
    peers: &mut Peers,
    io: &mut ProcessIo<'_>,
) -> ClientKey {
    let stream = std::os::unix::net::UnixStream::from(fd);
    stream
        .set_nonblocking(true)
        .unwrap_or_else(|error| crate::fatal!(error, "set peer nonblocking"));
    let stream = tokio::net::UnixStream::from_std(stream)
        .unwrap_or_else(|error| crate::fatal!(error, "register peer stream"));
    create_client(core, AcceptedConnection::new(stream), peers, io)
}

/// Creates a client for an accepted socket; the role owns both until deferred teardown completes.
pub fn create_client(
    core: ClientBorrow<'_>,
    connection: AcceptedConnection,
    peers: &mut Peers,
    io: &mut ProcessIo<'_>,
) -> ClientKey {
    // The client keeps the peer's sender; that is how the driver routes the peer's frames to this client.
    server_client_create_inner(core, || {
        let peer = peers.add_peer(
            connection,
            io.io()
                .resources_mut(),
        );
        let credentials = peers
            .peer(peer.id())
            .expect("new client peer disappeared")
            .credential_ids();
        (peer, credentials)
    })
}

/// Ports `server_client_create()` initialization: publishes the registry identity and owner pin, registers the
/// peer and keeps its sender -- the driver routes the peer's frames to the client holding it -- then captures
/// peer credentials, allocates ordered deadlines and installs root key-table ownership, initial timestamps and
/// focus without terminal I/O.
fn server_client_create_inner(
    core: ClientBorrow<'_>,
    add_peer: impl FnOnce() -> (PeerSender, (u32, u32)),
) -> ClientKey {
    let client_key = core.with_clients_mut(|clients| clients.insert_client(Client::empty()));
    let [repeat_order, click_order, exit_order] = [(); 3].map(|()| {
        core.mux()
            .deadlines()
            .new_deadline_order()
    });
    let (peer, (peer_uid, peer_gid)) = add_peer();
    let creation_time = Timestamp::now();
    let key_table = KeyTableRef::lookup(core.bindings(), b"root", true).expect("root key table should exist");
    core.with_clients_mut(|clients| {
        let client = clients
            .client_mut(client_key)
            .expect("new client disappeared");
        client.set_registry_identity(core.root(), client_key);
        client
            .input_mut()
            .set_repeat_deadline_order(repeat_order);
        client
            .input_mut()
            .set_click_deadline_order(click_order);
        client
            .peer_identity_mut()
            .set_exit_deadline_order(exit_order);
        client
            .peer_identity_mut()
            .set_peer(peer);
        client
            .peer_identity_mut()
            .set_peer_uid(peer_uid);
        client
            .peer_identity_mut()
            .set_peer_gid(peer_gid);
        client
            .peer_identity_mut()
            .set_creation_time(creation_time);
        client.touch_activity(client.creation_time());
        client.forget_fd();
        client.set_theme_colours([Colour::Default; ThemeColour::COUNT]);
        client.set_theme(ClientTheme::THEME_UNKNOWN);
        client.set_focused(true);
        assert!(
            client
                .set_key_table(key_table)
                .is_none()
        );
        crate::log_debug!("new client {client_key:#x}");
    });
    client_key
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::test_support::ClientFixture;

    mod creation {
        use super::*;

        /// Given a peer factory, when a client is created, then the client keeps that peer's sender -- the driver
        /// routes the peer's frames by it -- and is published in dispatch order with its owner pin.
        #[test]
        fn the_new_client_keeps_its_peer() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = ClientFixture::new();
            let clients = fixture.borrow();
            let mut peers = Peers::new(std::sync::Arc::default());
            let mut resources = crate::runtime::IoResources::default();
            let sender = crate::tmux_transport::test_support::closed_sender(&mut peers, &mut resources);
            let peer_id = sender.id();

            // When
            let key = server_client_create_inner(clients, || (sender, (0, 0)));

            // Then
            let held = clients.with_clients(|clients| {
                clients
                    .client(key)
                    .and_then(Client::peer_id)
            });
            assert_eq!(held, Some(peer_id), "the client does not hold its peer");
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1), "owner pin missing");
            assert_eq!(
                clients.with_clients(|clients| clients.client_keys()),
                [key],
                "the new client is not in dispatch order"
            );
        }
    }
}
