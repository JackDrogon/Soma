use super::*;
use jiff::Timestamp;

/// Registers the inherited socket as a nonblocking peer before creating its client state.
pub(crate) fn create_client_from_fd(
    core: &CoreState,
    fd: OwnedFd,
    driver: &mut crate::app::driver::RoleDriver,
) -> ClientKey {
    let stream = std::os::unix::net::UnixStream::from(fd);
    stream
        .set_nonblocking(true)
        .unwrap_or_else(|error| crate::fatal!(error, "set peer nonblocking"));
    let stream = tokio::net::UnixStream::from_std(stream)
        .unwrap_or_else(|error| crate::fatal!(error, "register peer stream"));
    create_client(core, crate::ipc::owned::AcceptedConnection::new(stream), driver)
}

/// Creates a client for an accepted socket; the role owns both until deferred teardown completes.
pub(crate) fn create_client(
    core: &CoreState,
    connection: crate::ipc::owned::AcceptedConnection,
    driver: &mut crate::app::driver::RoleDriver,
) -> ClientKey {
    server_client_create_inner(core, |client_key| {
        let dispatch = PeerDispatch::ServerClient(client_key);
        let peer = Process::add_peer(connection, dispatch, &mut driver.io_context());
        let credentials = driver
            .process_mut()
            .peer(peer.id())
            .expect("new client peer disappeared")
            .credential_ids();
        (peer, credentials)
    })
}

fn server_client_create_inner(
    core: &CoreState,
    add_peer: impl FnOnce(ClientKey) -> (PeerSender, (u32, u32)),
) -> ClientKey {
    let client_key = core.with_registry_mut(|registry| registry.insert_client(Box::new(Client::empty())));
    let [repeat_order, click_order, exit_order, overlay_order] = [(); 4].map(|()| core.new_deadline_order());
    let [status_order, message_order, format_cycle_order] = [(); 3].map(|()| core.new_deadline_order());
    let (peer, (peer_uid, peer_gid)) = add_peer(client_key);
    let creation_time = Timestamp::now();
    let key_table = KeyTableRef::lookup(core, b"root", true).expect("root key table should exist");
    core.with_registry_mut(|registry| {
        let client = registry
            .client_mut(client_key)
            .expect("new client disappeared");
        client.set_registry_identity(core.handle(), client_key);
        client.repeat_deadline_order = Some(repeat_order);
        client.click_deadline_order = Some(click_order);
        client.exit_deadline_order = Some(exit_order);
        client.overlay_deadline_order = Some(overlay_order);
        client.status_deadline_order = Some(status_order);
        client.message_deadline_order = Some(message_order);
        client.format_cycle_deadline_order = Some(format_cycle_order);
        client.peer = Some(peer);
        client.peer_uid = peer_uid;
        client.peer_gid = peer_gid;
        client.creation_time = creation_time;
        client.touch_activity(client.creation_time());
        client.forget_fd();
        client.theme_colours = [Colour::Default; ThemeColour::COUNT];
        client.theme = ClientTheme::THEME_UNKNOWN;
        client.set_focused(true);
        client.set_key_table(key_table);
        let width = client
            .tty()
            .size()
            .width;
        client
            .status_line_mut()
            .init(core, width);
        crate::log_debug!("new client {client:p}");
    });
    client_key
}

#[cfg(test)]
mod tests {
    use super::*;

    mod creation {
        use super::*;
        use std::cell::Cell;
        use std::panic::{AssertUnwindSafe, catch_unwind};

        /// Given an inherited blocking socket, when registered, then it becomes nonblocking and owns a client pin.
        #[test]
        fn inherited_socket_becomes_a_nonblocking_client_peer() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let definition = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
            core.global_options()
                .borrow_mut()
                .set_default(&core, definition);
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let (stream, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
            let observed = stream
                .try_clone()
                .unwrap();
            assert!(
                !rustix::fs::fcntl_getfl(&observed)
                    .unwrap()
                    .contains(rustix::fs::OFlags::NONBLOCK)
            );
            // When
            let key = create_client_from_fd(&core, stream.into(), &mut driver);
            // Then
            assert!(
                rustix::fs::fcntl_getfl(&observed)
                    .unwrap()
                    .contains(rustix::fs::OFlags::NONBLOCK)
            );
            assert_eq!(core.with_registry(|registry| registry.client_pins(key)), Some(1));
            assert!(core.with_registry(|registry| {
                registry
                    .client(key)
                    .is_some()
            }));
        }

        /// Given a peer factory, when a client is created, then identity is published before peer registration.
        #[test]
        fn identity_precedes_peer_registration() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let registered = Cell::new(None);

            // When
            let result = catch_unwind(AssertUnwindSafe(|| {
                server_client_create_inner(&core, |key| {
                    assert!(
                        core.with_registry(|registry| registry
                            .client(key)
                            .is_some()),
                        "peer saw no client"
                    );
                    registered.set(Some(key));
                    panic!("stop before registering a real peer");
                });
            }));

            // Then
            assert!(result.is_err(), "fixture unexpectedly registered a real peer");
            let key = registered
                .get()
                .expect("peer registration did not run");
            assert_eq!(core.with_registry(|registry| registry.client_pins(key)), Some(1), "owner pin missing");
            assert_eq!(
                core.with_registry(|registry| registry.client_keys()),
                [key],
                "the registered client must already be in dispatch order"
            );
        }
    }

    mod opening {
        use super::*;
        use crate::error::Message;

        /// Given a control client without a terminal, when opened, then no terminal is required.
        #[test]
        fn control_clients_skip_terminal_open() {
            // Given
            let mut client = Client::empty();
            client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
            let core = crate::app::core::test_support::test_core();
            let key = core.with_registry_mut(|registry| registry.insert_client(Box::new(client)));

            // When / Then
            ClientView::new(&core, key)
                .open()
                .unwrap();
        }

        /// Given the server's controlling-terminal path, when opened, then the exact rejection bytes survive.
        #[test]
        fn server_terminal_refused() {
            // Given
            let mut client = Client::empty();
            client.ttyname = Some(BString::from("/dev/tty"));
            let core = crate::app::core::test_support::test_core();
            let key = core.with_registry_mut(|registry| registry.insert_client(Box::new(client)));

            // When / Then
            let error = ClientView::new(&core, key)
                .open()
                .unwrap_err();
            assert_eq!(error.message(), b"can't use /dev/tty");
        }
    }

    mod references {
        use super::*;

        /// A detached client with the active-list owner's initial pin and no I/O resources.
        fn retained_client(core: &CoreState) -> ClientKey {
            core.with_registry_mut(|registry| {
                let key = registry.insert_client(Box::new(Client::empty()));
                let client = registry
                    .client_mut(key)
                    .expect("new client disappeared");
                client.set_registry_identity(core.handle(), key);
                assert!(registry.detach_client(key), "new client was not active");
                key
            })
        }

        /// Given a retained client, when its final pin is released, then storage stays live until deferred free.
        #[test]
        fn final_release_queues_reclaim_without_removing_storage() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = retained_client(&core);
            ClientView::new(&core, key).retain();

            // When / Then
            ClientView::new(&core, key).release();
            assert_eq!(core.deferred_free_turn_cutoff(64), 0, "nonfinal release queued reclaim");
            ClientView::new(&core, key).release();
            assert_eq!(core.with_registry(|registry| registry.client_pins(key)), Some(0));
            assert!(
                core.with_registry(|registry| registry
                    .client(key)
                    .is_some()),
                "storage vanished early"
            );
            let mut cutoff = core.deferred_free_turn_cutoff(64);
            assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(key)));
            assert_eq!(core.pop_deferred_free(&mut cutoff), None, "reclaim was queued twice");

            ClientView::new(&core, key).free_deferred();
            assert!(
                core.with_registry(|registry| registry
                    .client(key)
                    .is_none()),
                "reclaim kept storage"
            );
        }

        /// Given a joined control close barrier, when completed, then exactly its owner pin is released.
        #[test]
        fn control_close_releases_only_the_barrier_pin() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = retained_client(&core);
            core.with_registry_mut(|registry| {
                registry
                    .pin_client(key)
                    .expect("extra pin failed");
                let client = registry
                    .client_mut(key)
                    .expect("client disappeared");
                client.apply_flags(ClientFlags::CONTROL | ClientFlags::DEAD, ClientFlags::empty());
                client.teardown_started = true;
            });

            // When
            ClientView::new(&core, key).control_closed();

            // Then
            assert_eq!(core.with_registry(|registry| registry.client_pins(key)), Some(1));
            assert_eq!(core.deferred_free_turn_cutoff(64), 0, "barrier release reclaimed a retained client");
        }
    }
}
