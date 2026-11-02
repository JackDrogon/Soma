//! Port of C `server_client_dispatch_identify()`: commit fields, then finish the selected transport.

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsFd;

use soma_client::client_flags::ClientFlags;
use soma_client::client_messages::{
    ClientIdentify, IdentifiedClient, InstalledTerminal, finish_identified_client, install_identified_terminal,
};
use soma_client::client_view::ClientView;
use soma_command::command_borrow::CommandBorrow;
use soma_command::configuration;
use soma_control::control_clients::ControlClients;
use soma_control::transport::control_stdio::{ControlInput, ControlOutput, ImmediateOutput};
use soma_error::error::{ClientError, Error, Result};
use soma_events::payload::notification::Notification;
use soma_id::model_key::ClientKey;
use soma_job::job_io::JobIo;
use soma_resource::kind::Fd;
use soma_runtime::fd::FdClass;
use soma_runtime::io_context::IoContext;
use soma_runtime::stream::fd_stream::FdStream;
use soma_runtime::witness::descriptor::Descriptor;
use soma_server::client_requests::client_notification;
use soma_server::server_borrow::ServerBorrow;
use soma_server::{client_terminal, event_dispatch};
use soma_tmux_ipc::message;
use soma_tmux_ipc::message_type::MessageType;
use soma_tmux_transport::peer_message::PeerMessage;

/// Port of `server_client_dispatch_identify()`: one identify frame, finishing on IDENTIFY_DONE.
pub(super) fn message(
    command: CommandBorrow<'_>,
    key: ClientKey,
    kind: MessageType,
    message: &mut PeerMessage,
    io: &mut JobIo<'_>,
) -> Result<()> {
    let identify = ClientIdentify::new(command.clients(), key);
    if identify.is_identified() {
        return Err(ClientError::ConnectionMessageInvalid.into());
    }

    let payload = message.payload();
    let invalid = |_| Error::from(ClientError::ConnectionMessageInvalid);
    match kind {
        MessageType::MSG_IDENTIFY_FEATURES => {
            let field = message::identify::IdentifyFeatures::decode(payload).map_err(invalid)?;
            identify.features(field.features);
        }
        MessageType::MSG_IDENTIFY_FLAGS => {
            let field = message::identify::IdentifyFlags::decode(payload).map_err(invalid)?;
            // C ORs the `int` into a `uint64_t`, sign-extending it.
            identify.flags(ClientFlags::from_bits_retain(field.flags as u64));
        }
        MessageType::MSG_IDENTIFY_LONGFLAGS => {
            let field = message::identify::IdentifyLongFlags::decode(payload).map_err(invalid)?;
            identify.long_flags(ClientFlags::from_bits_retain(field.flags));
        }
        MessageType::MSG_IDENTIFY_TERM => {
            let field = message::identify::IdentifyTerm::decode(payload).map_err(invalid)?;
            identify.term(field.term);
        }
        MessageType::MSG_IDENTIFY_TERMINFO => {
            let field = message::identify::IdentifyTermInfo::decode(payload).map_err(invalid)?;
            identify.terminfo(field.capability);
        }
        MessageType::MSG_IDENTIFY_TTYNAME => {
            let field = message::identify::IdentifyTtyName::decode(payload).map_err(invalid)?;
            identify.ttyname(field.name);
        }
        MessageType::MSG_IDENTIFY_CWD => {
            let field = message::identify::IdentifyCwd::decode(payload).map_err(invalid)?;
            identify.cwd(field.cwd);
        }
        MessageType::MSG_IDENTIFY_STDIN => {
            message::identify::IdentifyStdin::decode(payload).map_err(invalid)?;
            identify.stdin(message.take_descriptor());
        }
        MessageType::MSG_IDENTIFY_STDOUT => {
            message::identify::IdentifyStdout::decode(payload).map_err(invalid)?;
            identify.stdout(message.take_descriptor());
        }
        MessageType::MSG_IDENTIFY_ENVIRON => {
            let field = message::identify::IdentifyEnviron::decode(payload).map_err(invalid)?;
            identify.environ(field.entry);
        }
        MessageType::MSG_IDENTIFY_CLIENTPID => {
            let field = message::identify::IdentifyClientPid::decode(payload).map_err(invalid)?;
            identify.client_pid(field.pid);
        }
        MessageType::MSG_IDENTIFY_DONE => {
            // C never examines the DONE payload.
            done(command, key, io.io())?;
        }
        _ => {}
    }
    Ok(())
}

/// Finishes `IDENTIFY_DONE` in C order: commit identity → control start or terminal install → resize →
/// TERMINAL and identify-stdout close → client-created → paste expiry → first-client configuration.
fn done(command: CommandBorrow<'_>, key: ClientKey, io: &mut IoContext<'_>) -> Result<()> {
    let server = command.server();
    let clients = command.clients();
    let view = ClientView::new(clients, key);
    let identified = ClientIdentify::new(clients, key).finish();
    let terminal = transport(server, key, &view, identified, io)?;

    // Resize before marking TERMINAL and closing identify stdout.
    if let Some(terminal) = terminal {
        client_terminal::resize(server, key, io.resources());
        terminal.finish(&view);
    }
    // Observers see the identified client before paste expiry and configuration selection.
    if view.read(|client| {
        client
            .flags()
            .intersects(ClientFlags::CONTROL | ClientFlags::TERMINAL)
    }) {
        event_dispatch::fire(server, Notification::ClientCreated(client_notification(server, key)));
    }
    if finish_identified_client(&view) {
        configuration::startup::start_cfg(command);
    }
    Ok(())
}

/// Starts the transport the identity selected: control endpoints, or the terminal installed from identify stdin.
fn transport(
    server: ServerBorrow<'_>,
    key: ClientKey,
    client: &ClientView<'_>,
    identified: IdentifiedClient,
    io: &mut IoContext<'_>,
) -> Result<Option<InstalledTerminal>> {
    match identified {
        IdentifiedClient::Control => {
            let (input, output) = open_control_stdio(server, client);
            ControlClients::new(server.control())
                .context(key)
                .start(input, output);
            Ok(None)
        }
        IdentifiedClient::Terminal(stdin) => install_identified_terminal(client, stdin, io),
    }
}

/// Opens the identified stdio in the role's resource table, as `control_start()` creates its bufferevents.
/// `-CC` closes stdout and writes through stdin. A descriptor the reactor cannot register is reported by the
/// start pass, where upstream would have failed to add the event.
fn open_control_stdio(server: ServerBorrow<'_>, client: &ClientView<'_>) -> (ControlInput, ControlOutput) {
    let (control_control, stdin, stdout) = client.update(|client| {
        let control_control = client
            .flags()
            .intersects(ClientFlags::CONTROL_CONTROL);
        let identified = client.identified();
        (control_control, identified.take_stdin(), identified.take_stdout())
    });
    let io = server
        .mux()
        .streams()
        .io();
    let input = match stdin.map(|stdin| FdStream::new(stdin.release_ownership())) {
        None => ControlInput::Missing,
        Some(Ok(stream)) => ControlInput::Stream(io.open::<Fd>(Box::new(stream))),
        Some(Err(_)) => ControlInput::Failed,
    };
    if control_control {
        // -CC multiplexes both directions over stdin, so stdout is closed rather than becoming a write target.
        drop(stdout);
        let output = match input {
            ControlInput::Missing => ControlOutput::Unavailable,
            ControlInput::Failed | ControlInput::Stream(_) => ControlOutput::Input,
        };
        return (input, output);
    }
    let Some(stdout) = stdout else {
        return (input, ControlOutput::Unavailable);
    };
    let stdout = stdout.release_ownership();
    // A regular file or similar cannot be polled; upstream's bufferevent writes it as soon as it is queued.
    if matches!(FdClass::of(stdout.as_fd()), Ok(FdClass::Immediate(_))) {
        let file = WitnessedFile(Descriptor::owned(File::from(stdout)));
        return (input, ControlOutput::Immediate(ImmediateOutput::new(Box::new(file))));
    }
    let output = match FdStream::new(stdout) {
        Ok(stream) => ControlOutput::Stream(io.open::<Fd>(Box::new(stream))),
        Err(_) => ControlOutput::Failed,
    };
    (input, output)
}

/// A synchronously written control stdout that keeps its descriptor witness until dropped.
struct WitnessedFile(Descriptor<File>);

impl Write for WitnessedFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut file: &File = &self.0;
        file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut file: &File = &self.0;
        file.flush()
    }
}

#[cfg(test)]
mod tests {
    use std::io::{ErrorKind, Read};
    use std::os::fd;
    use std::os::unix::net::UnixStream;

    use soma_cell::geometry::Size;
    use soma_client::client::Client;
    use soma_client::client_flags::ClientFlags;
    use soma_client::client_messages::ClientIdentify;
    use soma_client::client_view::ClientView;
    use soma_id::model_key;
    use soma_platform::pty;
    use soma_runtime::runtime_startup;
    use soma_runtime::witness::descriptor::Descriptor;
    use soma_tmux_ipc::frame::{FrameHeader, WIRE_HEADER_LEN};
    use soma_tmux_ipc::message_type::MessageType;

    use super::transport;
    use crate::driver::RoleDriver;
    use crate::test_fixtures::{clients as test_support, received_message};
    use crate::{connection, core};

    /// A malformed flags frame is rejected before any client state changes.
    #[test]
    fn invalid_flags_are_rejected_without_changing_the_client() {
        use soma_runtime::runtime_startup;

        use crate::{connection, test_fixtures as app_test_support};
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = core::test_support::test_core();
        let core = owner.shared_state();
        let mut driver = RoleDriver::start(owner).unwrap();
        let (socket, _peer) = UnixStream::pair().unwrap();
        let key = app_test_support::connect_client(&core, &mut driver, socket.into());
        let client = ClientView::new(core.client_borrow(), key);
        client.update(|client| client.apply_flags(ClientFlags::empty(), ClientFlags::FOCUSED));
        let peer_id = client
            .read(Client::peer_id)
            .unwrap();
        let mut invalid = received_message(
            FrameHeader {
                message_type: u32::from(MessageType::MSG_IDENTIFY_FLAGS),
                encoded_len: (WIRE_HEADER_LEN + 1) as u32,
                peer_id: 0,
                process_id: 0,
            },
            &[0xff],
            None,
        );

        let (mut io, peers) = driver.io_context_and_peers();
        connection::dispatch::dispatch(core.command_borrow(), key, Some(&mut invalid), peers, io.process_io());

        let peers = driver
            .io_context_and_peers()
            .1;
        assert!(
            peers
                .peer(peer_id)
                .unwrap()
                .is_bad()
        );
        assert_eq!(client.read(Client::flags), ClientFlags::empty());
    }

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

    /// Identifies a registered client the way a client process with a terminal does: `MSG_IDENTIFY_STDIN` carrying
    /// `stdin`, then `MSG_IDENTIFY_DONE`, each through the connection frame entry.
    fn send_identify_terminal(
        core: &core::CoreState,
        driver: &mut RoleDriver,
        key: model_key::ClientKey,
        stdin: fd::OwnedFd,
    ) {
        for (message_type, descriptor) in [
            (MessageType::MSG_IDENTIFY_STDIN, Some(Descriptor::owned(stdin))),
            (MessageType::MSG_IDENTIFY_DONE, None),
        ] {
            let mut message = received_message(
                FrameHeader {
                    message_type: u32::from(message_type),
                    encoded_len: WIRE_HEADER_LEN as u32,
                    peer_id: 0,
                    process_id: 0,
                },
                &[],
                descriptor,
            );
            let (mut io, peers) = driver.io_context_and_peers();
            connection::dispatch::dispatch(
                core.command_borrow(),
                key,
                Some(&mut message),
                peers,
                io.process_io(),
            );
        }
    }

    /// Each case needs its own process: a role driver constructs the per-process signal receiver.
    fn identify_terminal(terminal: bool) {
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = core::test_support::test_core();
        let core = owner.shared_state();
        let mut driver = RoleDriver::start(owner).unwrap();
        let key = test_support::register_test_client(&core, b"terminal-handoff");
        let client = ClientView::new(core.client_borrow(), key);
        let (_master, slave) = pty::open_pty(None, None)
            .unwrap()
            .into_parts();
        let (input, _input_peer) = UnixStream::pair().unwrap();
        let (stdout, mut stdout_peer) = UnixStream::pair().unwrap();
        stdout_peer
            .set_nonblocking(true)
            .unwrap();
        let stdin = if terminal { slave } else { input.into() };
        let identify = ClientIdentify::new(core.client_borrow(), key);
        identify.stdin(Some(Descriptor::owned(stdin)));
        identify.stdout(Some(Descriptor::owned(stdout.into())));
        client.update(|client| {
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
        let identified = ClientIdentify::new(core.client_borrow(), key).finish();
        let installed = transport(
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
                ErrorKind::WouldBlock
            );
            installed.finish(&client);
            assert!(
                client
                    .read(Client::flags)
                    .contains(ClientFlags::TERMINAL)
            );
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
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = core::test_support::test_core();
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
        ClientIdentify::new(core.client_borrow(), key).stdout(Some(Descriptor::owned(stdout.into())));
        let identified = ClientIdentify::new(core.client_borrow(), key).finish();
        let installed = transport(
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
                ErrorKind::WouldBlock
            );
        }
    }

    // Moved from `command::session::new`: its Given identifies the client through the connection's frames.
    mod terminal_capture {
        use soma_client::client_flags::ClientFlags;
        use soma_command::queue::queues::cmdq_next;
        use soma_error::error::Message;
        use soma_mux::session::sessions::Sessions;
        use soma_queue::queue_item_batch::cmdq_get_command;

        use super::send_identify_terminal;
        use crate::test_fixtures::finish_loading;

        /// Given a live PTY on a nonterminal client, when creating a session, then termios is read before open fails.
        #[test]
        fn a_live_pty_reaches_the_terminal_open_error_without_creating_a_session() {
            use soma_client::exit_reply::ExitReply;
            use soma_platform::pty;

            use crate::core::test_support as core_test_support;
            use crate::test_fixtures::{control, parser};
            use crate::{driver, test_fixtures as command_test_support};
            driver::run_role(|| async {
                // Given
                let core = core_test_support::test_core();
                let root = core.shared_state();
                command_test_support::initialize_options(root.mux_borrow());
                let client = control::queued_client(&root);
                let (_master, slave) = pty::open_pty(None, None)
                    .unwrap()
                    .into_parts();
                let mut driver = driver::RoleDriver::start(core).unwrap();
                finish_loading(root.command_borrow(), &mut driver.io_context());
                send_identify_terminal(&root, &mut driver, client, slave);
                let clients = root.client_borrow();
                clients.with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    assert!(
                        client
                            .fd()
                            .is_some(),
                        "identify did not register the transferred PTY"
                    );
                    assert!(
                        client
                            .tty()
                            .native()
                            .resource()
                            .is_some(),
                        "identify left no TTY resource"
                    );
                    client.apply_flags(ClientFlags::empty(), ClientFlags::TERMINAL);
                });
                let commands = parser::parse(root.command_borrow(), b"new-session -s termios-capture -X", None)
                    .unwrap_or_else(|error| panic!("new-session fixture: {:?}", error.message()));
                clients
                    .admission()
                    .append(Some(client), cmdq_get_command(commands, None));
                // When
                let completed = cmdq_next(root.command_borrow(), Some(client), &mut driver.io_context());
                // Then
                assert_eq!(completed, 1, "new-session did not finish its open failure");
                assert_eq!(Sessions::new(root.mux_borrow()).find(b"termios-capture"), None);
                clients.with_clients(|clients| {
                    assert!(
                        matches!(
                            clients
                                .client(client)
                                .unwrap()
                                .exit_reply(),
                            ExitReply::Exit {
                                status: 1,
                                ..
                            }
                        ),
                        "open failure did not set exit status"
                    );
                });
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}
