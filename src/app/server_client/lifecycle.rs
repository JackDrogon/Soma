use super::*;
use std::os::fd::AsFd;

/// Registers the inherited socket as a nonblocking peer before creating its client state.
pub(crate) fn create_client_from_fd(
    core: &CoreState,
    fd: OwnedFd,
    driver: &mut crate::app::driver::RoleDriver,
) -> ClientKey {
    let stream = std::os::unix::net::UnixStream::from(fd);
    stream
        .set_nonblocking(true)
        .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::last(), "set peer nonblocking"));
    let stream = tokio::net::UnixStream::from_std(stream)
        .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::last(), "register peer stream"));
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
        core.server_state()
            .with_process(|process| proc_add_peer_connection(process, connection, dispatch, driver))
    })
}

fn server_client_create_inner(core: &CoreState, add_peer: impl FnOnce(ClientKey) -> PeerId) -> ClientKey {
    let client_key = core
        .with_registry_mut(|registry| registry.try_insert_client(Box::new(Client::empty())))
        .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    let [repeat_order, click_order, exit_order, overlay_order] = [(); 4].map(|()| {
        core.allocate_deadline_order()
            .unwrap_or_else(|_| crate::fatalx!("client deadline order allocation failed"))
    });
    let [status_order, message_order, format_cycle_order] = [(); 3].map(|()| {
        core.allocate_deadline_order()
            .unwrap_or_else(|_| crate::fatalx!("client deadline order allocation failed"))
    });
    let peer = add_peer(client_key);
    let creation_time = rustix::time::clock_gettime(rustix::time::ClockId::Realtime);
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
        client.creation_time = timeval {
            tv_sec: creation_time.tv_sec,
            tv_usec: creation_time.tv_nsec / 1_000,
        };
        client.activity_time = client.creation_time;
        client.fd = -1;
        client.theme_colours = [Colour::Default; ThemeColour::COUNT];
        client.theme = ClientTheme::THEME_UNKNOWN;
        client
            .flags
            .insert(ClientFlags::FOCUSED);
        client.set_key_table(key_table);
        status_init(core, client);
        crate::log_debug!("new client {client:p}");
    });
    client_key
}

/// Opens the client's terminal, preserving tmux's raw-byte failure text.
pub fn server_client_open(core: &CoreState, key: ClientKey) -> Result<(), BString> {
    let (flags, tty_name) = core.with_registry(|registry| {
        let client = registry
            .client(key)
            .expect("opening client disappeared");
        (client.flags, BString::from(client.tty_name()))
    });
    if flags.intersects(ClientFlags::CONTROL) {
        return Ok(());
    }
    let default_tty = _PATH_TTY.map(|byte| byte as u8);
    let mut is_server_terminal = tty_name.as_slice() == c_string_bytes(&default_tty);
    if !is_server_terminal {
        let (stdin, stdout, stderr) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
        for descriptor in [stdin.as_fd(), stdout.as_fd(), stderr.as_fd()] {
            if !nix::unistd::isatty(descriptor).unwrap_or(false) {
                continue;
            }
            if let Ok(system_tty_name) = nix::unistd::ttyname(descriptor)
                && tty_name.as_slice()
                    == system_tty_name
                        .as_os_str()
                        .as_encoded_bytes()
            {
                is_server_terminal = true;
                break;
            }
        }
    }
    if is_server_terminal {
        let mut message = BString::from("can't use ");
        message.extend_from_slice(&tty_name);
        return Err(message);
    }
    if !flags.contains(ClientFlags::TERMINAL) {
        return Err(BString::from("not a terminal"));
    }
    TtyClient::new(core, key).open()
}

pub fn server_client_lost(core: &CoreState, client_key: ClientKey) {
    let terminal_is_open = core.with_registry_mut(|registry| {
        let client = registry
            .client_mut(client_key)
            .expect("lost client disappeared");
        let open = client
            .flags
            .contains(ClientFlags::TERMINAL)
            && client
                .tty
                .native
                .lifecycle
                != crate::terminal::tty::TtyNativeLifecycle::Closed;
        if open {
            client
                .flags
                .insert(ClientFlags::DEAD);
        }
        open
    });
    if terminal_is_open {
        TtyClient::new(core, client_key).free();
        return;
    }
    server_client_lost_finish(core, client_key);
}

pub(super) fn server_client_lost_finish(core: &CoreState, client_key: ClientKey) {
    let client = ClientView::new(core, client_key);
    let started = client.update(|client| {
        if client.teardown_started {
            return false;
        }
        client.teardown_started = true;
        client
            .flags
            .insert(ClientFlags::DEAD);
        true
    });
    if !started {
        return;
    }
    if core.cfg_client() == Some(client_key) {
        core.set_cfg_client(None);
    }
    core.remove_deadline_owner(DeadlineOwner::Client(client_key));
    server_client_clear_overlay(core, client_key);
    core.status_line()
        .clear_prompt(client_key);
    client.update(status_message_clear);
    for file in file_keys(core, FileScope::Client(client_key)) {
        file_fire_done(core, file, Err(nix::errno::Errno::EINTR));
    }
    assert!(
        core.with_registry_mut(|registry| registry.detach_client(client_key)),
        "lost client missing from active order"
    );
    let attached = client.read(|client| {
        crate::log_debug!("lost client {client:p}");
        client
            .flags
            .contains(ClientFlags::ATTACHED)
    });
    if attached {
        Client::attached_lost(core, client_key);
        Events::new(core).fire(Notification::ClientDetached(NotificationData::for_client(core, client_key)));
    }
    let notify_closed = client.read(|client| {
        client
            .name
            .is_some()
            && client
                .flags
                .intersects(ClientFlags::CONTROL | ClientFlags::TERMINAL)
    });
    if notify_closed {
        Events::new(core).fire(Notification::ClientClosed(NotificationData::for_client(core, client_key)));
    }
    let flags = client.read(|client| client.flags);
    if flags.contains(ClientFlags::CONTROL) {
        core.control_clients()
            .context(client_key)
            .stop();
    }
    let terminal = client.read(|client| {
        client
            .flags
            .contains(ClientFlags::TERMINAL)
    });
    if terminal {
        TtyClient::new(core, client_key).free();
    }
    client.update(|client| {
        client.ttyname = None;
        client
            .clipboard_panes
            .clear();
        client.term_name = None;
        client.term_type = None;
        client
            .term_caps
            .clear();
        status_free(client);
    });
    input_cancel_requests(core, client_key);
    client.update(|client| {
        client.title = None;
        client.path = None;
        client.cwd = None;
        client
            .exit_session
            .clear();
        client.exit_message = None;
        client.clear_key_table();
        client.message_string = None;
    });
    format_lost_client(core, client_key);
    let peer_id = client.update(|client| {
        client.environ = Environment::default();
        client
            .peer
            .take()
            .expect("live client is missing its peer")
    });
    core.server_state()
        .with_process(|process| proc_remove_peer(process, peer_id));
    // An identified control client releases its owner pin at the endpoint close barrier.
    // An incomplete identify has no barrier and releases the owner here.
    let has_barrier = client.update(|client| {
        if client
            .control_state
            .is_some()
        {
            return true;
        }
        client
            .identified()
            .stdin = None;
        client
            .identified()
            .stdout = None;
        false
    });
    if !has_barrier {
        server_client_unref(core, client_key);
    }
    recalculate_sizes(core);
    crate::app::server_actions::ServerActions::new(core).check_unattached();
    crate::app::server_socket::ServerSocket::new(core).update();
}

/// Release the active-list owner's client reference after the control endpoint
/// join set and terminal fences have completed. The model registration remains
/// valid until the final reference queues its typed deferred free.
pub(crate) fn server_client_control_closed(core: &CoreState, key: ClientKey) {
    core.with_registry_mut(|registry| {
        let client_ref = registry
            .client_mut(key)
            .expect("closing control client disappeared");
        assert!(
            client_ref
                .flags
                .contains(ClientFlags::CONTROL)
        );
        assert!(client_ref.teardown_started);
        assert!(
            client_ref
                .control_state
                .is_none()
        );
        assert!(
            client_ref
                .identified()
                .stdin
                .is_none()
        );
        assert!(
            client_ref
                .identified()
                .stdout
                .is_none()
        );
    });
    server_client_unref(core, key);
}

/// Retains client storage through a reentrant or deferred operation.
pub(crate) fn server_client_add_ref(core: &CoreState, client: ClientKey) {
    core.with_registry_mut(|registry| registry.pin_client(client))
        .unwrap_or_else(|_| crate::fatalx!("failed to pin client"));
}

#[cfg(test)]
pub(crate) fn server_client_reference_count(core: &CoreState, client: ClientKey) -> usize {
    core.with_registry(|registry| registry.client_pins(client))
        .expect("client model registration missing")
}

pub fn server_client_unref(core: &CoreState, client_key: ClientKey) {
    let remaining = core
        .with_registry_mut(|registry| {
            let references = registry
                .client_pins(client_key)
                .expect("client model registration missing");
            let client = registry
                .client(client_key)
                .expect("retained client disappeared");
            crate::log_debug!("unref client {client:p} ({references} references)");
            registry.unpin_client(client_key)
        })
        .unwrap_or_else(|_| crate::fatalx!("failed to unpin client"));
    if remaining == 0 {
        core.try_defer_free(DeferredFree::Client(client_key))
            .unwrap_or_else(|_| crate::fatalx!("client deferred free queue is full"));
    }
}

pub(crate) fn server_client_free_deferred(core: &CoreState, client_key: ClientKey) {
    let redraw_scene = core.with_registry_mut(|registry| {
        let references = registry
            .client_pins(client_key)
            .expect("client model registration missing");
        let client = registry
            .client_mut(client_key)
            .expect("deferred client disappeared");
        crate::log_debug!("free client {client:p} ({references} references)");
        client
            .redraw_scene
            .take()
    });
    drop(redraw_scene);
    core.with_command_state(|state| state.remove_client_queue(client_key));
    let owner = core.with_registry_mut(|registry| registry.remove_client(client_key));
    if let Some(mut owner) = owner {
        owner.core_handle = None;
        owner.model_key = None;
        drop(owner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod nesting {
        use super::*;

        /// Given a raw-byte tty shared with a pane, when nesting is checked, then only indexed panes count.
        #[test]
        fn a_matching_indexed_pane_requires_nonempty_tmux() {
            // Given
            let core = crate::app::core::test_core();
            let key = crate::control::test_support::queued_client(&core);
            let client = ClientView::new(&core, key);
            client.update(|client| client.ttyname = Some(BString::from(b"/dev/pts/\xff")));
            let pane = core.with_registry_mut(|registry| {
                let mut pane = Box::new(Pane::empty());
                pane.id = registry.allocate_pane_id();
                pane.tty = BString::from(b"/dev/pts/\xff");
                let key = registry
                    .try_insert_pane(pane)
                    .unwrap_or_else(|_| panic!("test pane registry is full"));
                registry.index_pane(key);
                key
            });

            // When / Then
            assert!(!client.is_nested(), "matching tty without TMUX was nested");
            client.update(|client| {
                client
                    .environ
                    .set(b"TMUX", b"socket,42,0", false)
            });
            assert!(client.is_nested(), "matching raw tty was not nested");
            client.update(|client| {
                client
                    .environ
                    .set(b"TMUX", b"", false)
            });
            assert!(!client.is_nested(), "empty TMUX was nested");
            client.update(|client| {
                client
                    .environ
                    .set(b"TMUX", b"socket,42,0", false)
            });
            core.with_registry_mut(|registry| registry.detach_pane_index(pane));
            assert!(!client.is_nested(), "detached pane storage was nested");
        }

        /// Given missing, cleared, empty and nonempty TMUX values without a matching pane, then none is nested.
        #[test]
        fn environment_alone_does_not_imply_a_nested_client() {
            // Given
            let core = crate::app::core::test_core();
            let key = crate::control::test_support::queued_client(&core);
            let client = ClientView::new(&core, key);
            client.update(|client| client.ttyname = Some(BString::from(b"/dev/pts/\xff")));

            // When / Then
            assert!(!client.is_nested(), "missing TMUX was nested");
            client.update(|client| {
                client
                    .environ
                    .clear(b"TMUX")
            });
            assert!(!client.is_nested(), "cleared TMUX was nested");
            for value in [b"".as_slice(), b"socket,42,0"] {
                client.update(|client| {
                    client
                        .environ
                        .set(b"TMUX", value, false)
                });
                assert!(!client.is_nested(), "TMUX {value:?} was nested without a pane");
            }
        }
    }

    mod creation {
        use super::*;
        use std::cell::Cell;
        use std::panic::{AssertUnwindSafe, catch_unwind};

        /// Given a peer factory, when a client is created, then identity is published before peer registration.
        #[test]
        fn identity_precedes_peer_registration() {
            // Given
            let core = crate::app::core::test_core();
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
        }
    }

    mod opening {
        use super::*;

        /// Given a control client without a terminal, when opened, then no terminal is required.
        #[test]
        fn control_clients_skip_terminal_open() {
            // Given
            let mut client = Client::empty();
            client.flags = ClientFlags::CONTROL;
            let core = crate::app::core::test_core();
            let key = core.with_registry_mut(|registry| {
                registry
                    .try_insert_client(Box::new(client))
                    .unwrap_or_else(|_| panic!("test client registry is full"))
            });

            // When / Then
            assert_eq!(server_client_open(&core, key), Ok(()));
        }

        /// Given the server's controlling-terminal path, when opened, then the exact rejection bytes survive.
        #[test]
        fn controlling_terminal_is_rejected_before_terminal_flags() {
            // Given
            let mut client = Client::empty();
            client.ttyname = Some(BString::from("/dev/tty"));
            let core = crate::app::core::test_core();
            let key = core.with_registry_mut(|registry| {
                registry
                    .try_insert_client(Box::new(client))
                    .unwrap_or_else(|_| panic!("test client registry is full"))
            });

            // When / Then
            assert_eq!(server_client_open(&core, key), Err(BString::from("can't use /dev/tty")),);
        }
    }

    mod references {
        use super::*;

        /// A detached client with the active-list owner's initial pin and no I/O resources.
        fn retained_client(core: &CoreState) -> ClientKey {
            core.with_registry_mut(|registry| {
                let key = registry
                    .try_insert_client(Box::new(Client::empty()))
                    .unwrap_or_else(|_| panic!("client insertion failed"));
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
            let core = crate::app::core::test_core();
            let key = retained_client(&core);
            core.with_registry_mut(|registry| registry.pin_client(key))
                .expect("extra pin failed");

            // When / Then
            server_client_unref(&core, key);
            assert_eq!(core.deferred_free_turn_cutoff(64), 0, "nonfinal release queued reclaim");
            server_client_unref(&core, key);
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

            server_client_free_deferred(&core, key);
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
            let core = crate::app::core::test_core();
            let key = retained_client(&core);
            core.with_registry_mut(|registry| {
                registry
                    .pin_client(key)
                    .expect("extra pin failed");
                let client = registry
                    .client_mut(key)
                    .expect("client disappeared");
                client.flags = ClientFlags::CONTROL | ClientFlags::DEAD;
                client.teardown_started = true;
            });

            // When
            server_client_control_closed(&core, key);

            // Then
            assert_eq!(core.with_registry(|registry| registry.client_pins(key)), Some(1));
            assert_eq!(core.deferred_free_turn_cutoff(64), 0, "barrier release reclaimed a retained client");
        }
    }
}
