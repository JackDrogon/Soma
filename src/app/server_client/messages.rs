use super::*;

pub(super) type ClientMessageResult = crate::error::Result<()>;

/// Dispatches a peer frame by retained client identity, releasing all state borrows before effects.
pub(crate) fn server_client_dispatch(
    key: ClientKey,
    message: Option<&mut PeerMessage>,
    driver: &mut crate::app::driver::RoleDriver,
) {
    let mut io = driver.io_context();
    let core = io.core();
    let client = ClientView::new(core, key);
    if client.read(|client| {
        client
            .flags()
            .contains(ClientFlags::DEAD)
    }) {
        return;
    }
    let Some(message) = message else {
        client.lost();
        return;
    };
    let file_scope = FileScope::Client(key);
    let header = message.header();
    let payload_is_empty = message
        .payload()
        .is_empty();
    let Ok(message_type) = MessageType::try_from(header.message_type) else {
        return;
    };
    let result =
        match message_type {
            MessageType::MSG_IDENTIFY_CLIENTPID
            | MessageType::MSG_IDENTIFY_CWD
            | MessageType::MSG_IDENTIFY_ENVIRON
            | MessageType::MSG_IDENTIFY_FEATURES
            | MessageType::MSG_IDENTIFY_FLAGS
            | MessageType::MSG_IDENTIFY_LONGFLAGS
            | MessageType::MSG_IDENTIFY_STDIN
            | MessageType::MSG_IDENTIFY_STDOUT
            | MessageType::MSG_IDENTIFY_TERM
            | MessageType::MSG_IDENTIFY_TERMINFO
            | MessageType::MSG_IDENTIFY_TTYNAME
            | MessageType::MSG_IDENTIFY_DONE => {
                ClientIdentify::new(core, key).dispatch(message_type, message, &mut io)
            }
            MessageType::MSG_COMMAND => server_client_dispatch_command(core, key, message),
            MessageType::MSG_RESIZE => {
                if !payload_is_empty {
                    Err(IpcError::ClientMessageInvalid.into())
                } else {
                    let (flags, old_width, old_height) = client.read(|client| {
                        let size = client
                            .tty()
                            .size();
                        (client.flags(), size.width, size.height)
                    });
                    if flags.contains(ClientFlags::CONTROL) {
                        return;
                    }
                    Client::update_latest(core, key);
                    TtyClient::new(core, key).resize(io.resources());
                    TtyClient::new(core, key).repeat_requests(false);
                    WindowResizes::new(core).recalculate_all(false);
                    if client.read(Client::has_overlay) {
                        PopupState::resize(core, key);
                    }
                    let attached = core.with_registry_mut(|registry| {
                        let attached = registry
                            .client_session(key)
                            .is_some();
                        if let Some(client) = registry.client_mut(key) {
                            client.request_redraw();
                        }
                        attached
                    });
                    if attached {
                        client.fire_resized(old_width, old_height);
                    }
                    Ok(())
                }
            }
            MessageType::MSG_EXITING => {
                if !payload_is_empty {
                    Err(IpcError::ClientMessageInvalid.into())
                } else {
                    client.set_session(None);
                    WindowResizes::new(core).recalculate_all(false);
                    let terminal = client.read(|client| {
                        client
                            .flags()
                            .contains(ClientFlags::TERMINAL)
                    });
                    if terminal {
                        TtyClient::new(core, key).close();
                    } else {
                        let _ = client.send(MessageType::MSG_EXITED, &[]);
                    }
                    Ok(())
                }
            }
            MessageType::MSG_WAKEUP | MessageType::MSG_UNLOCK => {
                if !payload_is_empty {
                    Err(IpcError::ClientMessageInvalid.into())
                } else {
                    let session = core.with_registry_mut(|registry| {
                        let session = registry
                            .client_session(key)
                            .and_then(|session| session.key());
                        let client = registry
                            .client_mut(key)
                            .expect("waking client disappeared");
                        if !client
                            .flags()
                            .contains(ClientFlags::SUSPENDED)
                        {
                            return None;
                        }
                        client.resume();
                        client.fd()?;
                        let session = session?;
                        let now = crate::mux::session::SessionTime::now();
                        client.touch_activity(now);
                        client
                            .tty_mut()
                            .request_start();
                        client.request_redraw();
                        Some((session, now))
                    });
                    if let Some((session_key, now)) = session {
                        WindowResizes::new(core).recalculate_all(false);
                        core.sessions()
                            .update_activity(session_key, Some(now));
                    }
                    Ok(())
                }
            }
            MessageType::MSG_SHELL => {
                if !payload_is_empty {
                    Err(IpcError::ClientMessageInvalid.into())
                } else {
                    Client::dispatch_shell(core, key, io.process());
                    Ok(())
                }
            }
            MessageType::MSG_WRITE_READY => file_write_ready(core, file_scope, message)
                .map_err(|_| Error::from(IpcError::ClientMessageInvalid)),
            MessageType::MSG_WRITE_DONE => file_write_done(core, file_scope, message)
                .map_err(|_| Error::from(IpcError::ClientMessageInvalid)),
            MessageType::MSG_READ => file_read_data(core, file_scope, message)
                .map_err(|_| Error::from(IpcError::ClientMessageInvalid)),
            MessageType::MSG_READ_DONE => file_read_done(core, file_scope, message)
                .map_err(|_| Error::from(IpcError::ClientMessageInvalid)),
            _ => Ok(()),
        };
    if result.is_ok() {
        return;
    }
    let peer_id = client.read(|client| {
        crate::log_debug!("client {client:p} invalid message type {}", header.message_type);
        client
            .peer_id()
            .expect("live client is missing its peer")
    });
    driver
        .process_mut()
        .kill_peer(peer_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    mod dispatch {
        use super::*;
        use crate::ipc::codec::WIRE_HEADER_LEN;
        use crate::ipc::owned::PeerMessageHeader;
        use crate::process::proc::PROTOCOL_VERSION;

        fn wire_message(message_type: u32, payload: &[u8]) -> PeerMessage {
            PeerMessage::new(
                PeerMessageHeader {
                    message_type,
                    encoded_len: (WIRE_HEADER_LEN + payload.len()) as u32,
                    peer_id: PROTOCOL_VERSION,
                    process_id: 0,
                },
                payload,
                None,
            )
        }

        /// Given a live client, when unknown wire types arrive, then no fields or client lifetime change.
        #[test]
        fn unknown_types_leave_the_client_registered_and_unchanged() {
            // Given
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let key = test_support::register_test_client(&core, b"wire-client");

            // When
            for wire in [0, 12, 103, 113, 199, 203, 219, 299, 309, u32::MAX] {
                server_client_dispatch(key, Some(&mut wire_message(wire, b"ignored-\xff")), &mut driver);
            }

            // Then
            core.with_registry(|registry| {
                let client = registry
                    .client(key)
                    .unwrap();
                assert_eq!(client.flags(), ClientFlags::empty());
                assert_eq!(client.name(), b"wire-client");
                assert_eq!(client.term_name(), None);
                assert_eq!(client.session_key(), None);
            });
        }

        /// Given a live client, when identify wire number 101 arrives, then terminal bytes reach its state.
        #[test]
        fn identify_wire_type_routes_raw_terminal_bytes() {
            // Given
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let key = test_support::register_test_client(&core, b"wire-client");

            // When
            server_client_dispatch(key, Some(&mut wire_message(101, b"term-\xff\0")), &mut driver);

            // Then
            core.with_registry(|registry| {
                assert_eq!(
                    registry
                        .client(key)
                        .unwrap()
                        .term_name(),
                    Some(BStr::new(b"term-\xff"))
                );
            });
        }

        /// Given command wire number 200 with too few arguments, when dispatched, then its error is queued.
        #[test]
        fn command_wire_type_keeps_argument_error_handling() {
            // Given
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            core.global_options()
                .borrow_mut()
                .set_default(&core, crate::config::options::OptionDef::find(b"message-limit").unwrap());
            let key = test_support::register_test_client(&core, b"wire-client");
            let mut payload = 2_i32
                .to_ne_bytes()
                .to_vec();
            payload.extend_from_slice(b"only-one\0");

            // When
            server_client_dispatch(key, Some(&mut wire_message(200, &payload)), &mut driver);

            // Then
            assert_eq!(crate::command::cmd_queue::cmdq_next(Some(key), &mut driver.io_context()), 1);
            assert!(ClientView::new(&core, key).read(|client| {
                client
                    .flags()
                    .contains(ClientFlags::EXIT)
            }));
        }

        /// Given a session-attached client, when exiting wire number 205 arrives, then the session is released.
        #[test]
        fn exiting_wire_type_releases_the_client_session() {
            // Given
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            core.global_session_options()
                .borrow_mut()
                .set_default(&core, crate::config::options::OptionDef::find(b"destroy-unattached").unwrap());
            let session = test_support::session(&core, b"wire-session");
            let key = test_support::register_test_client_with_session(&core, b"wire-client", session);

            // When
            server_client_dispatch(key, Some(&mut wire_message(205, &[])), &mut driver);

            // Then
            assert_eq!(ClientView::new(&core, key).read(Client::session_key), None);
        }

        /// Given a dead client, when its peer ends, then dispatch does not start teardown a second time.
        #[test]
        fn dead_clients_ignore_peer_end() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let mut driver =
                crate::app::driver::RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
            let key = crate::control::test_support::queued_client(
                driver
                    .io_context()
                    .core(),
            );
            let core = driver
                .io_context()
                .core();
            let active_before = core.with_registry(|registry| registry.client_keys());
            let peer_before = ClientView::new(core, key).read(|client| client.peer_id());
            driver
                .io_context()
                .core()
                .with_registry_mut(|registry| {
                    let client = registry
                        .client_mut(key)
                        .unwrap();
                    client.mark_dead();
                });

            // When
            server_client_dispatch(key, None, &mut driver);

            // Then
            let core = driver
                .io_context()
                .core();
            assert_eq!(
                core.with_registry(|registry| registry.client_keys()),
                active_before,
                "peer end detached the already-dead client"
            );
            assert_eq!(
                ClientView::new(core, key).read(|client| client.peer_id()),
                peer_before,
                "peer end discarded the already-dead client's peer"
            );
        }
    }
}
