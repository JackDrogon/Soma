use super::*;

pub(super) type ClientMessageResult = Result<(), InvalidClientMessage>;

/// Dispatches a peer frame by retained client identity, releasing all state borrows before effects.
pub(crate) fn server_client_dispatch(
    key: ClientKey,
    message: Option<&mut PeerMessage>,
    driver: &mut crate::app::driver::RoleDriver,
) {
    let dead = driver
        .io_context()
        .core()
        .with_registry(|registry| {
            registry
                .client(key)
                .expect("live peer client is no longer registered")
                .flags
                .contains(ClientFlags::DEAD)
        });
    if dead {
        return;
    }
    let Some(message) = message else {
        server_client_lost(
            driver
                .io_context()
                .core(),
            key,
        );
        return;
    };
    let file_scope = FileScope::Client(key);
    let header = message.header();
    let payload_is_empty = message
        .payload()
        .is_empty();
    let message_type = MessageType(header.message_type);
    let result = match message_type {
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
            let mut io = driver.io_context();
            ClientIdentify::new(io.core(), key).dispatch(message, &mut io)
        }
        _ => {
            let core = driver
                .io_context()
                .core();
            let client = ClientView::new(core, key);
            match message_type {
                MessageType::MSG_COMMAND => server_client_dispatch_command(core, key, message),
                MessageType::MSG_RESIZE => {
                    if !payload_is_empty {
                        Err(InvalidClientMessage)
                    } else {
                        let (flags, old_width, old_height) = client.read(|client| {
                            (
                                client.flags,
                                client
                                    .tty
                                    .width,
                                client
                                    .tty
                                    .height,
                            )
                        });
                        if flags.contains(ClientFlags::CONTROL) {
                            return;
                        }
                        Client::update_latest(core, key);
                        TtyClient::new(core, key).resize();
                        TtyClient::new(core, key).repeat_requests(false);
                        recalculate_sizes(core);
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
                            server_client_fire_resized(core, key, old_width, old_height);
                        }
                        Ok(())
                    }
                }
                MessageType::MSG_EXITING => {
                    if !payload_is_empty {
                        Err(InvalidClientMessage)
                    } else {
                        client.set_session(None);
                        recalculate_sizes(core);
                        let terminal = client.read(|client| {
                            client
                                .flags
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
                        Err(InvalidClientMessage)
                    } else {
                        let session = core.with_registry_mut(|registry| {
                            let session = registry
                                .client_session(key)
                                .and_then(|session| session.key);
                            let client = registry
                                .client_mut(key)
                                .expect("waking client disappeared");
                            if !client
                                .flags
                                .contains(ClientFlags::SUSPENDED)
                            {
                                return None;
                            }
                            client
                                .flags
                                .remove(ClientFlags::SUSPENDED);
                            if client.fd == -1 {
                                return None;
                            }
                            let session = session?;
                            let now = crate::mux::session::SessionTime::now();
                            client.activity_time = now.into();
                            client
                                .tty
                                .request_start();
                            client.request_redraw();
                            Some((session, now))
                        });
                        if let Some((session_key, now)) = session {
                            recalculate_sizes(core);
                            core.sessions()
                                .update_activity(session_key, Some(now));
                        }
                        Ok(())
                    }
                }
                MessageType::MSG_SHELL => {
                    if !payload_is_empty {
                        Err(InvalidClientMessage)
                    } else {
                        Client::dispatch_shell(core, key);
                        Ok(())
                    }
                }
                MessageType::MSG_WRITE_READY => {
                    file_write_ready(core, file_scope, message).map_err(|_| InvalidClientMessage)
                }
                MessageType::MSG_WRITE_DONE => {
                    file_write_done(core, file_scope, message).map_err(|_| InvalidClientMessage)
                }
                MessageType::MSG_READ => {
                    file_read_data(core, file_scope, message).map_err(|_| InvalidClientMessage)
                }
                MessageType::MSG_READ_DONE => {
                    file_read_done(core, file_scope, message).map_err(|_| InvalidClientMessage)
                }
                _ => Ok(()),
            }
        }
    };
    if result.is_ok() {
        return;
    }
    let core = driver
        .io_context()
        .core();
    let peer_id = core.with_registry(|registry| {
        let client = registry
            .client(key)
            .expect("invalid-message client disappeared");
        crate::log_debug!("client {client:p} invalid message type {}", header.message_type);
        client
            .peer_id()
            .expect("live client is missing its peer")
    });
    core.server_state()
        .with_process(|process| proc_kill_peer(process, peer_id));
}

#[cfg(test)]
mod tests {
    use super::*;

    mod dispatch {
        use super::*;

        /// Given a dead client, when its peer ends, then dispatch does not start teardown a second time.
        #[test]
        fn dead_clients_ignore_peer_end() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let mut driver = crate::app::driver::RoleDriver::start(crate::app::core::test_core()).unwrap();
            let key = crate::control::test_support::queued_client(
                driver
                    .io_context()
                    .core(),
            );
            driver
                .io_context()
                .core()
                .with_registry_mut(|registry| {
                    let client = registry
                        .client_mut(key)
                        .unwrap();
                    client
                        .flags
                        .insert(ClientFlags::DEAD);
                });

            // When
            server_client_dispatch(key, None, &mut driver);

            // Then
            assert!(
                !driver
                    .io_context()
                    .core()
                    .with_registry(|registry| {
                        registry
                            .client(key)
                            .unwrap()
                            .teardown_started
                    }),
                "peer end restarted teardown"
            );
        }
    }
}
