use super::{Client, ClientBorrow, ClientView};
use crate::ipc::{CommandMessage, PeerMessage};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::Result;
use crate::kernel::error::{ClientError, Code, Error, IpcError};
use crate::kernel::model_key::SessionKey;
use crate::kernel::model_key::{ClientFileKey, ClientKey};
use crate::mux::session::SessionTime;
use crate::platform::bytes::build_c_string;
use crate::platform::log::LogBytes;
use crate::process::MessageType;
use crate::process::ProcessIo;
use crate::runtime::IoContext;
use crate::runtime::{ModelLink, QuiesceIntent, UnregisteredResource};
use crate::tty::features::{TerminalFeatures, tty_get_features};
use bstr::BString;
use nix::unistd::Pid;
use std::os::fd::AsRawFd;

/// Validation/dispatch outcome for one retained client's private IPC frame.
/// Errors cause peer rejection by the dispatcher; command errors are queued
/// separately and may therefore still produce successful dispatch.
type ClientMessageResult = Result<()>;

/// Validated peer requests: lifecycle effects belong to server use cases, while a decoded command
/// is handed by the role driver to command admission at the same dispatch point.
pub enum ClientMessage {
    Resize,
    Exiting,
    Wakeup,
    /// `MSG_IDENTIFY_DONE` committed identity and transport; the server completes terminal setup
    /// and publishes client-created before `finish_identified_client` completes identification.
    Identified(IdentifiedClient),
    File(FileFrame),
    Handoff(CommandHandoff),
}

/// File protocol work to execute synchronously in the server's current peer frame.
pub enum FileFrame {
    WriteReady,
    WriteDone,
    Read,
    ReadDone,
}

/// Committed identify facts; the server starts control or installs the transferred terminal input next.
pub enum IdentifiedClient {
    Control,
    Terminal(Option<crate::runtime::witness::Descriptor<std::os::fd::OwnedFd>>),
}

/// A successfully initialized terminal awaiting server-side resize before identity is published.
#[must_use]
pub struct InstalledTerminal;

impl InstalledTerminal {
    /// Marks the resized terminal ready, then closes identify stdout at the original handoff point.
    pub fn finish(self, client: &ClientView<'_>) {
        client.update(|client| {
            client.apply_flags(ClientFlags::TERMINAL, ClientFlags::empty());
            client
                .identified()
                .replace_stdout(None);
        });
    }
}

/// Work returned to the role driver for immediate command-layer execution at this peer frame.
pub enum CommandHandoff {
    Incoming(IncomingCommand),
    StartConfig,
    FileData(ClientFileKey),
}

/// A decoded `MSG_COMMAND` from a non-exiting client, with the read-only policy sampled at decode time.
/// Empty argv selects `default-client-command` when the queued callback runs, not here.
pub struct IncomingCommand {
    pub client: ClientKey,
    pub message: CommandMessage,
    pub read_only: bool,
}

/// Identification commits client fields separately from descriptor registration and notifications.
pub(super) struct ClientIdentify<'a> {
    client: ClientView<'a>,
}

impl<'a> ClientIdentify<'a> {
    /// Binds identify handling to a retained client; no registry guard survives this constructor.
    pub(super) fn new(core: ClientBorrow<'a>, key: ClientKey) -> Self {
        Self {
            client: ClientView::new(core, key),
        }
    }

    /// Port of `server_client_dispatch_identify()`: applies a frame before finalizing `IDENTIFY_DONE`.
    /// The client must stay retained; callbacks run only after field/descriptor borrows end.
    /// # Errors
    /// Rejects repeated identification, malformed fields or failed TTY resource registration.
    pub(super) fn dispatch(
        &self,
        message_type: MessageType,
        message: &mut PeerMessage,
        _io: &mut IoContext<'_>,
    ) -> Result<Option<ClientMessage>> {
        let client = &self.client;
        // Step 1: reject repeated identification before changing any field.
        if client.read(|client| {
            client
                .flags()
                .contains(ClientFlags::IDENTIFIED)
        }) {
            return Err(IpcError::ClientMessageInvalid.into());
        }
        // Step 2: validate and commit just the received field in wire arrival order.
        self.dispatch_field(message_type, message)?;
        if message_type != MessageType::MSG_IDENTIFY_DONE {
            return Ok(None);
        }
        // Step 3: commit identity and install transport, then report completion to the server.
        let terminal = self.finish();
        Ok(Some(ClientMessage::Identified(terminal)))
    }

    /// Commits terminal metadata from `server_client_dispatch_identify()` without retaining message bytes.
    /// # Errors
    /// Rejects malformed scalar/string payloads before the corresponding field changes.
    fn dispatch_terminal_field(&self, message_type: MessageType, message: &PeerMessage) -> ClientMessageResult {
        let client = &self.client;
        match message_type {
            MessageType::MSG_IDENTIFY_FEATURES => {
                let features = TerminalFeatures::from_bits_retain(message.identify_i32()?);
                let names = tty_get_features(features);
                client.update(|client| {
                    client
                        .terminal_mut()
                        .add_features(features);
                    crate::log_debug!("client {client:p} IDENTIFY_FEATURES {}", LogBytes::new(names.as_bytes()));
                });
            }
            MessageType::MSG_IDENTIFY_FLAGS => {
                let flags = message.identify_i32()?;
                client.update(|client| {
                    client.apply_flags(ClientFlags::from_bits_retain(flags as u64), ClientFlags::empty());
                    crate::log_debug!("client {client:p} IDENTIFY_FLAGS {flags:#x}");
                });
            }
            MessageType::MSG_IDENTIFY_LONGFLAGS => {
                let flags = message.identify_u64()?;
                client.update(|client| {
                    client.apply_flags(ClientFlags::from_bits_retain(flags), ClientFlags::empty());
                    crate::log_debug!("client {client:p} IDENTIFY_LONGFLAGS {flags:#x}");
                });
            }
            MessageType::MSG_IDENTIFY_TERM => {
                let name = message.identify_string()?;
                client.update(|client| {
                    crate::log_debug!("client {client:p} IDENTIFY_TERM {}", LogBytes::new(&name));
                    client
                        .terminal_mut()
                        .set_term_name(name);
                });
            }
            MessageType::MSG_IDENTIFY_TERMINFO => {
                let capability = message.identify_string()?;
                client.update(|client| {
                    crate::log_debug!("client {client:p} IDENTIFY_TERMINFO {}", LogBytes::new(&capability));
                    client
                        .terminal_mut()
                        .push_term_cap(capability);
                });
            }
            MessageType::MSG_IDENTIFY_TTYNAME => {
                let name = message.identify_string()?;
                client.update(|client| {
                    crate::log_debug!("client {client:p} IDENTIFY_TTYNAME {}", LogBytes::new(&name));
                    client
                        .terminal_mut()
                        .set_ttyname(name);
                });
            }
            _ => {}
        }
        Ok(())
    }

    /// Commits path, descriptor and environment fields after decoding, without invoking observers.
    /// # Errors
    /// Rejects malformed payloads before transferring descriptor ownership or changing client state.
    fn dispatch_field(&self, message_type: MessageType, message: &mut PeerMessage) -> ClientMessageResult {
        let client = &self.client;
        let core = client.core();
        match message_type {
            MessageType::MSG_IDENTIFY_FEATURES
            | MessageType::MSG_IDENTIFY_FLAGS
            | MessageType::MSG_IDENTIFY_LONGFLAGS
            | MessageType::MSG_IDENTIFY_TERM
            | MessageType::MSG_IDENTIFY_TERMINFO
            | MessageType::MSG_IDENTIFY_TTYNAME => {
                self.dispatch_terminal_field(message_type, message)?;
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
                            .get()
                            .unwrap_or_else(|| BString::from("/")),
                    )
                };
                client.update(|client| {
                    crate::log_debug!("client {client:p} IDENTIFY_CWD {}", LogBytes::new(&cwd));
                    client.set_cwd(Some(home.unwrap_or(cwd)));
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
                            .environ_mut()
                            .put(&entry, false);
                    }
                    crate::log_debug!("client {client:p} IDENTIFY_ENVIRON {}", LogBytes::new(&entry));
                });
            }
            MessageType::MSG_IDENTIFY_CLIENTPID => {
                let pid = Pid::from_raw(message.identify_i32()?);
                client.update(|client| {
                    client
                        .connection_mut()
                        .set_pid(pid);
                    crate::log_debug!("client {client:p} IDENTIFY_CLIENTPID {pid}");
                });
            }
            _ => {}
        }
        Ok(())
    }

    /// Finalizes identity before transport effects; client-created and configuration follow in the server.
    /// # Errors
    /// Propagates TTY admission failure, so neither client-created nor configuration follows.
    fn finish(&self) -> IdentifiedClient {
        let client = &self.client;
        // Step 1: commit the visible identity before control/TTY startup can observe it.
        let control = client.update(|client| {
            client.apply_flags(ClientFlags::IDENTIFIED, ClientFlags::empty());
            if client
                .term_name()
                .is_none_or(|name| name.is_empty())
            {
                client
                    .terminal_mut()
                    .set_term_name(BString::from(b"unknown"));
            }
            let terminal_name = match client.tty_name() {
                b"" => None,
                name => Some(BString::from(name)),
            };
            client.identify_name(terminal_name);
            client
                .flags()
                .contains(ClientFlags::CONTROL)
        });
        // Step 2: transfer stdin into the selected transport before releasing identify stdout.
        if control {
            return IdentifiedClient::Control;
        }
        IdentifiedClient::Terminal(client.update(|client| {
            client
                .identified()
                .take_stdin()
        }))
    }
}

/// Registers identify stdin and initializes its TTY; the server resizes before finishing handoff.
/// Failed initialization closes identify stdout here; successful initialization returns its handoff token.
/// # Errors
/// Resource admission failure closes the rejected stdin and leaves stdout untouched.
/// # Panics
/// A freshly registered resource must expose its epoch, progress and descriptor.
pub fn install_identified_terminal(
    client: &ClientView<'_>,
    stdin: Option<crate::runtime::witness::Descriptor<std::os::fd::OwnedFd>>,
    io: &mut IoContext<'_>,
) -> Result<Option<InstalledTerminal>> {
    let Some(stdin) = stdin else { return Ok(None) };
    // Step 1: register stdin before initializing the terminal from its descriptor.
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
        client
            .connection_mut()
            .set_fd(raw_fd);
        let native = client
            .tty_mut()
            .native_mut();
        native.register(source, progress);
        client
            .tty_mut()
            .initialize_from_fd(descriptor)
            .is_ok()
    });
    if initialized {
        return Ok(Some(InstalledTerminal));
    }
    // Step 2: failed initialization retains the client-side quiesce and stdout-close order.
    let _ = io
        .resources_mut()
        .begin_quiesce(resource, QuiesceIntent::Close);
    let _ = io
        .resources_mut()
        .finish_quiesce(resource);
    client.update(Client::forget_fd);
    client.update(|client| {
        client
            .identified()
            .replace_stdout(None)
    });
    Ok(None)
}

/// Completes `server_client_dispatch_identify()` after the server published client-created:
/// expires paste, then selects first-client configuration work for the driver.
/// Client-created observers may have changed the client, which must still be registered.
pub fn finish_identified_client(client: &ClientView<'_>) -> Option<CommandHandoff> {
    let core = client.core();
    let key = client.key();
    // Step 1: expire paste before testing the surviving client's startup eligibility.
    let now = core
        .clock()
        .now();
    let start_config = client.update(|client| {
        if client
            .flags()
            .intersects(ClientFlags::BRACKET_PASTING | ClientFlags::ASSUME_PASTING)
            && client
                .input_mut()
                .paste_expired(now)
        {
            crate::log_debug!("{}: paste time limit exceeded", LogBytes::new(client.name()));
            client.apply_flags(ClientFlags::empty(), ClientFlags::BRACKET_PASTING | ClientFlags::ASSUME_PASTING);
        }
        !client
            .flags()
            .contains(ClientFlags::EXIT)
    });
    // Step 2: return work directly to the driver, with no intervening effects.
    if start_config
        && !core
            .config()
            .is_finished()
        && core.with_clients(|clients| {
            clients
                .client_keys()
                .first()
                .copied()
        }) == Some(key)
    {
        return Some(CommandHandoff::StartConfig);
    }
    None
}

/// Decodes MSG_COMMAND for command admission; the decoding half of `server_client_dispatch_command()`.
/// Exiting clients yield nothing; malformed payloads return ClientMessageInvalid, while bad argv
/// queues the user-visible error and requests exit here. Parsing and queueing belong to command.
pub(super) fn server_client_dispatch_command(
    core: ClientBorrow<'_>,
    client: ClientKey,
    message: &PeerMessage,
) -> Result<Option<IncomingCommand>> {
    let flags = core.with_clients(|clients| {
        clients
            .client(client)
            .expect("command client disappeared")
            .flags()
    });
    if flags.contains(ClientFlags::EXIT) {
        return Ok(None);
    }

    let message = match CommandMessage::decode(message) {
        Ok(message) => message,
        Err(error) if matches!(error.code(), Code::Ipc(IpcError::CommandPayloadInvalid)) => {
            return Err(IpcError::ClientMessageInvalid.into());
        }
        Err(_) => {
            let error = Error::from(ClientError::ConnectionCommandTooLong);
            ClientView::new(core, client).queue_command_error(error);
            return Ok(None);
        }
    };
    Ok(Some(IncomingCommand {
        client,
        message,
        read_only: flags.contains(ClientFlags::READ_ONLY),
    }))
}

/// Decodes server requests or applies client-specific identify, command and file protocol steps.
/// Returned requests have no effects until the caller executes them synchronously.
/// # Errors
/// Rejects malformed known frames; unknown but decoded types remain ignored.
pub fn dispatch_client_message(
    client: &ClientView<'_>,
    message_type: MessageType,
    message: &mut PeerMessage,
    io: &mut ProcessIo<'_>,
) -> Result<Option<ClientMessage>> {
    let core = client.core();
    let key = client.key();
    let payload_is_empty = message
        .payload()
        .is_empty();
    if !payload_is_empty
        && matches!(
            message_type,
            MessageType::MSG_RESIZE
                | MessageType::MSG_EXITING
                | MessageType::MSG_WAKEUP
                | MessageType::MSG_UNLOCK
                | MessageType::MSG_SHELL
        )
    {
        return Err(IpcError::ClientMessageInvalid.into());
    }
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
            return ClientIdentify::new(core, key).dispatch(message_type, message, io.io());
        }
        MessageType::MSG_COMMAND => {
            let command = server_client_dispatch_command(core, key, message)?;
            return Ok(command.map(|command| ClientMessage::Handoff(CommandHandoff::Incoming(command))));
        }
        MessageType::MSG_RESIZE => return Ok(Some(ClientMessage::Resize)),
        MessageType::MSG_EXITING => return Ok(Some(ClientMessage::Exiting)),
        MessageType::MSG_WAKEUP | MessageType::MSG_UNLOCK => return Ok(Some(ClientMessage::Wakeup)),
        MessageType::MSG_SHELL => {
            Client::dispatch_shell(core, key, io.process());
        }
        MessageType::MSG_WRITE_READY => return Ok(Some(ClientMessage::File(FileFrame::WriteReady))),
        MessageType::MSG_WRITE_DONE => return Ok(Some(ClientMessage::File(FileFrame::WriteDone))),
        MessageType::MSG_READ => return Ok(Some(ClientMessage::File(FileFrame::Read))),
        MessageType::MSG_READ_DONE => return Ok(Some(ClientMessage::File(FileFrame::ReadDone))),
        _ => {}
    }
    Ok(None)
}

/// Marks the resized client for redraw and reports its current attachment without notifying observers.
pub fn redraw_resized_client(client: &ClientView<'_>) -> bool {
    client
        .core()
        .with_registry_and_clients_mut(|models, clients| {
            let attached = clients
                .client_session(models, client.key())
                .is_some();
            if let Some(client) = clients.client_mut(client.key()) {
                client.request_redraw();
            }
            attached
        })
}

/// Clears suspension before checking fd/session, then commits client activity, startup intent and redraw.
/// Returns the activity sample for server size recalculation and subsequent session propagation.
pub fn resume_client(client: &ClientView<'_>) -> Option<(SessionKey, SessionTime)> {
    let core = client.core();
    let key = client.key();
    core.with_registry_and_clients_mut(|models, clients| {
        let session = clients
            .client_session(models, key)
            .and_then(|session| session.key());
        let client = clients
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
        let now = SessionTime::now();
        client.touch_activity(now);
        client
            .tty_mut()
            .request_start();
        client.request_redraw();
        Some((session, now))
    })
}

#[cfg(test)]
mod tests {
    use crate::config::options::OptionOwner;
    mod client_identify {
        use bstr::BStr;
        use std::io::{ErrorKind, Read};
        use std::os::fd::OwnedFd;
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        use super::super::{BString, Client, ClientFlags, ClientIdentify, MessageType, PeerMessage};
        use crate::ipc::PeerMessageHeader;
        use crate::ipc::codec::WIRE_HEADER_LEN;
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
                let clients = core.client_borrow();
                let fallback = clients
                    .home()
                    .get()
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
                        ClientIdentify::new(clients, key)
                            .dispatch(MessageType::MSG_IDENTIFY_CWD, &mut message, io.io())
                            .is_ok()
                    );
                    // Then
                    let actual = clients.with_clients(|clients| {
                        clients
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
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let key = crate::control::test_support::queued_client(&core);
                let clients = core.client_borrow();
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
                    ClientIdentify::new(clients, key)
                        .dispatch(MessageType::MSG_IDENTIFY_TERM, &mut message, io.io())
                        .is_ok()
                );
                assert_eq!(
                    clients.with_clients(|clients| {
                        clients
                            .client(key)
                            .unwrap()
                            .term_name()
                            .map(BStr::to_owned)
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
                    ClientIdentify::new(clients, key)
                        .dispatch(MessageType::MSG_IDENTIFY_FLAGS, &mut invalid, io.io())
                        .is_err()
                );
                assert_eq!(
                    clients.with_clients(|clients| {
                        clients
                            .client(key)
                            .unwrap()
                            .flags()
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
            assert_eq!(
                live_counts().descriptors,
                baseline + 1,
                "the replaced descriptor is still being counted"
            );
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
            assert_eq!(
                live_counts().descriptors,
                baseline,
                "a handed-over descriptor must stop being counted here"
            );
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

    use super::*;
    use crate::app::driver::dispatch_server_client_frame as server_client_dispatch;
    use crate::client::test_support;
    use bstr::BStr;

    mod terminal_installation {
        use super::*;
        use crate::app::driver::RoleDriver;
        use crate::kernel::geometry::Size;
        use crate::runtime::witness::Descriptor;
        use std::io::Read;
        use std::os::unix::net::UnixStream;

        /// Successful init leaves geometry, TERMINAL and stdout for the consuming server handoff.
        #[test]
        fn identified_terminal_defers_flags_and_stdout() {
            identify_terminal(true);
        }

        /// Failed init closes the descriptor and identify stdout inside the client and returns no handoff.
        #[test]
        fn failed_terminal_init_closes_descriptor_and_stdout() {
            identify_terminal(false);
        }

        /// Each case needs its own process: a role driver constructs the per-process signal receiver.
        fn identify_terminal(terminal: bool) {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let mut driver = RoleDriver::start(owner).unwrap();
            let key = test_support::register_test_client(&core, b"terminal-handoff");
            let client = ClientView::new(core.client_borrow(), key);
            let (_master, slave) = crate::platform::pty::open_pty(None, None)
                .unwrap()
                .into_parts();
            let (input, _input_peer) = UnixStream::pair().unwrap();
            let (stdout, mut stdout_peer) = UnixStream::pair().unwrap();
            stdout_peer
                .set_nonblocking(true)
                .unwrap();
            let stdin = if terminal { slave } else { input.into() };
            client.update(|client| {
                client
                    .identified()
                    .replace_stdin(Some(Descriptor::owned(stdin)));
                client
                    .identified()
                    .replace_stdout(Some(Descriptor::owned(stdout.into())));
                client
                    .tty_mut()
                    .set_size(
                        Size {
                            width: 37,
                            height: 11,
                        },
                        Size::default(),
                    );
            });
            let mut message = PeerMessage::new(
                crate::ipc::PeerMessageHeader {
                    message_type: u32::from(MessageType::MSG_IDENTIFY_DONE),
                    encoded_len: crate::ipc::codec::WIRE_HEADER_LEN as u32,
                    peer_id: 0,
                    process_id: 0,
                },
                &[],
                None,
            );
            let result = dispatch_client_message(
                &client,
                MessageType::MSG_IDENTIFY_DONE,
                &mut message,
                driver
                    .io_context()
                    .process_io(),
            )
            .unwrap();
            let Some(ClientMessage::Identified(identified)) = result else {
                panic!("identify did not return its terminal handoff");
            };
            let installed = crate::server::client_dispatch::identify_transport(
                core.server_borrow(),
                key,
                &client,
                identified,
                driver
                    .io_context()
                    .io(),
            )
            .unwrap();
            assert_eq!(installed.is_some(), terminal);
            assert_eq!(
                client.read(|client| client
                    .tty()
                    .size()),
                Size {
                    width: 37,
                    height: 11
                }
            );
            assert!(
                !client
                    .read(Client::flags)
                    .contains(ClientFlags::TERMINAL)
            );
            assert_eq!(
                client.update(|client| client
                    .identified()
                    .has_stdout()),
                terminal
            );
            assert_eq!(
                client.read(|client| client
                    .fd()
                    .is_some()),
                terminal
            );
            if let Some(installed) = installed {
                assert_eq!(
                    stdout_peer
                        .read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    std::io::ErrorKind::WouldBlock
                );
                installed.finish(&client);
                assert!(
                    client
                        .read(Client::flags)
                        .contains(ClientFlags::TERMINAL)
                );
                assert!(!client.update(|client| {
                    client
                        .identified()
                        .has_stdout()
                }));
            }
            assert_eq!(
                stdout_peer
                    .read(&mut [0])
                    .unwrap(),
                0
            );
        }

        /// Control startup keeps stdout as its output owner.
        #[test]
        fn control_identify_keeps_its_existing_stdout_ownership() {
            identify_control(false);
        }

        /// -CC closes stdout before sharing stdin.
        #[test]
        fn control_control_identify_closes_stdout() {
            identify_control(true);
        }

        /// Each case needs its own process: a role driver constructs the per-process signal receiver.
        fn identify_control(control_control: bool) {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let mut driver = RoleDriver::start(owner).unwrap();
            let flags = if control_control {
                ClientFlags::CONTROL | ClientFlags::CONTROL_CONTROL
            } else {
                ClientFlags::CONTROL
            };
            let key = test_support::register_test_client_with_flags(&core, b"control-handoff", flags);
            let client = ClientView::new(core.client_borrow(), key);
            let (stdout, mut peer) = UnixStream::pair().unwrap();
            peer.set_nonblocking(true)
                .unwrap();
            client.update(|client| {
                client
                    .identified()
                    .replace_stdout(Some(Descriptor::owned(stdout.into())))
            });
            let identified = ClientIdentify::new(core.client_borrow(), key).finish();
            let installed = crate::server::client_dispatch::identify_transport(
                core.server_borrow(),
                key,
                &client,
                identified,
                driver
                    .io_context()
                    .io(),
            )
            .unwrap();
            assert!(installed.is_none());
            assert!(
                !client
                    .read(Client::flags)
                    .contains(ClientFlags::TERMINAL)
            );
            assert!(!client.update(|client| {
                client
                    .identified()
                    .has_stdout()
            }));
            if control_control {
                assert_eq!(
                    peer.read(&mut [0])
                        .unwrap(),
                    0
                );
            } else {
                assert_eq!(
                    peer.read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    std::io::ErrorKind::WouldBlock
                );
            }
        }
    }

    mod command_errors {
        use super::{ClientError, ClientFlags, ClientView, Error, test_support};
        use crate::command::queue::cmdq_next;
        use crate::command::queue::queues::CommandQueues;

        /// Given a read-only command callback, when its queue runs, then it reports once and fails.
        #[test]
        fn read_only_failure_reported() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                crate::command::test_support::initialize_options(&core);
                let client = crate::control::test_support::queued_client(&core);
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                    });
                let list =
                    crate::command::parser::parse(core.command_borrow(), b"set-buffer refused", None).unwrap();
                CommandQueues::new(core.command_borrow()).queue_binding(
                    &list,
                    None,
                    Some(client),
                    None,
                    None,
                    crate::command::queue::BindingPolicy {
                        repeat: false,
                        read_only: true,
                    },
                );
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();

                // When
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);

                // Then
                let replies = crate::control::test_support::replies(&core, client);
                assert_eq!(
                    replies
                        .iter()
                        .filter(|line| line.as_slice() == b"client is read-only")
                        .count(),
                    1,
                    "{replies:?}"
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given two clients, when an error is queued for one, then only that client exits.
        #[test]
        fn an_error_exits_only_its_command_client() {
            // Given
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(crate::config::options::OptionDef::find(b"message-limit").unwrap(), None);
            let failed = test_support::register_test_client(&core, b"failed");
            let other = test_support::register_test_client(&core, b"other");

            // When
            ClientView::new(core.client_borrow(), failed)
                .queue_command_error(Error::from(ClientError::ConnectionCommandTooLong));

            // Then
            assert!(ClientView::new(core.client_borrow(), failed).read(|client| {
                client
                    .flags()
                    .contains(ClientFlags::EXIT)
            }));
            assert!(!ClientView::new(core.client_borrow(), other).read(|client| {
                client
                    .flags()
                    .contains(ClientFlags::EXIT)
            }));
            assert_eq!(cmdq_next(core.command_borrow(), Some(failed), &mut driver.io_context()), 1);
        }
    }

    mod dispatch {
        use super::*;
        use crate::command::queue::cmdq_next;
        use crate::ipc::PeerMessageHeader;
        use crate::ipc::codec::WIRE_HEADER_LEN;
        use crate::process::PROTOCOL_VERSION;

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

        /// C server-client.c:2627-2643 resumes first, but only a surviving fd/session receives activity/redraw.
        #[test]
        fn wakeup_and_unlock_share_resume_gates_and_the_session_activity_sample() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let session = test_support::session(&core, b"wakeup");
            let (descriptor, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
            for message_type in [MessageType::MSG_WAKEUP, MessageType::MSG_UNLOCK] {
                for (suspended, has_fd, attached) in
                    [(false, true, true), (true, false, true), (true, true, false), (true, true, true)]
                {
                    let flags = if suspended {
                        ClientFlags::SUSPENDED
                    } else {
                        ClientFlags::empty()
                    };
                    let key = test_support::register_test_client_with_flags_and_session(
                        &core,
                        b"wakeup",
                        flags,
                        attached.then_some(session),
                    );
                    let client = ClientView::new(core.client_borrow(), key);
                    client.update(|client| {
                        if has_fd {
                            client
                                .connection_mut()
                                .set_fd(descriptor.as_raw_fd());
                        } else {
                            client.forget_fd();
                        }
                    });
                    let before = client.read(Client::activity_time);
                    server_client_dispatch(
                        &core,
                        key,
                        Some(&mut wire_message(u32::from(message_type), &[])),
                        driver
                            .io_context()
                            .process_io(),
                    );
                    assert!(
                        !client
                            .read(Client::flags)
                            .contains(ClientFlags::SUSPENDED)
                    );
                    let resumed = suspended && has_fd && attached;
                    assert_eq!(
                        client
                            .read(Client::flags)
                            .contains(ClientFlags::ALL_REDRAW),
                        resumed
                    );
                    let activity = client.read(Client::activity_time);
                    if resumed {
                        assert_ne!(activity, before);
                        assert_eq!(
                            core.mux_borrow()
                                .with_registry(|models| models
                                    .session(session)
                                    .unwrap()
                                    .activity_time()),
                            activity
                        );
                    } else {
                        assert_eq!(activity, before);
                    }
                }
            }
        }

        #[test]
        fn empty_command_reads_default_client_command_when_the_callback_runs() {
            crate::app::driver::run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                crate::config::test_support::install_non_command_defaults(&core);
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .entry_or_insert(
                        crate::config::options::OptionDef::find(b"default-client-command").unwrap(),
                    );
                let client = crate::control::test_support::queued_client(&core);
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(ClientFlags::CONTROL, ClientFlags::empty())
                    });
                let original = crate::command::parser::parse(
                    core.command_borrow(),
                    b"set-option -sg @client-default original",
                    None,
                )
                .unwrap();
                let old = std::rc::Rc::downgrade(&original);
                globals
                    .global_options()
                    .borrow_mut()
                    .set_command(b"default-client-command", original);
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                server_client_dispatch(
                    &core,
                    client,
                    Some(&mut wire_message(200, &0_i32.to_ne_bytes())),
                    driver
                        .io_context()
                        .process_io(),
                );
                assert_eq!(old.strong_count(), 1, "the callback must not snapshot the default on insertion");
                let replacement = crate::command::parser::parse(
                    core.command_borrow(),
                    b"set-option -sg @client-default replacement",
                    None,
                )
                .unwrap();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_command(b"default-client-command", replacement);
                assert!(
                    old.upgrade()
                        .is_none(),
                    "the old default must drop before callback execution"
                );
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 3);
                assert_eq!(
                    core.options(OptionOwner::Global)
                        .string(b"@client-default"),
                    b"replacement"
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Identify startup is handled before the next command frame, but only for the first client.
        #[test]
        fn identify_startup_handoff_precedes_command_admission_on_the_same_frame_path() {
            use std::os::unix::ffi::OsStrExt;

            crate::app::driver::run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                crate::command::test_support::initialize_options(&owner);
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let globals = mux.globals();
                let clients = core.client_borrow();
                let directory = crate::command::test_support::config_scratch_directory("driver-handoff");
                let path = directory.join("startup.conf");
                std::fs::write(&path, b"HANDOFF_START=loaded\nset-option -g @handoff-config ran\n").unwrap();
                clients
                    .config()
                    .replace_files(vec![BString::from(
                        path.as_os_str()
                            .as_bytes(),
                    )]);
                let first = test_support::register_test_client(&core, b"first");
                let later = test_support::register_test_client(&core, b"later");
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();

                server_client_dispatch(
                    &core,
                    later,
                    Some(&mut wire_message(u32::from(MessageType::MSG_IDENTIFY_DONE), &[])),
                    driver
                        .io_context()
                        .process_io(),
                );
                assert_eq!(globals.cfg_client(), None);
                server_client_dispatch(
                    &core,
                    first,
                    Some(&mut wire_message(u32::from(MessageType::MSG_IDENTIFY_DONE), &[])),
                    driver
                        .io_context()
                        .process_io(),
                );
                assert_eq!(globals.cfg_client(), Some(first));
                assert!(crate::config::test_support::wait_item(clients.config()).is_some());
                assert!(
                    !clients
                        .config()
                        .is_finished()
                );
                let environment = globals.global_environment();
                assert!(
                    environment
                        .borrow()
                        .find(b"HANDOFF_START")
                        .is_some()
                );

                let command = CommandMessage::new(
                    [b"set-option".as_slice(), b"-g", b"@handoff-client", b"ran"]
                        .into_iter()
                        .map(BString::from)
                        .collect(),
                );
                let payload = command
                    .encode()
                    .unwrap();
                server_client_dispatch(
                    &core,
                    first,
                    Some(&mut wire_message(u32::from(MessageType::MSG_COMMAND), &payload)),
                    driver
                        .io_context()
                        .process_io(),
                );
                assert_eq!(cmdq_next(core.command_borrow(), Some(first), &mut driver.io_context()), 0);
                {
                    let options = globals
                        .global_session_options()
                        .borrow();
                    assert!(
                        options
                            .get_only(b"@handoff-client")
                            .is_none()
                    );
                }
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 2);
                assert_eq!(cmdq_next(core.command_borrow(), Some(first), &mut driver.io_context()), 2);
                for name in [b"@handoff-config".as_slice(), b"@handoff-client"] {
                    assert_eq!(
                        core.options(OptionOwner::GlobalSession)
                            .string(name),
                        b"ran"
                    );
                }
                std::fs::remove_dir_all(directory).unwrap();
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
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
                server_client_dispatch(
                    &core,
                    key,
                    Some(&mut wire_message(wire, b"ignored-\xff")),
                    driver
                        .io_context()
                        .process_io(),
                );
            }

            // Then
            core.client_borrow()
                .with_clients(|clients| {
                    let client = clients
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
            server_client_dispatch(
                &core,
                key,
                Some(&mut wire_message(101, b"term-\xff\0")),
                driver
                    .io_context()
                    .process_io(),
            );

            // Then
            core.client_borrow()
                .with_clients(|clients| {
                    assert_eq!(
                        clients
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
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(crate::config::options::OptionDef::find(b"message-limit").unwrap(), None);
            let key = test_support::register_test_client(&core, b"wire-client");
            let mut payload = 2_i32
                .to_ne_bytes()
                .to_vec();
            payload.extend_from_slice(b"only-one\0");

            // When
            server_client_dispatch(
                &core,
                key,
                Some(&mut wire_message(200, &payload)),
                driver
                    .io_context()
                    .process_io(),
            );

            // Then
            assert_eq!(cmdq_next(core.command_borrow(), Some(key), &mut driver.io_context()), 1);
            assert!(ClientView::new(core.client_borrow(), key).read(|client| {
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
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_session_options()
                .borrow_mut()
                .set_default(crate::config::options::OptionDef::find(b"destroy-unattached").unwrap(), None);
            let session = test_support::session(&core, b"wire-session");
            let key = test_support::register_test_client_with_session(&core, b"wire-client", session);

            // When
            server_client_dispatch(
                &core,
                key,
                Some(&mut wire_message(205, &[])),
                driver
                    .io_context()
                    .process_io(),
            );

            // Then
            assert_eq!(ClientView::new(core.client_borrow(), key).read(Client::session_key), None);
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
            let owner = crate::app::core::test_support::test_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let key = crate::control::test_support::queued_client(core);
            let clients = core.client_borrow();
            let active_before = clients.with_clients(|clients| clients.client_keys());
            let peer_before = ClientView::new(clients, key).read(|client| client.peer_id());
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                client.mark_dead();
            });

            // When
            server_client_dispatch(
                core,
                key,
                None,
                driver
                    .io_context()
                    .process_io(),
            );

            // Then
            assert_eq!(
                clients.with_clients(|clients| clients.client_keys()),
                active_before,
                "peer end detached the already-dead client"
            );
            assert_eq!(
                ClientView::new(clients, key).read(|client| client.peer_id()),
                peer_before,
                "peer end discarded the already-dead client's peer"
            );
        }
    }
}
