use super::*;
use crate::app::driver::IoContext;

/// Identification commits client fields separately from descriptor registration and notifications.
pub(super) struct ClientIdentify<'a> {
    client: ClientView<'a>,
}

impl<'a> ClientIdentify<'a> {
    pub(super) fn new(core: &'a CoreState, key: ClientKey) -> Self {
        Self {
            client: ClientView::new(core, key),
        }
    }

    /// Applies one identify frame; malformed payloads leave the corresponding field unchanged.
    pub(super) fn dispatch(
        &self,
        message_type: MessageType,
        message: &mut PeerMessage,
        io: &mut IoContext<'_>,
    ) -> ClientMessageResult {
        let client = &self.client;
        let core = client.core;
        let key = client.key;
        if client.read(|client| {
            client
                .flags
                .contains(ClientFlags::IDENTIFIED)
        }) {
            return Err(IpcError::ClientMessageInvalid.into());
        }
        match message_type {
            MessageType::MSG_IDENTIFY_FEATURES => {
                let features = TerminalFeatures::from_bits_retain(message.identify_i32()?);
                let names = tty_get_features(features);
                client.update(|client| {
                    client
                        .term_features
                        .insert(features);
                    crate::log_debug!("client {client:p} IDENTIFY_FEATURES {}", LogBytes(names.as_bytes()));
                });
            }
            MessageType::MSG_IDENTIFY_FLAGS => {
                let flags = message.identify_i32()?;
                client.update(|client| {
                    client
                        .flags
                        .insert(ClientFlags::from_bits_retain(flags as u64));
                    crate::log_debug!("client {client:p} IDENTIFY_FLAGS {flags:#x}");
                });
            }
            MessageType::MSG_IDENTIFY_LONGFLAGS => {
                let flags = message.identify_u64()?;
                client.update(|client| {
                    client
                        .flags
                        .insert(ClientFlags::from_bits_retain(flags));
                    crate::log_debug!("client {client:p} IDENTIFY_LONGFLAGS {flags:#x}");
                });
            }
            MessageType::MSG_IDENTIFY_TERM => {
                let name = message.identify_string()?;
                client.update(|client| {
                    crate::log_debug!("client {client:p} IDENTIFY_TERM {}", LogBytes(&name));
                    client.term_name = Some(name);
                });
            }
            MessageType::MSG_IDENTIFY_TERMINFO => {
                let capability = message.identify_string()?;
                client.update(|client| {
                    crate::log_debug!("client {client:p} IDENTIFY_TERMINFO {}", LogBytes(&capability));
                    client
                        .term_caps
                        .push(capability);
                });
            }
            MessageType::MSG_IDENTIFY_TTYNAME => {
                let name = message.identify_string()?;
                client.update(|client| {
                    crate::log_debug!("client {client:p} IDENTIFY_TTYNAME {}", LogBytes(&name));
                    client.ttyname = Some(name);
                });
            }
            MessageType::MSG_IDENTIFY_CWD => {
                let cwd = message.identify_string()?;
                let path = build_c_string(|writer| writer.bytes(&cwd));
                let accessible = rustix::fs::access(path.as_c_str(), rustix::fs::Access::EXEC_OK).is_ok();
                let home = if accessible {
                    None
                } else {
                    Some(
                        core.home()
                            .unwrap_or_else(|| BString::from("/")),
                    )
                };
                client.update(|client| {
                    crate::log_debug!("client {client:p} IDENTIFY_CWD {}", LogBytes(&cwd));
                    client.cwd = Some(home.unwrap_or(cwd));
                });
            }
            MessageType::MSG_IDENTIFY_STDIN | MessageType::MSG_IDENTIFY_STDOUT => {
                if !message
                    .payload()
                    .is_empty()
                {
                    return Err(IpcError::ClientMessageInvalid.into());
                }
                client.update(|client| {
                    let mut descriptor = None;
                    let fd = message.receive_descriptor(&mut descriptor);
                    if message_type == MessageType::MSG_IDENTIFY_STDIN {
                        client
                            .identified()
                            .replace_stdin(descriptor);
                        crate::log_debug!("client {client:p} IDENTIFY_STDIN {fd}");
                    } else {
                        client
                            .identified()
                            .replace_stdout(descriptor);
                        crate::log_debug!("client {client:p} IDENTIFY_STDOUT {fd}");
                    }
                });
            }
            MessageType::MSG_IDENTIFY_ENVIRON => {
                let entry = message.identify_string()?;
                client.update(|client| {
                    if entry.contains(&b'=') {
                        client
                            .environ
                            .put(&entry, false);
                    }
                    crate::log_debug!("client {client:p} IDENTIFY_ENVIRON {}", LogBytes(&entry));
                });
            }
            MessageType::MSG_IDENTIFY_CLIENTPID => {
                let pid = Pid::from_raw(message.identify_i32()?);
                client.update(|client| {
                    client.pid = pid;
                    crate::log_debug!("client {client:p} IDENTIFY_CLIENTPID {pid}");
                });
            }
            _ => {}
        }
        if message_type != MessageType::MSG_IDENTIFY_DONE {
            return Ok(());
        }

        let control = client.update(|client| {
            client
                .flags
                .insert(ClientFlags::IDENTIFIED);
            if client
                .term_name
                .as_ref()
                .is_none_or(|name| name.is_empty())
            {
                client.term_name = Some(BString::from(b"unknown"));
            }
            let terminal_name = client
                .ttyname
                .clone()
                .filter(|name| !name.is_empty());
            client.identify_name(terminal_name);
            client
                .flags
                .contains(ClientFlags::CONTROL)
        });
        if control {
            core.control_clients()
                .context(key)
                .start();
        } else if let Some(stdin) = client.update(|client| {
            client
                .identified()
                .take_stdin()
        }) {
            let descriptor = stdin.release_ownership();
            let raw_fd = descriptor.as_raw_fd();
            let resource = match io
                .resources_mut()
                .try_register(UnregisteredResource::fd(descriptor), ModelLink::Role)
            {
                Ok(resource) => resource,
                Err(error) => {
                    drop(error.into_resource());
                    return Err(IpcError::ClientMessageInvalid.into());
                }
            };
            let source = io
                .resources()
                .source(resource)
                .expect("new TTY root has no epoch");
            let progress = io
                .resources()
                .transport_progress(resource)
                .expect("new TTY root has no transport progress");
            let descriptor = io
                .resources()
                .descriptor(resource)
                .expect("new TTY root has no descriptor");
            let initialized = client.update(|client| {
                client.fd = Some(raw_fd);
                let native = client
                    .tty_mut()
                    .native_mut();
                native.register(source, progress);
                client
                    .tty
                    .initialize_from_fd(descriptor)
                    .is_ok()
            });
            if initialized {
                TtyClient::new(core, key).resize(io.resources());
                client.update(|client| {
                    client
                        .flags
                        .insert(ClientFlags::TERMINAL)
                });
            } else {
                let _ = io
                    .resources_mut()
                    .begin_quiesce(resource, crate::runtime::io::QuiesceIntent::Close);
                let _ = io
                    .resources_mut()
                    .finish_quiesce(resource);
                client.update(Client::forget_fd);
            }
            // Terminal output belongs to its TTY; identify's stdout is closed after stdin is handed over.
            client.update(|client| {
                client
                    .identified()
                    .replace_stdout(None)
            });
        }
        if client.read(|client| {
            client
                .flags
                .intersects(ClientFlags::CONTROL | ClientFlags::TERMINAL)
        }) {
            Events::new(core).fire(Notification::ClientCreated(client.notification()));
        }
        let now = core
            .server_state()
            .current_time();
        let start_config = client.update(|client| {
            if client
                .flags
                .intersects(ClientFlags::BRACKET_PASTING | ClientFlags::ASSUME_PASTING)
                && client
                    .paste
                    .expired(now)
            {
                crate::log_debug!("{}: paste time limit exceeded", LogBytes(client.name()));
                client
                    .flags
                    .remove(ClientFlags::BRACKET_PASTING | ClientFlags::ASSUME_PASTING);
            }
            !client
                .flags
                .contains(ClientFlags::EXIT)
        });
        if start_config
            && !core.with_config_state(ConfigState::is_finished)
            && core.with_registry(|registry| {
                registry
                    .client_keys()
                    .first()
                    .copied()
            }) == Some(key)
        {
            start_cfg(core);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{ErrorKind, Read};
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use super::*;
    use crate::ipc::codec::WIRE_HEADER_LEN;
    use crate::ipc::owned::PeerMessageHeader;
    use crate::runtime::witness::Descriptor;
    #[cfg(soma_internal_resource_probe)]
    use crate::runtime::witness::live_counts;

    mod messages {
        use super::*;

        /// Given executable, non-executable and missing paths, when cwd is identified, then access decides fallback.
        #[test]
        fn cwd_requires_execute_access_without_requiring_a_directory() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let key = crate::control::test_support::queued_client(&core);
            let fallback = core
                .home()
                .unwrap_or_else(|| BString::from("/"));
            for (path, executable) in
                [(b"/".as_slice(), true), (b"/bin/sh", true), (b"/dev/null", false), (b"", false)]
            {
                let mut payload = path.to_vec();
                payload.push(0);
                let mut message = PeerMessage::from_parts(
                    PeerMessageHeader {
                        message_type: u32::from(MessageType::MSG_IDENTIFY_CWD),
                        encoded_len: (WIRE_HEADER_LEN + payload.len()) as u32,
                        peer_id: 0,
                        process_id: 0,
                    },
                    payload,
                    None,
                );
                // When
                let mut io = driver.io_context();
                assert!(
                    ClientIdentify::new(io.core(), key)
                        .dispatch(MessageType::MSG_IDENTIFY_CWD, &mut message, &mut io)
                        .is_ok()
                );
                // Then
                let actual = core.with_registry(|registry| {
                    registry
                        .client(key)
                        .unwrap()
                        .cwd()
                        .map(|cwd| cwd.to_owned())
                });
                let expected = if executable {
                    BString::from(path)
                } else {
                    fallback.clone()
                };
                assert_eq!(actual, Some(expected), "path={path:?}");
            }
        }

        /// Given a fresh client, when term identification contains non-UTF-8 bytes, then they survive exactly.
        #[test]
        fn terminal_bytes_survive_and_invalid_flags_do_not_mutate_state() {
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
            let mut message = PeerMessage::from_parts(
                PeerMessageHeader {
                    message_type: u32::from(MessageType::MSG_IDENTIFY_TERM),
                    encoded_len: (WIRE_HEADER_LEN + 4) as u32,
                    peer_id: 0,
                    process_id: 0,
                },
                b"x-\xff\0".to_vec(),
                None,
            );

            // When / Then
            let mut io = driver.io_context();
            assert!(
                ClientIdentify::new(io.core(), key)
                    .dispatch(MessageType::MSG_IDENTIFY_TERM, &mut message, &mut io)
                    .is_ok()
            );
            assert_eq!(
                driver
                    .io_context()
                    .core()
                    .with_registry(|registry| {
                        registry
                            .client(key)
                            .unwrap()
                            .term_name
                            .clone()
                    }),
                Some(BString::from(b"x-\xff"))
            );
            let mut invalid = PeerMessage::from_parts(
                PeerMessageHeader {
                    message_type: u32::from(MessageType::MSG_IDENTIFY_FLAGS),
                    encoded_len: (WIRE_HEADER_LEN + 1) as u32,
                    peer_id: 0,
                    process_id: 0,
                },
                vec![0xff],
                None,
            );
            let mut io = driver.io_context();
            assert!(
                ClientIdentify::new(io.core(), key)
                    .dispatch(MessageType::MSG_IDENTIFY_FLAGS, &mut invalid, &mut io)
                    .is_err()
            );
            assert_eq!(
                driver
                    .io_context()
                    .core()
                    .with_registry(|registry| {
                        registry
                            .client(key)
                            .unwrap()
                            .flags
                    }),
                ClientFlags::empty()
            );
        }
    }

    struct IdentifyingClient {
        client: Client,
    }

    impl IdentifyingClient {
        fn new() -> Self {
            let mut client = Client::empty();
            client.forget_fd();
            Self {
                client,
            }
        }

        /// Deliver one identification message carrying `descriptor`, or none
        /// at all, and report the raw number the server logged.
        fn identify(&mut self, slot: Slot, descriptor: Option<UnixStream>) -> i32 {
            let mut message = identify_message(descriptor);
            let mut descriptor = None;
            let logged = message.receive_descriptor(&mut descriptor);
            let identified = self
                .client
                .identified();
            match slot {
                Slot::Stdin => identified.replace_stdin(descriptor),
                Slot::Stdout => identified.replace_stdout(descriptor),
            }
            assert!(
                message
                    .take_descriptor()
                    .is_none(),
                "the carrier must be left with nothing to close"
            );
            drop(message);
            logged
        }

        fn take(&mut self, slot: Slot) -> Option<Descriptor<OwnedFd>> {
            match slot {
                Slot::Stdin => self
                    .client
                    .identified()
                    .take_stdin(),
                Slot::Stdout => self
                    .client
                    .identified()
                    .take_stdout(),
            }
        }

        fn holds(&mut self, slot: Slot) -> bool {
            let descriptor = self.take(slot);
            let held = descriptor.is_some();
            let identified = self
                .client
                .identified();
            match slot {
                Slot::Stdin => identified.replace_stdin(descriptor),
                Slot::Stdout => identified.replace_stdout(descriptor),
            }
            held
        }
    }

    #[derive(Clone, Copy)]
    enum Slot {
        Stdin,
        Stdout,
    }

    /// One `MSG_IDENTIFY_STDIN`/`STDOUT` frame as the dispatch delivers it:
    /// no payload, and the descriptor owned by the message until a consumer
    /// takes it.
    fn identify_message(descriptor: Option<UnixStream>) -> PeerMessage {
        PeerMessage::from_parts(
            PeerMessageHeader {
                message_type: u32::from(MessageType::MSG_IDENTIFY_STDIN),
                encoded_len: WIRE_HEADER_LEN as u32,
                peer_id: 0,
                process_id: 0,
            },
            Vec::new(),
            descriptor.map(|descriptor| Descriptor::owned(OwnedFd::from(descriptor))),
        )
    }

    fn socket_pair() -> (UnixStream, UnixStream) {
        UnixStream::pair().expect("failed to create an identify socket pair")
    }

    fn assert_open(peer: &mut UnixStream) {
        peer.set_nonblocking(true)
            .expect("failed to make the identify peer nonblocking");
        let error = peer
            .read(&mut [0_u8; 1])
            .expect_err("the descriptor was closed while the client still owned it");
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
    }

    fn assert_closed(peer: &mut UnixStream) {
        peer.set_nonblocking(false)
            .expect("failed to make the identify peer blocking");
        peer.set_read_timeout(Some(Duration::from_secs(5)))
            .expect("failed to bound the identify peer read");
        assert_eq!(
            peer.read(&mut [0_u8; 1])
                .expect("identify peer read failed"),
            0,
            "the descriptor was reported closed but the peer saw no EOF"
        );
    }

    /// Either arrival order leaves the client owning both descriptors, because
    /// each message fills its own slot.
    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn both_identify_orders_leave_the_client_owning_both_descriptors() {
        for order in [[Slot::Stdin, Slot::Stdout], [Slot::Stdout, Slot::Stdin]] {
            let baseline = live_counts().descriptors;
            let mut client = IdentifyingClient::new();
            let (first, mut first_peer) = socket_pair();
            let (second, mut second_peer) = socket_pair();

            client.identify(order[0], Some(first));
            client.identify(order[1], Some(second));
            assert_eq!(live_counts().descriptors, baseline + 2);
            assert!(client.holds(Slot::Stdin) && client.holds(Slot::Stdout));
            assert_open(&mut first_peer);
            assert_open(&mut second_peer);

            drop(client);
            assert_eq!(live_counts().descriptors, baseline);
            assert_closed(&mut first_peer);
            assert_closed(&mut second_peer);
        }
    }

    /// A second `MSG_IDENTIFY_STDIN` still wins, as it does upstream, but the
    /// descriptor it displaces is closed here instead of being left open with
    /// nothing naming it.
    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn a_repeated_identify_closes_the_descriptor_it_replaces() {
        let baseline = live_counts().descriptors;
        let mut client = IdentifyingClient::new();
        let (first, mut first_peer) = socket_pair();
        let (second, mut second_peer) = socket_pair();

        client.identify(Slot::Stdin, Some(first));
        client.identify(Slot::Stdin, Some(second));
        assert_eq!(live_counts().descriptors, baseline + 1, "the replaced descriptor is still being counted");
        assert_closed(&mut first_peer);
        assert_open(&mut second_peer);

        drop(client);
        assert_closed(&mut second_peer);
        assert_eq!(live_counts().descriptors, baseline);
    }

    /// A message with no descriptor empties the slot, and emptying it is what
    /// closes whatever was there: nothing would name it afterwards.
    #[test]
    fn an_identify_without_a_descriptor_closes_the_one_it_clears() {
        for slot in [Slot::Stdin, Slot::Stdout] {
            #[cfg(soma_internal_resource_probe)]
            let baseline = live_counts().descriptors;
            let mut client = IdentifyingClient::new();
            let (descriptor, mut peer) = socket_pair();

            assert!(client.identify(slot, Some(descriptor)) >= 0);
            assert_eq!(
                client.identify(slot, None),
                -1,
                "a message with no descriptor logs -1, as upstream does"
            );
            assert!(!client.holds(slot));
            #[cfg(soma_internal_resource_probe)]
            assert_eq!(live_counts().descriptors, baseline);
            assert_closed(&mut peer);
        }
    }

    /// Handing a descriptor to a native owner must not close it: the TTY
    /// resource and the control endpoints both take the bare descriptor and
    /// witness it themselves from there.
    #[test]
    fn handing_a_descriptor_on_leaves_it_open_for_its_new_owner() {
        #[cfg(soma_internal_resource_probe)]
        let baseline = live_counts().descriptors;
        let mut client = IdentifyingClient::new();
        let (stdin, mut peer) = socket_pair();
        client.identify(Slot::Stdin, Some(stdin));

        let handed_on = client
            .take(Slot::Stdin)
            .expect("identification parked no descriptor")
            .release_ownership();
        #[cfg(soma_internal_resource_probe)]
        assert_eq!(live_counts().descriptors, baseline, "a handed-over descriptor must stop being counted here");
        assert_open(&mut peer);

        drop(handed_on);
        assert_closed(&mut peer);
    }

    /// Why these descriptors are witnessed instead of read out of the client:
    /// a client can leave every table that names it while still holding what
    /// identification gave it, and a walk over those tables would report zero.
    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn a_descriptor_outliving_its_client_is_still_counted() {
        let baseline = live_counts().descriptors;
        let mut client = IdentifyingClient::new();
        let (stdin, mut peer) = socket_pair();
        client.identify(Slot::Stdin, Some(stdin));

        // The client is gone from anything that could be walked, but the
        // descriptor it never handed on is still open.
        let orphaned = client.take(Slot::Stdin);
        drop(client);
        assert_eq!(
            live_counts().descriptors,
            baseline + 1,
            "a retained descriptor must survive the loss of its owner table"
        );
        assert_open(&mut peer);

        drop(orphaned);
        assert_eq!(live_counts().descriptors, baseline);
        assert_closed(&mut peer);
    }
}
